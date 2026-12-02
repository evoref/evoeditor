//! 直接上書き `write_in_place` の実装 (docs/05 §4.4 の手順 1〜9、§7.5)。Windows と Unix で共通で、OS ごとに違うのは
//! 開き方 (共有モード)・領域の事前確保・ハンドルの `FileId` だけ (下の `cfg` の関数)。
//!
//! 原子的置換ができない・意味が変わるとき (ハードリンク・共有違反・親に書込権限がない・一時ファイル規則) に、core が確認の後で呼ぶ。
//! **元のファイルに書き始めるのは手順 6 からで、それより前のどの失敗でも元のファイルは変わらない**: 照合 → 保存中フラグ →
//! 切り詰めずに開く (Windows は `OPEN_EXISTING` + `FILE_SHARE_READ`) → 事前バックアップ (開いたハンドルから読み、`state_dir/backup/` の一時名に
//! 書いて fsync し、最終名に変えてからフラグを `backup_complete = true` に書き直す) → 領域の事前確保 → 先頭から上書き → 長さ合わせと fsync →
//! 成功ならフラグ、次にバックアップを消す。書込途中の失敗は `InPlaceFailed { backup }` で、バックアップとフラグを残す。
//!
//! 範囲外: 領域の確保を使えない FS の細かい分岐の実測 (S-09)。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use eve_core::{
    CancelToken, ChunkError, Expect, FileKind, FileMeta, FileStamp, FileSystem, FileTime, FsError,
    FsErrorDetail, FsErrorKind, FsPath, FsyncLevel, InPlaceBackup, ReadChunks, SaveMethod,
    SaveOptions, SaveReport, SaveWarning,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

use crate::fs_common::SharingWaits;
use crate::hooks;
use crate::inflight::{FlagGuard, create_dir_all_private, may_remain};
use crate::rescue::timestamp_basic;
#[cfg(windows)]
use crate::save::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
use crate::save_check::{self, IdAcrossReplace, Written};
use crate::sys::{delete, map_io_error, matches, resolve_target, same_file_state};

#[cfg(windows)]
const ERROR_INVALID_FUNCTION: u32 = 1;
#[cfg(windows)]
const ERROR_NOT_SUPPORTED: u32 = 50;

/// 事前バックアップを読む・書くチャンク。
const CHUNK: usize = 1024 * 1024;

fn file_time(m: &fs::Metadata) -> FileTime {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(FileTime::default(), |d| FileTime {
            // i64 を超える秒は上限で止める
            secs: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            nanos: d.subsec_nanos(),
        })
}

/// T を開く (`open_shared_read`)。他のプログラムが使用中の見込みの失敗は、05 §4.2 の間隔で再試行する。何も書いていない段なので、
/// 取消しが届いたら待たずにやめる (05 §4.4 手順 3)。
// spec: 05 §4.4
fn open_target(target: &Path, cancel: &CancelToken) -> io::Result<File> {
    let mut waits = SharingWaits::default();
    loop {
        let r = open_shared_read(target);
        if r.is_err() {
            hooks::point("in_place_open_failed");
        }
        match r {
            Err(e) if in_use(&e, target) && !cancel.is_cancelled() && waits.pause() => {}
            r => return r,
        }
    }
}

/// T を `OPEN_EXISTING`・読み書き・`FILE_SHARE_READ` で開く。
#[cfg(windows)]
fn open_shared_read(target: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(FILE_SHARE_READ)
        .open(target)
}

/// 領域の事前確保 (`FileAllocationInfo` だけ。EOF は延ばさない)。使えない FS では空き容量の確認にする。
#[cfg(windows)]
fn preallocate(file: &File, dir: &Path, extra: u64, new_alloc: u64) -> Result<(), FsError> {
    let Err(code) =
        crate::sys::set_allocation_size(file, i64::try_from(new_alloc).unwrap_or(i64::MAX))
    else {
        return Ok(());
    };
    if code == ERROR_INVALID_FUNCTION || code == ERROR_NOT_SUPPORTED {
        // 確保を使えない FS: 呼び出し元の空き容量 (クォータ込み) が増える分を上回ることだけを確かめて進む
        if crate::sys::free_bytes(dir).is_some_and(|avail| avail >= extra) {
            return Ok(());
        }
        return Err(FsError::new(FsErrorKind::DiskFull));
    }
    Err(map_io_error(
        // Win32 のエラー番号 (DWORD) を、io::Error の i32 にビットのまま入れる
        io::Error::from_raw_os_error(code.cast_signed()),
        &FsPath::new(dir),
    ))
}

/// T を開けなかったのが、他のプロセスが開いているためか (共有違反)。
#[cfg(windows)]
fn in_use(e: &io::Error, _target: &Path) -> bool {
    matches!(
        // Win32 のエラー番号 (DWORD) を i32 で受けたもの。ビットのまま戻す
        e.raw_os_error().map(i32::cast_unsigned),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

/// 開いたハンドルの `FileId` と、その FS で識別が使い回されないか (置換をまたいで識別が保たれる FS か。05 §5.4。
/// 取れなければ識別なしで、保たれない側)。
#[cfg(windows)]
fn handle_identity(file: &File, _target: &Path) -> (Option<eve_core::FileId>, IdAcrossReplace) {
    match crate::sys::file_info(file) {
        Ok(i) => (
            Some(eve_core::FileId {
                volume: i.volume,
                index: i.index,
            }),
            i.across_replace,
        ),
        Err(_) => (None, IdAcrossReplace::MayChange),
    }
}

/// T を読み書きで開く (切り詰めない。Unix には共有モードが無い)。
#[cfg(unix)]
fn open_shared_read(target: &Path) -> io::Result<File> {
    match hooks::fail("in_place_open") {
        Some(e) => Err(e),
        None => OpenOptions::new().read(true).write(true).open(target),
    }
}

/// T を開けなかったのが、Windows 側の他のプログラムが開いているためか (WSL の `DrvFs` だけ。05 §4.3)。ほかの FS に共有違反は無い
/// (`EBUSY` / `ETXTBSY` は `map_io_error` が `Busy` に写す)。
#[cfg(unix)]
fn in_use(e: &io::Error, target: &Path) -> bool {
    crate::unix_fs::held_on_drvfs(e, target)
}

#[cfg(unix)]
fn handle_identity(file: &File, target: &Path) -> (Option<eve_core::FileId>, IdAcrossReplace) {
    use std::os::unix::fs::MetadataExt;
    let id = file.metadata().ok().map(|m| eve_core::FileId {
        volume: m.dev(),
        index: u128::from(m.ino()),
    });
    (id, crate::sys::fs_class(target).across_replace)
}

/// 領域の事前確保 (Linux: `fallocate(FALLOC_FL_KEEP_SIZE)`。長さは延ばさない)。使えない FS では空き容量の確認にする。
#[cfg(unix)]
fn preallocate(file: &File, dir: &Path, extra: u64, new_alloc: u64) -> Result<(), FsError> {
    // Linux 以外は `ENOSYS` が返り、空き容量の確認に進む
    match crate::sys::fallocate_keep_size(file, new_alloc) {
        Ok(()) => return Ok(()),
        Err(e) if !matches!(e.raw_os_error(), Some(libc::EOPNOTSUPP | libc::ENOSYS)) => {
            return Err(map_io_error(e, &FsPath::new(dir)));
        }
        Err(_) => {}
    }
    // 確保を使えない FS: 呼び出し元の空き容量が増える分を上回ることだけを確かめて進む (調べられなければ進む)
    if crate::sys::free_bytes(dir).is_none_or(|avail| avail >= extra) {
        Ok(())
    } else {
        Err(FsError::new(FsErrorKind::DiskFull))
    }
}

/// 事前バックアップが最終名になった後 (フラグは `backup_complete = true`)、書き始める前にやめるときの後片付け。**フラグが先**:
/// 逆だと、間で落ちたときに、無いバックアップを指すフラグが残り、元のファイルは無傷なのに、開くたびに「上書きの可能性あり」と
/// 知らせてしまう。この順なら、残るのは孤児のバックアップだけ (起動時の走査が片付けを提案する)。
// spec: 05 §4.4 手順 9
fn discard_before_write(flag: &mut Option<FlagGuard>, backup: Option<&Path>) {
    if let Some(f) = flag.as_mut() {
        f.remove();
    }
    hooks::point("in_place_flag_discarded");
    if let Some(b) = backup {
        delete(b);
    }
}

/// 直接上書き (05 §4.4)。`fsys` は照合に使う同じ FS の実装 (`WinFs` / `UnixFs`)。
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_in_place(
    fsys: &dyn FileSystem,
    state_dir: Option<&Path>,
    replacing: &eve_core::ReplacingCount,
    path: &FsPath,
    data: &mut dyn ReadChunks,
    len: u64,
    opts: &SaveOptions,
    cancel: &CancelToken,
) -> Result<SaveReport, FsError> {
    let conflict = FsError::conflict;
    let source_failed = || FsError::new(FsErrorKind::SourceFailed);
    let target = resolve_target(path, false)?;
    let target_path = FsPath::new(target.clone());
    if cancel.is_cancelled() {
        return Err(source_failed());
    }

    // 1. 書き始める前の照合
    let existing: Option<FileMeta> = match fsys.metadata(&target_path) {
        Ok(m) => Some(m),
        Err(e) if e.kind == FsErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let current = existing.as_ref().map(|m| FileStamp::from_meta(m, None));
    match (opts.expected, &current) {
        (Expect::Absent, Some(_)) => return Err(conflict(current)),
        (Expect::Stamp(_), None) => return Err(conflict(None)),
        (Expect::Stamp(want), Some(have)) if !matches(&want, have) => {
            return Err(conflict(current));
        }
        _ => {}
    }
    let Some(orig) = existing else {
        // 直接上書きは元のファイルがあるときだけ (新規ファイルは原子的保存の経路)
        return Err(FsError::new(FsErrorKind::NotFound));
    };
    if orig.kind != FileKind::File {
        return Err(FsError::with_detail(
            FsErrorKind::InvalidPath,
            FsErrorDetail::NotAFile,
        ));
    }

    // 2. 保存中フラグ (書けなければ何も書かずに BackupFailed。SkipConfirmed の再投入だけは警告して続ける)
    let required = opts.in_place_backup == InPlaceBackup::Required;
    let mut warnings = Vec::new();
    let backup_final: Option<PathBuf> = match (state_dir, required) {
        (Some(sd), true) => {
            let key = crate::inflight::flag_key(&target).unwrap_or_default();
            let ts = timestamp_basic(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
            );
            Some(
                sd.join("backup")
                    .join(format!("{key}-{ts}-{}.bak", std::process::id())),
            )
        }
        _ => None,
    };
    let mut flag = match state_dir {
        Some(sd) => FlagGuard::begin_in_place(sd, &target, backup_final.as_deref()),
        None => None,
    };
    if flag.is_none() {
        if required {
            return Err(FsError::with_detail(
                FsErrorKind::BackupFailed,
                FsErrorDetail::InflightFlag,
            ));
        }
        warnings.push(SaveWarning::InflightFlagNotWritten);
    } else if flag.as_ref().is_some_and(|f| !f.durable) {
        // フラグは書けたが、置き場所のディレクトリの fsync に失敗した (電源断の後に残らないことがある)
        warnings.push(SaveWarning::InflightFlagNotWritten);
    }
    // バックアップを作るには状態ディレクトリが要る (無ければ BackupFailed)
    if required && backup_final.is_none() {
        if let Some(f) = flag.as_mut() {
            f.remove();
        }
        return Err(FsError::new(FsErrorKind::BackupFailed));
    }
    let remove_flag = |flag: &mut Option<FlagGuard>| {
        if let Some(f) = flag.as_mut() {
            f.remove();
        }
    };
    hooks::hit("kill_after_inflight_flag");

    // 3. 開く (切り詰めない。FILE_SHARE_READ のみ)
    let mut file = match open_target(&target, cancel) {
        Ok(f) => f,
        Err(e) => {
            remove_flag(&mut flag);
            return Err(if in_use(&e, &target) {
                FsError {
                    source: Some(e),
                    ..FsError::new(FsErrorKind::Busy)
                }
            } else {
                map_io_error(e, path)
            });
        }
    };
    // 開いたハンドルで (mtime, len, FileId) を再照合する
    let handle_meta = file.metadata().ok();
    let (handle_id, across_replace) = handle_identity(&file, &target);
    if opts.expected != Expect::Any
        && let Some(hm) = &handle_meta
    {
        let now = FileMeta {
            len: hm.len(),
            mtime: file_time(hm),
            file_id: handle_id,
            ..orig.clone()
        };
        if !same_file_state(&orig, &now) {
            drop(file);
            remove_flag(&mut flag);
            return Err(conflict(Some(FileStamp::from_meta(&now, None))));
        }
    }
    // 照合しない保存 (`Expect::Any`) では、開くまでの間に T の長さが変わり得る: 開いたハンドルの長さで見る
    let orig_len = handle_meta.as_ref().map_or(orig.len, fs::Metadata::len);

    // 4. 事前バックアップ (開いたハンドルから読む)。この段の失敗の後片付けは、バックアップ (一時名・最終名) → フラグの順で、
    // 手順 9 の文 (一時名を含めてフラグが先) とは逆だが、誤報にはならない: フラグはまだ `backup_complete = false` (書き直しに
    // 失敗しても前のものが残る) で、間で落ちて残っても、写しが無ければ報告しない (`eve_core` の `map_interrupted` の 3)
    if let (Some(bak), Some(sd)) = (backup_final.as_ref(), state_dir) {
        let fail = |flag: &mut Option<FlagGuard>, tmp: &Path| {
            delete(tmp);
            if let Some(f) = flag.as_mut() {
                f.remove();
            }
            FsError::new(FsErrorKind::BackupFailed)
        };
        let bak_tmp = PathBuf::from(format!("{}.tmp", bak.display()));
        if create_dir_all_private(&sd.join("backup")).is_err() {
            return Err(fail(&mut flag, &bak_tmp));
        }
        let mut out = match crate::sys::create_private(&bak_tmp) {
            Ok(f) => f,
            Err(_) => return Err(fail(&mut flag, &bak_tmp)),
        };
        if file.seek(SeekFrom::Start(0)).is_err() {
            drop(out);
            return Err(fail(&mut flag, &bak_tmp));
        }
        let mut buf = vec![0u8; CHUNK];
        let mut first = true;
        loop {
            if cancel.is_cancelled() {
                drop(out);
                delete(&bak_tmp);
                remove_flag(&mut flag);
                return Err(source_failed());
            }
            let n = match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => {
                    drop(out);
                    return Err(fail(&mut flag, &bak_tmp));
                }
            };
            if out.write_all(&buf[..n]).is_err() {
                drop(out);
                return Err(fail(&mut flag, &bak_tmp));
            }
            if first {
                first = false;
                let _ = out.flush();
                hooks::hit("kill_mid_backup");
            }
        }
        if opts.fsync != FsyncLevel::None && out.sync_all().is_err() {
            drop(out);
            return Err(fail(&mut flag, &bak_tmp));
        }
        drop(out);
        // 最終名へ。途中で中断したバックアップが完全なものに見えないようにする
        if fs::rename(&bak_tmp, bak).is_err() {
            return Err(fail(&mut flag, &bak_tmp));
        }
        let marked = flag
            .as_ref()
            .is_none_or(|f| f.mark_backup_complete(&target, bak).is_ok());
        if !marked {
            delete(bak);
            return Err(fail(&mut flag, &bak_tmp));
        }
        hooks::hit("kill_after_backup");
    }

    // 5. 領域の事前確保 (長くなるときだけ。長さ・内容は変えない)
    if len > orig_len {
        let dir = target.parent().unwrap_or(Path::new("."));
        if let Err(e) = preallocate(&file, dir, len - orig_len, len) {
            // まだ書いていないので、元のファイルは変わらない
            discard_before_write(&mut flag, backup_final.as_deref());
            return Err(e);
        }
    }
    hooks::hit("kill_after_inplace_alloc");
    hooks::point("in_place_before_write");

    // 6. 上書き (ここから取消しは見ない)。書込の全体 (手順 7 の fsync まで) が元のファイルを壊し得る区間
    // で、門が閉じていれば (終了が確定した) 始めない (05 §4.1 の「置換中の計数」)。
    // 取消しを見るのはここが最後 (手順 3 の待ち・手順 5 の間に届いたもの。バックアップを作らない `SkipConfirmed` は、手順 4 で
    // 見ない)。この直後に届いたものは見ずに書き終える (元のファイルは新しい内容の全部になる)
    let guard = if cancel.is_cancelled() {
        None
    } else {
        replacing.guard(&target_path.display())
    };
    let Some(replacing) = guard else {
        discard_before_write(&mut flag, backup_final.as_deref());
        return Err(source_failed());
    };
    let in_place_failed = |e: io::Error| {
        let mut err = FsError::new(FsErrorKind::InPlaceFailed {
            backup: backup_final.as_ref().map(FsPath::new),
        });
        err.source = Some(e);
        err
    };
    if let Err(e) = file.seek(SeekFrom::Start(0)) {
        return Err(in_place_failed(e));
    }
    let kill_at = hooks::value("kill_mid_inplace_write");
    let mut written: u64 = 0;
    loop {
        let chunk = match data.next_chunk() {
            Ok(Some(c)) => c,
            Ok(None) => break,
            // 乾式走査と食い違った (実装の誤り): 途中まで書き換わっている
            Err(ChunkError::Io(e)) => {
                return Err(FsError {
                    source: e.source,
                    ..FsError::new(FsErrorKind::InPlaceFailed {
                        backup: backup_final.as_ref().map(FsPath::new),
                    })
                });
            }
            Err(_) => {
                return Err(in_place_failed(io::Error::from(io::ErrorKind::InvalidData)));
            }
        };
        if let Some(n) = kill_at
            && written + chunk.len() as u64 >= n
        {
            // 試験用の打ち切り: n - written <= chunk.len() なので usize に収まる
            let part = usize::try_from(n - written).map_or(chunk.len(), |p| p.min(chunk.len()));
            let _ = file.write_all(&chunk[..part]);
            let _ = file.flush();
            hooks::hit("kill_mid_inplace_write");
        }
        if let Err(e) = file.write_all(chunk) {
            return Err(in_place_failed(e));
        }
        written += chunk.len() as u64;
    }
    if written != len {
        return Err(in_place_failed(io::Error::from(io::ErrorKind::InvalidData)));
    }

    // 7. 長さ合わせ (縮めるのは書き終えた後だけ) と fsync
    if len < orig_len
        && let Err(e) = file.set_len(len)
    {
        return Err(in_place_failed(e));
    }
    if opts.fsync != FsyncLevel::None
        && let Err(e) = file.sync_all()
    {
        return Err(in_place_failed(e));
    }
    drop(file);
    // 事後の確かめ (05 §4.1 手順 7) の控え: ハンドルの FileId (取れなければ手順 1 の FileId。パスで取った値なので `verify` は
    // 更新時刻も比べる) と書いた長さ、閉じた直後にパスで取り直した mtime (FAT 系は閉じるときに更新時刻を付け直す)
    let mine = Written::in_place(handle_id, written)
        .or_reread_id(orig.file_id)
        .with_reread(fsys.metadata(&target_path).ok().as_ref());
    // 元のファイルは書き終えた: 状態ディレクトリに触れる後片付けの前に落とす (05 §4.1)
    drop(replacing);

    // 9. 後片付け: 先にフラグ (他の記録も)、その後でバックアップ
    if let Some(f) = flag.as_mut() {
        f.finish_success();
    }
    if let Some(b) = backup_final.as_ref()
        && may_remain(b)
        && !delete(b)
    {
        warnings.push(SaveWarning::BackupNotRemoved {
            path: FsPath::new(b),
        });
    }

    hooks::point("after_in_place_write");

    // 事後: 自分の書いたものか確かめる (05 §4.1 手順 7)。改名しないので FileId はどの FS (FAT 系を含む) でも変わらない:
    // FileId と長さを必ず比べ、FAT 系は識別を使い回すので、保たれない FS では mtime も比べる。確かめられなければ自分の書いた値を返して
    // 警告を積む。書込はもう済んでフラグもバックアップも消したので、metadata の失敗で保存の失敗にしない (失敗にすると利用者が
    // 書けたファイルを別名で保存し直す)。metadata を取れなければ警告にし、Stamp は書く前のもので返す (次の保存は外部変更の
    // 確認になる、安全側。docs/review/v0.3-findings.md の SAF-20)
    let new_stamp = match fsys.metadata(&target_path) {
        Ok(after) => save_check::verify(&mine, &after, across_replace).into_stamp(&mut warnings),
        Err(_) => {
            warnings.push(SaveWarning::ChangedAfterSave);
            FileStamp::from_meta(&orig, None)
        }
    };
    Ok(SaveReport {
        method: SaveMethod::InPlace,
        new_stamp,
        warnings,
    })
}

/// `list_orphan_backups`: `state_dir/backup/` の直下の `*.bak` / `*.bak.tmp` (名前は `<hash>-<UTC timestamp>-<pid>.bak`、05 §7.5)。
/// 名前の pid のプロセスが動いているもの (書込中・成功後の削除の前)、ディレクトリ (`fr119/`)、形に合わない名前は含めない。
/// 書込途中の写し (`.bak.tmp`) は、同じ `<hash>` に読めない・解析できない保存中フラグか、その写しを記録したフラグがあれば
/// 含めない (起動時の走査に消させない)。
// spec: 05 §4.6
pub(crate) fn list_orphan_backups(state_dir: &Path) -> Vec<eve_core::OrphanBackup> {
    let Ok(rd) = fs::read_dir(state_dir.join("backup")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        let path = e.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let (stem, partial) = match name.strip_suffix(".bak.tmp") {
            Some(s) => (s, true),
            None => match name.strip_suffix(".bak") {
                Some(s) => (s, false),
                None => continue,
            },
        };
        let Some(pid) = stem.rsplit('-').next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if crate::swap_scan::process_alive(pid, None) {
            continue;
        }
        // 上でプロセスが終わったと分かった後に見るので、書いたプロセスが途中で終わっても、残ったフラグを見落とさない
        let key = stem.split('-').next().unwrap_or_default();
        if partial && crate::inflight::may_record_backup(state_dir, key, &path.with_extension("")) {
            continue;
        }
        out.push(eve_core::OrphanBackup {
            path: FsPath::new(path),
            pid,
            partial,
            len: meta.len(),
        });
    }
    out.sort_by(|a, b| a.path.as_path().cmp(b.path.as_path()));
    out
}

/// 書き始める直前の取消し (05 §4.4 の「取消し」)。事前バックアップ・領域の事前確保の後に届いた取消しは、呼び出し点
/// `in_place_before_write` (`hooks::on_point`) で立てる。
#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[cfg(windows)]
    type NativeFs = crate::fs::WinFs;
    #[cfg(unix)]
    type NativeFs = crate::unix_fs::UnixFs;

    struct Bytes<'a>(Option<&'a [u8]>);

    impl ReadChunks for Bytes<'_> {
        fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
            Ok(self.0.take())
        }
    }

    /// 中身が `old` の a.txt と、状態ディレクトリ (どちらも `root` の下。終わりに消す)。
    struct Env {
        root: PathBuf,
        state: PathBuf,
        t: PathBuf,
        fsys: NativeFs,
        opts: SaveOptions,
    }

    impl Env {
        fn new(tag: &str, backup: InPlaceBackup) -> Env {
            let root = std::env::temp_dir().join(format!(
                "eve-inplace-{tag}-{backup:?}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            let state = root.join("state");
            fs::create_dir_all(&state).expect("作業ディレクトリ");
            let t = root.join("a.txt");
            fs::write(&t, b"old").expect("元のファイル");
            let fsys = NativeFs::new(&state);
            let meta = fsys.metadata(&FsPath::new(&t)).expect("照合");
            let mut opts = SaveOptions::user_file(Expect::Stamp(FileStamp::from_meta(&meta, None)));
            opts.in_place_backup = backup;
            Env {
                root,
                state,
                t,
                fsys,
                opts,
            }
        }

        /// 次に呼び出し点 `name` を通るときの、状態ディレクトリのファイルの拡張子 (並べ替えたもの)。
        fn watch(&self, name: &str, then: impl FnOnce() + 'static) -> Seen {
            let seen = Seen::default();
            hooks::on_point(name, {
                let (seen, state) = (seen.clone(), self.state.clone());
                move || {
                    *seen.borrow_mut() = Some(exts(&state));
                    then();
                }
            });
            seen
        }

        fn write(&self, new: &[u8], len: u64, cancel: &CancelToken) -> FsErrorKind {
            self.fsys
                .write_in_place(
                    &FsPath::new(&self.t),
                    &mut Bytes(Some(new)),
                    len,
                    &self.opts,
                    cancel,
                )
                .expect_err("書き始めない")
                .kind
        }

        fn assert_untouched(&self, case: &str) {
            assert_eq!(fs::read(&self.t).expect("元のファイル"), b"old", "{case}");
            assert_eq!(
                files(&self.state),
                Vec::<PathBuf>::new(),
                "{case}: フラグとバックアップ"
            );
            assert!(self.fsys.replacing.is_zero(), "{case}: 置換中の計数");
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    type Seen = std::rc::Rc<std::cell::RefCell<Option<Vec<String>>>>;

    fn exts(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = files(dir)
            .iter()
            .filter_map(|p| Some(p.extension()?.to_string_lossy().into_owned()))
            .collect();
        v.sort();
        v
    }

    /// `dir` の下のファイル (ディレクトリは数えない)。
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(files(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    // 手順 4・5 の間に届いた取消しは、書き始める直前に見る。`SkipConfirmed` は手順 4 を通らないので、ここだけが見る
    // (Issue #729)
    // spec: 05 §4.4 の「取消し」・手順 6・手順 9
    // verifies: FR-105
    #[test]
    fn 事前確保の間の取消しは書き始める直前に見て_元は無傷で何も残らない() {
        for (backup, at_cancel, at_discard) in [
            (InPlaceBackup::Required, vec!["bak", "toml"], vec!["bak"]),
            (InPlaceBackup::SkipConfirmed, vec!["toml"], vec![]),
        ] {
            // 長くなる (事前確保をする) 保存と、短くなる保存
            for new in [b"new content".as_slice(), b"n"] {
                let case = format!("{backup:?} {} バイト", new.len());
                let e = Env::new("cancel", backup);
                let cancel = CancelToken::new();
                let seen = e.watch("in_place_before_write", {
                    let cancel = cancel.clone();
                    move || cancel.cancel()
                });
                let discard = e.watch("in_place_flag_discarded", || {});
                let kind = e.write(new, new.len() as u64, &cancel);
                assert_eq!(kind, FsErrorKind::SourceFailed, "{case}");
                // フラグと、`Required` ならバックアップがある状態で取り消した (空振りの試験にしない)
                let want = |v: &[&str]| Some(v.iter().map(|s| (*s).to_owned()).collect());
                assert_eq!(*seen.borrow(), want(&at_cancel), "{case}: 取消しの時");
                assert_eq!(*discard.borrow(), want(&at_discard), "{case}: フラグが先");
                e.assert_untouched(&case);
            }
        }
    }

    // 逆の順で、間で落ちると、無いバックアップを指す `backup_complete = true` のフラグが残る (開くたびに誤って知らせる)
    // spec: 05 §4.4 手順 5・手順 9
    // verifies: FR-105
    #[test]
    fn 事前確保の失敗はフラグ_バックアップの順に片付け_元は無傷() {
        let e = Env::new("alloc", InPlaceBackup::Required);
        let discard = e.watch("in_place_flag_discarded", || {});
        // どの FS でも確保できない長さ (確保を使えない FS では空き容量の確認で止まる)
        let kind = e.write(b"new", 1 << 62, &CancelToken::new());
        assert_ne!(kind, FsErrorKind::SourceFailed, "確保の失敗で止まる");
        assert_eq!(*discard.borrow(), Some(vec!["bak".to_owned()]));
        e.assert_untouched("事前確保の失敗");
    }
}
