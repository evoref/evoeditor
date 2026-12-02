//! Unix (Linux) のファイルシステム (docs/05 §4.1 / §4.3 / §5.1、v0.2)。
//!
//! 原子的保存の手順: 照合 → 一時ファイル (`O_EXCL`、0600) → 本文 → `fsync` → 所有者と mode の複製 (`fchown` → `fchmod` の順) →
//! xattr (`user.*`・`trusted.*`) と POSIX ACL (`system.posix_acl_access`) の複製 → 置換の直前の照合 → `rename` (新規は
//! 上書きしない `renameat2(RENAME_NOREPLACE)`) → ディレクトリの `fsync` → 事後の確認。
//!
//! 状態ディレクトリを持つ (`UnixFs::new`) と、保存中フラグ (05 §4.1 手順 0d) を書き、直接上書き (05 §4.4)・状態ファイル・
//! スワップ・緊急退避の部品 (OS に依らない実装、`state_dir_methods!`) を使う。持たない (`default()`) ときは Windows と同じく
//! フラグを書かず、状態ディレクトリの操作は `Unsupported` / 空を返す。

use std::collections::hash_map::RandomState;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use eve_core::{
    AttrKind, ChunkError, Expect, FileId, FileKind, FileMeta, FileStamp, FileSystem, FileTime,
    FsError, FsErrorDetail, FsErrorKind, FsPath, FsyncLevel, HardlinkPolicy, ReadChunks,
    SaveMethod, SaveOptions, SaveReport, SaveWarning,
};

use crate::fs_common::{file_kind, link_info, metadata_error};

/// Unix のファイルシステム。`state_dir` (05 §7.5) は保存中フラグ・状態ファイル・スワップ・緊急退避の置き場所。
#[derive(Clone, Debug, Default)]
pub struct UnixFs {
    state_dir: Option<PathBuf>,
    /// 置換中の計数 (02 §9.6。終了の経路が置換の完了を待つ)。
    pub(crate) replacing: eve_core::ReplacingCount,
}

impl UnixFs {
    pub fn new(state_dir: impl Into<PathBuf>) -> UnixFs {
        UnixFs {
            state_dir: Some(state_dir.into()),
            replacing: eve_core::ReplacingCount::default(),
        }
    }

    /// Host が作った置換中の計数を使う。
    #[must_use]
    pub fn with_replacing(mut self, replacing: eve_core::ReplacingCount) -> UnixFs {
        self.replacing = replacing;
        self
    }

    pub fn state_dir(&self) -> Option<&Path> {
        self.state_dir.as_deref()
    }
}

/// OS のエラーを `FsError` に写す (05 §2.1。errno)。
pub fn map_io_error(e: io::Error, path: &FsPath) -> FsError {
    let (kind, detail) = match e.raw_os_error() {
        Some(libc::ENOENT) => {
            // 親のフォルダが無い (フォルダは作らない)
            let parent = path.parent().filter(|d| !d.as_path().is_dir());
            (
                FsErrorKind::NotFound,
                parent.map(|dir| FsErrorDetail::ParentMissing { dir }),
            )
        }
        Some(libc::EACCES | libc::EPERM) => (FsErrorKind::PermissionDenied, None),
        Some(libc::EROFS) => (FsErrorKind::ReadOnlyFs, None),
        Some(libc::ENOSPC | libc::EDQUOT) => (FsErrorKind::DiskFull, None),
        Some(libc::EBUSY | libc::ETXTBSY) => (FsErrorKind::Busy, None),
        Some(libc::ENAMETOOLONG | libc::EINVAL | libc::ELOOP | libc::ENOTDIR) => {
            (FsErrorKind::InvalidPath, None)
        }
        Some(libc::EISDIR) => (FsErrorKind::InvalidPath, Some(FsErrorDetail::NotAFile)),
        _ => match e.kind() {
            io::ErrorKind::NotFound => (FsErrorKind::NotFound, None),
            io::ErrorKind::PermissionDenied => (FsErrorKind::PermissionDenied, None),
            _ => (FsErrorKind::Other, None),
        },
    };
    FsError {
        kind,
        detail,
        source: Some(e),
    }
}

use crate::fs_common::SharingWaits;
use crate::hooks;
use crate::inflight::FlagGuard;
use crate::save_check::{self, Written};
use crate::sys::{
    can_read_write, can_write, euid, fsync, get_xattr_at, list_xattrs, matches, rename_noreplace,
    same_file_state, set_xattr,
};

fn meta_of(p: &Path, meta: &fs::Metadata) -> FileMeta {
    let kind = file_kind(meta);
    let class = crate::sys::fs_class(p);
    FileMeta {
        kind,
        len: meta.len(),
        mtime: FileTime {
            secs: meta.mtime(),
            nanos: u32::try_from(meta.mtime_nsec()).unwrap_or(0),
        },
        readonly: kind == FileKind::File && !can_write(p),
        file_id: Some(FileId {
            volume: meta.dev(),
            index: u128::from(meta.ino()),
        }),
        nlink: u32::try_from(meta.nlink()).unwrap_or(u32::MAX),
        link: link_info(p),
        fs_kind: class.kind,
        // root は他人のファイルの所有者も保てるので「自分の」として扱う (05 §4.4)
        owner_is_me: Some(meta.uid() == my_euid() || my_euid() == 0),
        offline: false,
        // 同じファイルの判定に (dev, ino) を使ってよいのは、ローカルの FS (FAT / exFAT を除く) だけ (05 §5.4 の (1))
        file_id_unique: kind == FileKind::File && class.id_trusted,
    }
}

/// 実効 uid (単体試験では `hooks::pretend_uid("euid", ..)` で差し替えられる。SAF-36 / 37 の分岐の試験)。
fn my_euid() -> u32 {
    hooks::uid_override("euid").unwrap_or_else(euid)
}

/// 一時ファイルの所有者 (fstat の `st_uid。単体試験では` `hooks::pretend_uid("tmp_uid", ..)` で差し替えられる)。
fn tmp_owner(f: &File) -> Option<u32> {
    hooks::uid_override("tmp_uid").or_else(|| f.metadata().ok().map(|m| m.uid()))
}

/// 保存先 T: シンボリックリンクなら最終リンク先 (ダングリングは `NotFound` + `DanglingLink`)。`create` ならダングリングの
/// リンクのリンク先を T にする (05 §4.1)。リンク先もリンク (連鎖) なら `InvalidPath`。
pub(crate) fn resolve_target(path: &FsPath, create: bool) -> Result<PathBuf, FsError> {
    let target = path.as_path().to_path_buf();
    let Ok(sm) = fs::symlink_metadata(&target) else {
        return Ok(target);
    };
    if !sm.file_type().is_symlink() {
        return Ok(target);
    }
    match fs::canonicalize(&target) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let raw = fs::read_link(&target).ok();
            if create && let Some(raw) = &raw {
                let t = match target.parent() {
                    Some(dir) if raw.is_relative() => dir.join(raw),
                    _ => raw.clone(),
                };
                if fs::symlink_metadata(&t).is_ok() {
                    return Err(FsError::new(FsErrorKind::InvalidPath));
                }
                return Ok(t);
            }
            Err(FsError {
                kind: FsErrorKind::NotFound,
                detail: raw.map(|t| FsErrorDetail::DanglingLink {
                    target: FsPath::new(t),
                }),
                source: Some(e),
            })
        }
        Err(e) => Err(map_io_error(e, path)),
    }
}

/// 一時ファイルの名前 (`.<name>.eve-tmp-<pid>-<rand>`。05 §4.6 の痕跡の名前と同じ形)。
fn sibling_name(name: &str, kind: &str) -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    // 乱数としてハッシュの下位 32 ビットを使う (上位は捨ててよい)
    let r: u32 = (h.finish() & u64::from(u32::MAX))
        .try_into()
        .unwrap_or_default();
    let suffix = format!(".eve-{kind}-{}-{r:08x}", std::process::id());
    // NAME_MAX (255 バイト) に収める
    let room = 255usize.saturating_sub(1 + suffix.len());
    let mut cut = String::new();
    for c in name.chars() {
        if cut.len() + c.len_utf8() > room {
            break;
        }
        cut.push(c);
    }
    format!(".{cut}{suffix}")
}

/// 複製する xattr の名前か (05 §4.3 / §5.1: `user.*` と `trusted.*`。`security.*` と `system.*` は OS に任せる。
/// POSIX ACL `system.posix_acl_access` は別に扱う)。
fn copy_xattr_name(name: &[u8]) -> bool {
    name.starts_with(b"user.") || name.starts_with(b"trusted.")
}

const ACL_ACCESS: &[u8] = b"system.posix_acl_access";
/// ディレクトリの既定 ACL (一時ファイルが継承する)。
const ACL_DEFAULT: &[u8] = b"system.posix_acl_default";

/// T (`src`) の xattr と POSIX ACL を tmp に写す。写せなかった種類を返す。T はパスで読む: 開けない T (他のプログラムが共有を
/// 許さずに開いている `DrvFs` のファイル・読む権限の無いファイル) の属性も黙って失わない (05 §4.3、Issue #705)。読む間に T が
/// 別のファイルに替わったら、置換の直前の照合 (手順 4b) が見つける。
/// `with_acl` が偽なら、アクセス ACL (`system.posix_acl_access`) は写さずに `Security` を失ったとする
/// (グループを合わせられないとき。写すと、ACL が mode のグループのビット (mask) と other のビットを
/// 書き直し、元の mode を別のグループに当てたのと同じになる。05 §4.1 手順 4)。
fn copy_xattrs(src: &Path, dst: &File, with_acl: bool) -> Vec<AttrKind> {
    let mut lost = Vec::new();
    let names = match list_xattrs(src) {
        Ok(n) => n,
        Err(_) => return vec![AttrKind::StreamsXattr],
    };
    for name in names {
        let kind = if name == ACL_ACCESS {
            if !with_acl {
                if !lost.contains(&AttrKind::Security) {
                    lost.push(AttrKind::Security);
                }
                continue;
            }
            AttrKind::Security
        } else if copy_xattr_name(&name) {
            AttrKind::StreamsXattr
        } else {
            continue;
        };
        let ok = get_xattr_at(src, &name)
            .and_then(|v| set_xattr(dst, &name, &v))
            .is_ok();
        if !ok && !lost.contains(&kind) {
            lost.push(kind);
        }
    }
    lost
}

/// 上書きしない移動 (`renameat2(RENAME_NOREPLACE)`。使えない FS ではハードリンク + 削除)。在れば `AlreadyExists`。
/// Linux 以外では `renameat2` を使わない (`ENOSYS` として代替の経路へ。`sys::unix`)。
/// 退路で link が成功した後に `from` を消せなかったら `Ok(Some(e))` (`to` は完成している。`from` は `to` のハードリンクとして残る。
/// 05 §4.1「新規ファイル」、docs/review/v0.3-findings.md の SAF-40)。
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<Option<io::Error>> {
    let e = match hooked("rename_noreplace", || rename_noreplace(from, to)) {
        Ok(()) => return Ok(None),
        Err(e) => e,
    };
    match e.raw_os_error() {
        // 上書きしない移動を使えない FS: ENOSYS (古いカーネル) と EINVAL (FUSE の ntfs-3g など) に加えて、
        // ENOTSUP / EOPNOTSUPP を返す FS もある (docs/review/v0.3-findings.md の REF-07)
        Some(c) if [libc::ENOSYS, libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&c) => {
            if let Err(e) = hooked("link", || fs::hard_link(from, to)) {
                // ハードリンクも持たない FS (WSL の DrvFs (後ろが FAT / exFAT)・ハードリンクの無い FUSE など)。EPERM は主に
                // VFS が「FS に link が無い」ときに返す値で、所有者を固定・写像して見せる FS の `protected_hardlinks` や seccomp も
                // 返し得る。どの場合も、同じフォルダに一時ファイルを作れた直後なので、フォルダに書く権限の不足ではない。
                // `PermissionDenied` に写すと文書に書けない印が付くので、別の印で返す (新規ファイルの保存は第 3 の退路に進む。
                // 05 §4.1、Issue #635)
                if e.raw_os_error().is_some_and(|c| {
                    [libc::EPERM, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS].contains(&c)
                }) {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        NewFileUnsupported(e),
                    ));
                }
                return Err(e);
            }
            Ok(hooked("unlink_after_link", || fs::remove_file(from)).err())
        }
        _ => Err(e),
    }
}

/// 新規ファイルを上書きしない移動で作れない FS の印 (`rename_no_replace` の失敗。中身は `link` の元のエラー)。
/// 新規ファイルの保存は第 3 の退路 (`UnixFs::place_over_empty`) に進む (05 §4.1 の「新規ファイル」、Issue #635)。
#[derive(Debug)]
struct NewFileUnsupported(io::Error);

impl std::fmt::Display for NewFileUnsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "上書きしない移動もハードリンクも使えない FS です: {}",
            self.0
        )
    }
}

impl std::error::Error for NewFileUnsupported {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// `rename_no_replace` の失敗が、上書きしない移動もハードリンクも持たない FS によるものか。
fn neither_move_nor_link(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<NewFileUnsupported>())
}

/// 第 3 の退路で作った空の T の識別。片付けてよいかを、この値がすべて同じ (と長さ 0) で確かめる。更新時刻も比べるのは、
/// ext4 などが消したファイルの inode をすぐ使い回すため (05 §4.1 の「空の T の上への置き換え」の 4)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyId {
    dev: u64,
    ino: u64,
    mtime: (i64, i64),
}

impl EmptyId {
    fn of(m: &fs::Metadata) -> EmptyId {
        EmptyId {
            dev: m.dev(),
            ino: m.ino(),
            mtime: (m.mtime(), m.mtime_nsec()),
        }
    }
}

/// 第 3 の退路で、パスで調べた T の今の状態 (シンボリックリンクを辿らない)。
#[derive(Debug)]
enum EmptyNow {
    /// 長さ 0 の通常のファイル。
    Empty(EmptyId),
    /// 他者が書いた (長さが 0 でない・通常のファイルでない)。
    Written,
    /// 無い。
    Gone,
    /// 調べられない。空かどうかも分からないので、置き換えも削除もしない。
    Unknown(io::Error),
}

fn look_at_empty(t: &Path) -> EmptyNow {
    match hooked("stat_empty", || fs::symlink_metadata(t)) {
        Ok(m) if m.is_file() && m.len() == 0 => EmptyNow::Empty(EmptyId::of(&m)),
        Ok(_) => EmptyNow::Written,
        Err(e) if e.kind() == io::ErrorKind::NotFound => EmptyNow::Gone,
        Err(e) => EmptyNow::Unknown(e),
    }
}

/// 置き換えに失敗した後の、空の T の片付けの結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmptyCleanup {
    /// 消した、または既に無い。何も残っていない。
    Gone,
    /// 自分の作ったものと確かめられない・消せない・調べられないので残した。
    Left,
    /// 他者が書いた (長さが 0 でない・通常のファイルでない)。触れていない。
    Written,
}

/// 空の T を、自分の作ったもの (`mine`) と確かめられるときだけ消す。確かめてから消すまでに他者が書くと、その内容を消す窓が
/// 残る (Unix に「この識別のときだけ消す」操作は無い。05 §4.1 の「残る競合の窓」の w2)。他者が T を開いている見込みの失敗
/// (`held_by_other`) では呼ばない。
// spec: 05 §4.1 の「空の T の上への置き換え」の 4
fn discard_empty(t: &Path, mine: Option<EmptyId>) -> EmptyCleanup {
    match look_at_empty(t) {
        EmptyNow::Gone => return EmptyCleanup::Gone,
        EmptyNow::Written => return EmptyCleanup::Written,
        EmptyNow::Unknown(_) => return EmptyCleanup::Left,
        EmptyNow::Empty(now) if mine != Some(now) => return EmptyCleanup::Left,
        EmptyNow::Empty(_) => {}
    }
    match hooked("unlink_empty", || fs::remove_file(t)) {
        Ok(()) => EmptyCleanup::Gone,
        Err(e) if e.kind() == io::ErrorKind::NotFound => EmptyCleanup::Gone,
        Err(_) => EmptyCleanup::Left,
    }
}

/// 第 3 の退路の置き換えの失敗が、他のプログラムが T を開いているためのものと見込めるか。同じフォルダに 2 つのファイルを
/// 作れた直後なので、EACCES はフォルダに書く権限の不足ではない (`DrvFs` の共有違反)。
// spec: 05 §4.1 の「空の T の上への置き換え」の 3
fn held_by_other(e: &io::Error) -> bool {
    e.raw_os_error()
        .is_some_and(|c| [libc::EACCES, libc::EBUSY, libc::ETXTBSY].contains(&c))
}

/// `t` への操作の `EACCES` が、権限の不足ではなく、Windows 側の他のプログラムが `t` を開いているため (共有違反) と見込めるか。
/// 9p (WSL2 の `DrvFs`) の上で、`t` の mode と `access` が読み書きの両方を許すときだけ (`metadata` なしの `DrvFs` の mode は
/// Windows の ACL と読み取り専用の属性から作られるので、書く・読む権限の不足の多くはここで除かれる。ACL の削除・同期の拒否は
/// 映らず、`metadata` 付きでは mode が ACL と違い得る)。mode も見るのは、root の `access` が mode に依らず通るため。`t` が無いときは、`t` の権限の不足ではない。ほかの FS の `EACCES` は、これまでどおり権限の不足とみなす。
// spec: 05 §4.3 の「使用中と権限の不足の見分け」(Issue #705)
pub(crate) fn held_on_drvfs(e: &io::Error, t: &Path) -> bool {
    // ほとんどの失敗はここで決まる (T を調べない)
    if e.raw_os_error() != Some(libc::EACCES) || !(hooks::on_9p_override() || crate::sys::on_9p(t))
    {
        return false;
    }
    looks_held(match fs::metadata(t) {
        Ok(m) => TargetAccess::Present {
            mode: m.mode(),
            rw_granted: can_read_write(t),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => TargetAccess::Missing,
        Err(_) => TargetAccess::Unknown,
    })
}

/// 9p の上で `EACCES` になった T の様子 (`held_on_drvfs` の判定の材料)。
#[derive(Clone, Copy, Debug)]
enum TargetAccess {
    Missing,
    /// `rw_granted`: `access(R_OK | W_OK)` が通るか。
    Present {
        mode: u32,
        rw_granted: bool,
    },
    Unknown,
}

/// 9p の上の `EACCES` を使用中と見込むか (`held_on_drvfs` の条件 (3))。mode と `access` の両方が要る。
// spec: 05 §4.3 の「使用中と権限の不足の見分け」
fn looks_held(t: TargetAccess) -> bool {
    match t {
        TargetAccess::Missing => true,
        TargetAccess::Present { mode, rw_granted } => {
            mode & 0o444 != 0 && mode & 0o222 != 0 && rw_granted
        }
        TargetAccess::Unknown => false,
    }
}

/// 使用中の見込み (`held_on_drvfs`) の失敗。何も書いていない。
pub(crate) fn held_error(e: io::Error) -> FsError {
    FsError {
        kind: FsErrorKind::Busy,
        detail: None,
        source: Some(e),
    }
}

/// 既存の T の置換の失敗。
enum ReplaceFailed {
    /// T に触れていない (無傷か、他者が変えた): 一時ファイルとフラグを片付けて返す。
    Untouched(FsError),
    /// T が無傷と確かめられない: 一時ファイルは新しい内容の唯一の写しかもしれないので、フラグと一緒に残す (05 §4.1 手順 8)。
    Uncertain(FsError),
}

/// 第 3 の退路の失敗 (何も残っていない) の写像。空の T の作成と、その上への rename に使う。`PermissionDenied` に写すと文書に
/// 書けない印が付くので、EACCES は `Busy`、EPERM などの「FS が受け付けない」値は `NewFileUnsupported` にする。フォルダが在るのに
/// ENOENT なら、削除の共有を許して開かれた T が削除待ちの見込みなので `Busy` (後ろが exFAT の `DrvFs` で実測)。
// spec: 05 §4.1 の「空の T の上への置き換え」の 1・4、05 §2.1
fn over_empty_error(e: io::Error, path: &FsPath) -> FsError {
    // 他のプログラムが T を開いている・削除待ちの見込み: T が保存を始めたときの状態 (無い) と同じと確かめられない
    let busy = (FsErrorKind::Busy, Some(FsErrorDetail::TargetUncertain));
    let (kind, detail) = match e.raw_os_error() {
        Some(libc::EACCES) => busy,
        Some(libc::ENOENT) if path.parent().is_some_and(|d| d.as_path().is_dir()) => busy,
        Some(c)
            if [
                libc::EPERM,
                libc::EINVAL,
                libc::ENOTSUP,
                libc::EOPNOTSUPP,
                libc::ENOSYS,
                libc::EXDEV,
            ]
            .contains(&c) =>
        {
            (FsErrorKind::Other, Some(FsErrorDetail::NewFileUnsupported))
        }
        _ => return map_io_error(e, path),
    };
    FsError {
        kind,
        detail,
        source: Some(e),
    }
}

/// 空の T が残った (または残ったかもしれない) 失敗。
fn empty_left(e: io::Error, in_use: bool) -> FsError {
    FsError {
        kind: FsErrorKind::Other,
        detail: Some(FsErrorDetail::EmptyFileLeft { in_use }),
        source: Some(e),
    }
}

/// 既存の T を置き換える rename の失敗の写像。FUSE・特殊な FS で rename が `EXDEV` / `ENOTSUP` で、取り直した T が無傷
/// (`intact`) なら、原子的な置換ができないだけなので `AtomicUnsupported` にする (core が確認の後に直接上書きへ進む、
/// 05 §4.4 の表。docs/review/v0.3-findings.md の SAF-23)。1 ファイルだけの bind mount の `EBUSY` も同じ (SAF-38)。
/// 新規ファイル (T が無い) には使わない (直接上書きは T があるときだけ)。
/// それ以外は `map_io_error` (他の操作の `EXDEV` は 05 §4.4 の表のとおり `Other`)。
fn rename_error(e: io::Error, path: &FsPath, intact: bool) -> FsError {
    match e.raw_os_error() {
        Some(c)
            if intact
                && [libc::EXDEV, libc::ENOTSUP, libc::EOPNOTSUPP, libc::EBUSY].contains(&c) =>
        {
            FsError {
                kind: FsErrorKind::AtomicUnsupported,
                detail: None,
                source: Some(e),
            }
        }
        _ => map_io_error(e, path),
    }
}

/// システムコールの呼び出し `f` の前に、試験の差し替え (`hooks::fail`) を見る。配布ビルドでは `f()` そのもの。
fn hooked<T>(point: &str, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    match hooks::fail(point) {
        Some(e) => Err(e),
        None => f(),
    }
}

/// 一時ファイルの fsync の失敗のうち、FS が受け付けないだけのもの (警告で続ける。05 §4.1 手順 3、SAF-46)。
pub(crate) fn fsync_unsupported(e: &io::Error) -> bool {
    e.raw_os_error()
        .is_some_and(|c| [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS].contains(&c))
}

fn fsync_dir(dir: &Path) -> bool {
    hooked("fsync_dir", || File::open(dir).and_then(|d| fsync(&d))).is_ok()
}

impl UnixFs {
    /// 既存の T (`orig` は手順 0b の状態) を `tmp` で置き換える。他のプログラムが使用中の見込みの失敗 (`held_on_drvfs`) は、共有違反の
    /// 間隔で再試行する。失敗のたびに T が無傷かを、待った後には他者が T を変えていないかを確かめてからやり直す (手順 4b と同じ。
    /// 照合しない `Expect::Any` では見直さない)。
    // spec: 05 §4.1 手順 5・8、05 §4.3 の「使用中と権限の不足の見分け」(Issue #705)
    fn replace_existing(
        &self,
        tmp: &Path,
        target: &FsPath,
        orig: &FileMeta,
        expected: Expect,
        path: &FsPath,
    ) -> Result<(), ReplaceFailed> {
        let t = target.as_path();
        let mut waits = SharingWaits::default();
        loop {
            let Err(e) = hooked("replace", || fs::rename(tmp, t)) else {
                return Ok(());
            };
            hooks::point("replace_failed");
            // T が無傷か (手順 0b の値と同じか) を取り直して確かめる。無傷でなければ AtomicUnsupported にしない
            let intact = self
                .metadata(target)
                .is_ok_and(|now| same_file_state(orig, &now));
            let held = held_on_drvfs(&e, t);
            if !intact {
                return Err(ReplaceFailed::Uncertain(if held {
                    held_error(e)
                } else {
                    rename_error(e, path, false)
                }));
            }
            if !held {
                return Err(ReplaceFailed::Untouched(rename_error(e, path, true)));
            }
            if !waits.pause() {
                return Err(ReplaceFailed::Untouched(held_error(e)));
            }
            hooks::point("replace_waited");
            if expected == Expect::Any {
                continue;
            }
            match self.metadata(target) {
                Ok(now) if same_file_state(orig, &now) => {}
                Ok(now) => {
                    return Err(ReplaceFailed::Untouched(FsError::conflict(Some(
                        FileStamp::from_meta(&now, None),
                    ))));
                }
                // T が無いときも: もう rename を試しているので、他者が消したのか、失敗した rename の途中なのかを確かめられない。
                // 一時ファイルが新しい内容の唯一の写しかもしれない
                Err(_) => return Err(ReplaceFailed::Uncertain(held_error(e))),
            }
        }
    }

    /// 新規ファイルの第 3 の退路: 空の T を `O_EXCL` で作り、その上に `tmp` を rename する (上書きしない移動もハードリンクも
    /// 持たない FS だけ。WSL の `DrvFs` (後ろが FAT / exFAT)・macOS の exFAT など)。`tmp` は fsync 済みで、片付けは呼び側。
    /// `mode` は `tmp` を作った mode と同じもの。
    // spec: 05 §4.1 の「空の T の上への置き換え」(Issue #635)
    fn place_over_empty(&self, tmp: &Path, target: &FsPath, mode: u32) -> Result<(), FsError> {
        let t = target.as_path();
        let created_by_other = || {
            FsError::conflict(
                self.metadata(target)
                    .ok()
                    .map(|m| FileStamp::from_meta(&m, None)),
            )
        };
        // 1. 空の T を作り、識別を控えて閉じる (開いたままだと、POSIX の改名を持たない FS では下の rename が共有違反になり得る)
        let made = hooked("excl_create", || {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .custom_flags(libc::O_CLOEXEC)
                .open(t)
        });
        let created = match made {
            Ok(f) => f.metadata().ok().map(|m| (m.dev(), m.ino())),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(created_by_other()),
            Err(e) => return Err(over_empty_error(e, target)),
        };
        hooks::hit("kill_after_excl_create");
        hooks::point("after_excl_create");
        // 2. 調べ直す。他者が書いた・消したなら触れない。調べられなければ、空かどうかが分からないので置き換えない。識別が同じなら
        // 更新時刻も控え、片付けで確かめられるようにする (inode が安定しない FS では控えられないが、保存は続ける)
        let mine = match look_at_empty(t) {
            EmptyNow::Empty(id) => Some(id).filter(|id| created == Some((id.dev, id.ino))),
            EmptyNow::Written | EmptyNow::Gone => return Err(created_by_other()),
            EmptyNow::Unknown(e) => return Err(empty_left(e, false)),
        };
        // 3. 置き換える。他者が T を開いている見込みの失敗は、共有違反の間隔で再試行する。待つ間に他者が書く・作り直すことが
        // あるので、毎回調べ直してから置き換える
        let mut waits = SharingWaits::default();
        let mut held = false;
        let e = loop {
            let Err(e) = hooked("replace_empty", || fs::rename(tmp, t)) else {
                return Ok(());
            };
            hooks::point("replace_empty_failed");
            if !held_by_other(&e) {
                break e;
            }
            held = true;
            let waited = waits.pause();
            match look_at_empty(t) {
                EmptyNow::Empty(now)
                    if mine.is_none_or(|m| (m.dev, m.ino) == (now.dev, now.ino)) => {}
                EmptyNow::Gone if !waited => return Err(over_empty_error(e, target)),
                EmptyNow::Empty(_) | EmptyNow::Written | EmptyNow::Gone => {
                    return Err(created_by_other());
                }
                EmptyNow::Unknown(_) => return Err(empty_left(e, true)),
            }
            // 尽きた: 開いている相手がこれから書くかもしれないので、空の T を消さずに残す (削除の共有を許して開かれていると、
            // 消せてしまい、その後に書いた内容が失われる)
            if !waited {
                return Err(empty_left(e, true));
            }
        };
        // 4. ほかの失敗: 自分の空の T と確かめられるときだけ消す (途中で一度でも他者が開いている見込みなら消さない)
        Err(match discard_empty(t, mine.filter(|_| !held)) {
            EmptyCleanup::Gone => over_empty_error(e, target),
            EmptyCleanup::Left => empty_left(e, held),
            EmptyCleanup::Written => created_by_other(),
        })
    }
}

impl FileSystem for UnixFs {
    fn list_dir_names(&self, dir: &FsPath) -> Result<Vec<String>, FsError> {
        crate::fs_common::list_dir_names(dir)
    }

    fn read_dir(&self, dir: &FsPath, max_entries: usize) -> Result<eve_core::DirListing, FsError> {
        crate::read_dir::read_dir(dir, max_entries)
    }

    fn read_checked(
        &self,
        dir: &FsPath,
        name: &std::ffi::OsStr,
        max_len: u64,
        safe_dirs: &[FsPath],
        links: eve_core::DirLinks,
    ) -> Result<eve_core::CheckedRead, FsError> {
        crate::read_checked::read_checked(dir, name, max_len, safe_dirs, links)
    }

    fn metadata(&self, path: &FsPath) -> Result<FileMeta, FsError> {
        let p = path.as_path();
        fs::metadata(p)
            .map(|m| meta_of(p, &m))
            .map_err(|e| metadata_error(e, path))
    }

    fn canonicalize(&self, path: &FsPath) -> Result<FsPath, FsError> {
        fs::canonicalize(path.as_path())
            .map(FsPath::new)
            .map_err(|e| map_io_error(e, path))
    }

    fn open_read(&self, path: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
        crate::fs_common::open_read(path)
    }

    fn rename_no_replace(&self, from: &FsPath, to: &FsPath) -> Result<(), FsError> {
        // link の後に from を消せなかったときは従来どおり失敗として返す (呼び側は from が残っているのを前提にできる)
        match rename_no_replace(from.as_path(), to.as_path()) {
            Ok(None) => Ok(()),
            Ok(Some(e)) | Err(e) => Err(map_io_error(e, to)),
        }
    }

    state_dir_methods!();

    fn remove_file(&self, path: &FsPath) -> Result<(), FsError> {
        fs::remove_file(path.as_path()).map_err(|e| map_io_error(e, path))
    }

    // spec: 05 §4.1, 05 §4.3
    fn write_atomic(
        &self,
        path: &FsPath,
        data: &mut dyn ReadChunks,
        opts: &SaveOptions,
    ) -> Result<SaveReport, FsError> {
        let conflict = FsError::conflict;

        // 0a. シンボリックリンクなら最終リンク先 T を対象にする
        let target = resolve_target(path, opts.create_link_target)?;
        let target_path = FsPath::new(target.clone());
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        if !parent.is_dir() {
            return Err(FsError::with_detail(
                FsErrorKind::NotFound,
                FsErrorDetail::ParentMissing {
                    dir: FsPath::new(parent),
                },
            ));
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| FsError::new(FsErrorKind::InvalidPath))?;

        // 0b. 書き始める前の照合
        let existing: Option<FileMeta> = match self.metadata(&target_path) {
            Ok(m) => Some(m),
            Err(e) if e.kind == FsErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if let Some(m) = &existing
            && m.kind != FileKind::File
        {
            return Err(FsError::with_detail(
                FsErrorKind::InvalidPath,
                FsErrorDetail::NotAFile,
            ));
        }
        let current = existing.as_ref().map(|m| FileStamp::from_meta(m, None));
        match (opts.expected, &current) {
            (Expect::Absent, Some(_)) => return Err(conflict(current)),
            (Expect::Stamp(_), None) => return Err(conflict(None)),
            (Expect::Stamp(want), Some(have)) if !matches(&want, have) => {
                return Err(conflict(current));
            }
            _ => {}
        }
        if let Some(m) = &existing
            && m.nlink > 1
            && opts.hardlink != HardlinkPolicy::BreakLink
        {
            return Err(FsError::with_detail(
                FsErrorKind::AtomicUnsupported,
                FsErrorDetail::Hardlink { nlink: m.nlink },
            ));
        }
        // 書込権限の無い T: rename は置き換えてしまうので、「読み取り専用を解除して保存」(FR-116) の確認を経たときだけ置換する
        // (mode は下で T のものを写すので、解除は置換の間だけになる。Windows の手順 5b と同じ結果)
        if existing.as_ref().is_some_and(|m| m.readonly) && !opts.clear_readonly && my_euid() != 0 {
            return Err(FsError::new(FsErrorKind::PermissionDenied));
        }
        let orig_meta = existing.as_ref().and_then(|_| fs::metadata(&target).ok());

        // 1. 一時ファイル (`O_EXCL`)。T が在る・`private` なら 0600 で作り、下で T の mode に合わせる。
        // 新規は 0666 (umask が掛かる。通常の新規ファイルと同じ)
        let tmp: PathBuf = parent.join(sibling_name(&name, "tmp"));
        let mut warnings = Vec::new();
        // 0d. 保存中フラグ (一時ファイルを作る前。rename は退避名を作らないので bak は無い)
        let mut flag = FlagGuard::begin(
            self.state_dir(),
            opts.state_file,
            &target,
            if existing.is_some() {
                SaveMethod::Atomic
            } else {
                SaveMethod::NewFile
            },
            &tmp,
            None,
            &mut warnings,
        );
        let mode = if existing.is_some() || opts.private {
            0o600
        } else {
            0o666
        };
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .custom_flags(libc::O_CLOEXEC)
            .open(&tmp)
        {
            Ok(f) => f,
            // 親に書込権限がない (一時ファイルを作れない): 確認付きの直接上書きへ (05 §4.4)
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                flag.remove();
                return Err(FsError::new(FsErrorKind::AtomicUnsupported));
            }
            Err(e) => {
                flag.remove();
                return Err(map_io_error(e, path));
            }
        };
        hooks::hit("kill_after_tmp_alloc");
        // 中断の後片付け: 一時ファイルを消せた (または既に無い) ときだけ保存中フラグを消す。消せなければフラグを残し、
        // 次の起動の走査が一時ファイルを見つけられるようにする (05 §4.1 手順 8、docs/review/v0.3-findings.md の SAF-10)。
        // 「既に無い」は、T が在ってフォルダの中身が見えているときだけ信じる (外れたボリュームも ENOENT を返す。Issue #704)
        let abort = |file: Option<File>, flag: &mut FlagGuard| {
            drop(file);
            match hooked("unlink_tmp", || fs::remove_file(&tmp)) {
                // 消せなければフラグを残し、名前をログに残す (05 §4.1 手順 8)
                Err(e) if e.kind() != io::ErrorKind::NotFound => flag.log_leftover_tmp(&tmp, &e),
                Err(_) if !target.is_file() => {}
                _ => flag.remove(),
            }
        };

        // 1b. 他ユーザー所有の判定 (本文を書く前): 一時ファイルの所有者が T と違えば、置換すると所有者が変わる。
        // root (所有者を写す preserve.security のとき) は、ここで fchown(uid, gid) して fstat で確かめる (SAF-37。root_squash・
        // 名前空間に写っていない uid・黙って何もしない FS では合わない)。合わなければ、または root でなければ、空の一時ファイルと
        // フラグを消して確認付きの直接上書きへ (本文を他人の所有のファイルに書かない)。uid を固定・写像して見せる FS
        // (sshfs・CIFS・all_squash 等) では同じ uid に見えるので置換を続ける (05 §4.1 手順 1b・§4.4 の表。
        // docs/review/v0.3-findings.md の SAF-36)
        if let Some(om) = &orig_meta
            && tmp_owner(&file) != Some(om.uid())
        {
            let fixed = my_euid() == 0
                && opts.preserve.security
                && hooked("fchown", || {
                    std::os::unix::fs::fchown(&file, Some(om.uid()), Some(om.gid()))
                })
                .is_ok()
                && tmp_owner(&file) == Some(om.uid());
            if !fixed {
                abort(Some(file), &mut flag);
                return Err(FsError::new(FsErrorKind::AtomicUnsupported));
            }
        }

        // 2. 本文 (書いたバイト数は手順 7 で控える長さ)
        let mut written_len: u64 = 0;
        loop {
            match data.next_chunk() {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(chunk) {
                        abort(Some(file), &mut flag);
                        return Err(map_io_error(e, path));
                    }
                    written_len += chunk.len() as u64;
                }
                Ok(None) => break,
                Err(e) => {
                    abort(Some(file), &mut flag);
                    return Err(match e {
                        ChunkError::Io(err) => err,
                        _ => FsError::new(FsErrorKind::SourceFailed),
                    });
                }
            }
        }

        hooks::hit("kill_after_tmp_write");

        // 3. fsync (ext4 の data=ordered でも rename の前の fsync は要る)。警告で続けるのは FS が受け付けないときだけで、
        // EIO・ENOSPC 等 (データが届いていない恐れ) は置換に進まず T を残す (05 §4.1 手順 3。docs/review/v0.3-findings.md の SAF-46)
        if opts.fsync != FsyncLevel::None
            && let Err(e) = hooked("fsync", || fsync(&file))
        {
            if fsync_unsupported(&e) {
                warnings.push(SaveWarning::FsyncFailed);
            } else {
                abort(Some(file), &mut flag);
                return Err(map_io_error(e, path));
            }
        }

        // 4. グループと mode (fchown → fchmod の順。所有者は手順 1b で合わせてある。setuid / setgid は保たない)、xattr と POSIX ACL
        if let Some(om) = &orig_meta {
            let mut lost: Vec<AttrKind> = Vec::new();
            let mut lose = |k: AttrKind| {
                if !lost.contains(&k) {
                    lost.push(k);
                }
            };
            let m = om.permissions().mode();
            // 一時ファイルのグループが T と同じか (同じでなければ、元の mode や ACL を当てると別のグループに読める)
            let mut same_group = true;
            if opts.preserve.security {
                let gid = om.gid();
                let gid_is = |f: &File| f.metadata().is_ok_and(|x| x.gid() == gid);
                same_group = gid_is(&file);
                // 所有者は手順 1b で T と同じと確かめてある。ここで合わせるのはグループだけで、所属していないグループ (EPERM)
                // ならグループのビットを落として警告する
                if !same_group {
                    if hooked("fchown_group", || {
                        std::os::unix::fs::fchown(&file, None, Some(gid))
                    })
                    .is_err()
                    {
                        lose(AttrKind::Security);
                    }
                    // chown を黙って何もしない FS (vfat の quiet・unix 拡張の無い CIFS 等) があるので、結果は fstat で見る
                    same_group = gid_is(&file);
                }
                // グループを合わせられなかったら、元の mode を別のグループに当てない。所有者のビットだけにする
                // (05 §4.1 手順 4。docs/review/v0.3-findings.md の SAF-09)
                let mode = if same_group { m & 0o1777 } else { m & 0o700 };
                let chmod_failed = file
                    .set_permissions(fs::Permissions::from_mode(mode))
                    .is_err();
                if chmod_failed || m & 0o6000 != 0 {
                    lose(AttrKind::Security);
                }
            }
            if opts.preserve.streams_xattr || opts.preserve.security {
                copy_xattrs(&target, &file, same_group)
                    .into_iter()
                    .for_each(&mut lose);
                // T に ACL が無いのに親の既定 ACL を tmp が継承すると、元と違う相手に読める (05 §4.3)
                if opts.preserve.security
                    && get_xattr_at(&target, ACL_ACCESS).is_err()
                    && get_xattr_at(&parent, ACL_DEFAULT).is_ok()
                {
                    lose(AttrKind::Security);
                }
            }
            if opts.preserve.security && !same_group {
                // xattr の複製の後にもう一度当てる (ACL が付いていれば mask を 0 にして、名前付きの項目も効かなくする)
                let _ = file.set_permissions(fs::Permissions::from_mode(m & 0o700));
            }
            if !lost.is_empty() {
                warnings.push(SaveWarning::AttrsNotPreserved { what: lost });
            }
            // 他の利用者からの権限が元より狭くなったか (グループを合わせられなかった・chmod に失敗した)。最後の mode で判定する
            let final_mode = file.metadata().map_or(0, |x| x.permissions().mode());
            if opts.preserve.security && (m & 0o077) & !final_mode != 0 {
                warnings.push(SaveWarning::PermissionNarrowed);
            }
        }
        // 3b. 閉じる前に fd で識別を控え、閉じた後にパスで更新時刻と、置換をまたいで識別が保たれる FS かを控える
        // (fstat が失敗したら、取り直したパスの識別に退く (`Written::with_reread`。別のファイルのものかもしれないので、`verify`
        // は更新時刻も比べる)。statfs が失敗したら保たれない側)
        // (閉じるときに更新時刻を付け直す FS (Windows の FAT 系と、それを後ろに持つ 9p など) がある。05 §4.1 手順 7)
        let tmp_id = file.metadata().ok().map(|m| FileId {
            volume: m.dev(),
            index: u128::from(m.ino()),
        });
        drop(file);
        let written = Written::replaced(tmp_id, written_len)
            .with_reread(self.metadata(&FsPath::new(tmp.clone())).ok().as_ref());
        let across_replace = crate::sys::fs_class(&tmp).across_replace;
        hooks::hit("kill_after_flush");

        // 4b. 置換の直前の照合
        if opts.expected != Expect::Any {
            let now = match self.metadata(&target_path) {
                Ok(m) => Some(m),
                Err(e) if e.kind == FsErrorKind::NotFound => None,
                Err(e) => {
                    abort(None, &mut flag);
                    return Err(e);
                }
            };
            let stale = match (&existing, &now) {
                (Some(a), Some(b)) => !same_file_state(a, b),
                (None, None) => false,
                _ => true,
            };
            if stale {
                abort(None, &mut flag);
                return Err(conflict(
                    now.as_ref().map(|m| FileStamp::from_meta(m, None)),
                ));
            }
        }

        hooks::hit("kill_before_rename");

        // 5. 置換 (終了の経路はここが済むまで待つ)。門が閉じていれば (終了が確定した) 元のファイルに触れずに止める。状態
        // ディレクトリに触れる後片付けの前にガードを落とす (05 §4.1 の「置換中の計数」)
        let Some(replacing) = self.replacing.guard(&target_path.display()) else {
            abort(None, &mut flag);
            return Err(FsError::new(FsErrorKind::SourceFailed));
        };
        hooks::point("before_replace");
        let mut leftover_tmp = None;
        let method = if let Some(orig) = &existing {
            if let Err(failed) =
                self.replace_existing(&tmp, &target_path, orig, opts.expected, path)
            {
                drop(replacing);
                let (mut e, uncertain) = match failed {
                    ReplaceFailed::Untouched(e) => (e, false),
                    ReplaceFailed::Uncertain(e) => (e, true),
                };
                // 無傷と確かめられなければ、一時ファイルは新しい内容の唯一の写しかもしれない: フラグと一緒に残し、core に
                // 伝える (05 §4.1 手順 8、03 §9.7.1 の (a)。Windows の `ReplacedMovedToBackup` と揃える)
                if uncertain && !opts.state_file {
                    if let Some(os) = &e.source {
                        flag.log_leftover_tmp(&tmp, os);
                    }
                    e.detail = Some(FsErrorDetail::TargetUncertain);
                    return Err(e);
                }
                abort(None, &mut flag);
                return Err(e);
            }
            SaveMethod::Atomic
        } else {
            match rename_no_replace(&tmp, &target) {
                Ok(None) => {}
                // link で T は完成している: 成功として返す。一時ファイル (T のハードリンク) は消さずに名前をログに残し、
                // 保存中フラグを残して起動時の走査に片付けを任せる (05 §4.1「新規ファイル」。docs/review/v0.3-findings.md の SAF-40)
                Ok(Some(e)) => {
                    warnings.push(SaveWarning::TempNotRemoved {
                        path: FsPath::new(tmp.clone()),
                    });
                    leftover_tmp = Some(e);
                }
                // 上書きしない移動もハードリンクも持たない FS: 空の T の上に置き換える (05 §4.1、Issue #635)
                Err(e) if neither_move_nor_link(&e) => {
                    // 空の T だけが先にディスクに届いて一時ファイルの名前が失われないように、フォルダを先に fsync する (失敗は警告)
                    if opts.fsync != FsyncLevel::None
                        && hooked("fsync_dir_tmp", || {
                            File::open(&parent).and_then(|d| fsync(&d))
                        })
                        .is_err()
                        && !warnings.contains(&SaveWarning::FsyncFailed)
                    {
                        warnings.push(SaveWarning::FsyncFailed);
                    }
                    if let Err(e) = self.place_over_empty(&tmp, &target_path, mode) {
                        abort(None, &mut flag);
                        return Err(e);
                    }
                }
                Err(e) => {
                    drop(replacing);
                    abort(None, &mut flag);
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        let cur = self
                            .metadata(&target_path)
                            .ok()
                            .map(|m| FileStamp::from_meta(&m, None));
                        return Err(conflict(cur));
                    }
                    return Err(map_io_error(e, path));
                }
            }
            SaveMethod::NewFile
        };
        hooks::hit("kill_after_rename");
        // 6. ディレクトリの fsync (失敗は警告)
        if opts.fsync != FsyncLevel::None
            && !fsync_dir(&parent)
            && !warnings.contains(&SaveWarning::FsyncFailed)
        {
            warnings.push(SaveWarning::FsyncFailed);
        }
        drop(replacing);

        hooks::point("after_replace");
        // 7. 事後: 置換後の T が自分の書いたものかを確かめて new_stamp にする (rename・renameat2・link の退路のどれも同じ規則)。
        // 確かめられなければ自分の書いた値を返して警告を積む (次の保存の照合は、中身が同じでなければ Conflict になる)。
        // 事後の metadata を取れなくても、T はもう新しい内容なので保存は成功のまま返し、自分の書いた値と警告にする
        // (後片付けも同じに行う。直接上書きの SAF-20 と揃える。Issue #637)
        let after = self.metadata(&target_path).ok();
        let new_stamp = save_check::after_replace(&written, after.as_ref(), across_replace)
            .into_stamp(&mut warnings);
        // 8. 成功: フラグ (と同じキーに残る他の記録) を消す。一時ファイルが残ったときは自分のフラグを残す (SAF-40)
        match leftover_tmp {
            Some(e) => flag.log_leftover_tmp(&tmp, &e),
            None => flag.finish_success(),
        }
        Ok(SaveReport {
            method,
            new_stamp,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_common::SHARING_RETRY_MS;
    use eve_core::{Expect, SaveOptions};
    use std::time::Duration;

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("eve-unixfs-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Tmp(d)
        }
        fn p(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct Bytes<'a>(Option<&'a [u8]>);

    impl ReadChunks for Bytes<'_> {
        fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
            Ok(self.0.take())
        }
    }

    fn save(fs_: &UnixFs, p: &Path, body: &[u8], expected: Expect) -> Result<SaveReport, FsError> {
        fs_.write_atomic(
            &FsPath::new(p.to_path_buf()),
            &mut Bytes(Some(body)),
            &SaveOptions::user_file(expected),
        )
    }

    fn leftovers(t: &Tmp) -> Vec<String> {
        fs::read_dir(&t.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".eve-"))
            .collect()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ローカルの_fs_の識別は同じファイルの判定に使う() {
        // 一時ディレクトリはローカル (ext4・tmpfs 等): 識別を信頼する (05 §5.4 の (1))。ディレクトリは識別を判定に使わない
        use eve_core::FsKind;
        let t = Tmp::new("fsclass");
        fs::write(t.p("a.txt"), b"a").unwrap();
        let ufs = UnixFs::default();
        let m = ufs.metadata(&FsPath::new(t.p("a.txt"))).unwrap();
        if m.fs_kind == FsKind::Network {
            return; // 一時ディレクトリがネットワーク上の環境では確かめない
        }
        assert_eq!(m.fs_kind, FsKind::Local);
        assert!(m.file_id_unique);
        assert!(!ufs.metadata(&FsPath::new(&t.0)).unwrap().file_id_unique);
    }

    // verifies: NFR-401
    #[test]
    fn 新規と上書きの保存で内容と_mode_を保ち_一時ファイルを残さない() {
        let t = Tmp::new("save");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        let r = save(&ufs, &a, b"one\n", Expect::Absent).unwrap();
        assert_eq!(r.method, SaveMethod::NewFile);
        assert_eq!(fs::read(&a).unwrap(), b"one\n");
        fs::set_permissions(&a, fs::Permissions::from_mode(0o640)).unwrap();
        let stamp = FileStamp::from_meta(&ufs.metadata(&FsPath::new(a.clone())).unwrap(), None);
        let r = save(&ufs, &a, b"two\n", Expect::Stamp(stamp)).unwrap();
        assert_eq!(r.method, SaveMethod::Atomic);
        assert_eq!(fs::read(&a).unwrap(), b"two\n");
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o7777,
            0o640
        );
        assert_eq!(
            r.new_stamp.file_id,
            ufs.metadata(&FsPath::new(a.clone())).unwrap().file_id
        );
        assert!(leftovers(&t).is_empty(), "{:?}", leftovers(&t));
    }

    #[test]
    fn setuid_は保たずに警告する() {
        let t = Tmp::new("setuid");
        let ufs = UnixFs::default();
        let a = t.p("a.sh");
        fs::write(
            &a,
            b"#!/bin/sh
",
        )
        .unwrap();
        fs::set_permissions(&a, fs::Permissions::from_mode(0o4755)).unwrap();
        let r = save(
            &ufs,
            &a,
            b"#!/bin/sh
true
",
            Expect::Any,
        )
        .unwrap();
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o7777,
            0o755
        );
        assert!(r.warnings.iter().any(|w| matches!(
            w,
            SaveWarning::AttrsNotPreserved { what } if what.contains(&AttrKind::Security)
        )));
    }

    #[test]
    fn 書込権限の無いファイルは解除の確認を経たときだけ置換し_mode_を保つ() {
        if euid() == 0 {
            return; // root は書込権限に縛られない
        }
        let t = Tmp::new("readonly");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"orig").unwrap();
        fs::set_permissions(&a, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(ufs.metadata(&FsPath::new(a.clone())).unwrap().readonly);
        let e = save(&ufs, &a, b"x", Expect::Any).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::PermissionDenied);
        assert_eq!(fs::read(&a).unwrap(), b"orig");
        let mut opts = SaveOptions::user_file(Expect::Any);
        opts.clear_readonly = true;
        ufs.write_atomic(&FsPath::new(a.clone()), &mut Bytes(Some(b"x")), &opts)
            .unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"x");
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o7777,
            0o444
        );
        let actual = leftovers(&t);
        assert!(actual.is_empty(), "{actual:?}");
    }

    #[test]
    fn 照合が合わなければ何も書かず_conflict() {
        let t = Tmp::new("conflict");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"orig").unwrap();
        let e = save(&ufs, &a, b"x", Expect::Absent).unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { current: Some(_) }));
        let mut stale = FileStamp::from_meta(&ufs.metadata(&FsPath::new(a.clone())).unwrap(), None);
        stale.len += 1;
        let e = save(&ufs, &a, b"x", Expect::Stamp(stale)).unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { .. }));
        assert_eq!(fs::read(&a).unwrap(), b"orig");
        let actual = leftovers(&t);
        assert!(actual.is_empty(), "{actual:?}");
    }

    #[test]
    fn シンボリックリンクはリンク先を更新しリンクは保つ_ダングリングは理由つき() {
        let t = Tmp::new("link");
        let ufs = UnixFs::default();
        let real = t.p("real.txt");
        fs::write(&real, b"r").unwrap();
        let link = t.p("link.txt");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&ufs, &link, b"new", Expect::Any).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&real).unwrap(), b"new");
        let dangling = t.p("d.txt");
        std::os::unix::fs::symlink(t.p("missing.txt"), &dangling).unwrap();
        let e = save(&ufs, &dangling, b"x", Expect::Any).unwrap_err();
        assert!(matches!(e.detail, Some(FsErrorDetail::DanglingLink { .. })));
    }

    #[test]
    fn ハードリンクは既定で原子的置換をしない() {
        let t = Tmp::new("hard");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"a").unwrap();
        fs::hard_link(&a, t.p("b.txt")).unwrap();
        let e = save(&ufs, &a, b"x", Expect::Any).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::AtomicUnsupported);
        assert!(matches!(
            e.detail,
            Some(FsErrorDetail::Hardlink { nlink: 2 })
        ));
    }

    #[test]
    fn user_の_xattr_を保つ() {
        let t = Tmp::new("xattr");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"a").unwrap();
        let f = File::open(&a).unwrap();
        if set_xattr(&f, b"user.eve_test", b"v1").is_err() {
            // この FS は user xattr に対応しない: 試験を省く
            return;
        }
        drop(f);
        let r = save(&ufs, &a, b"b", Expect::Any).unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        assert_eq!(get_xattr_at(&a, b"user.eve_test").unwrap(), b"v1");
    }

    // T を読むために開けなくても、拡張属性を黙って失わない: 値を読めなければ警告する (読む権限の無い T。DrvFs の共有なしで
    // 開かれた T はパスで読めて写る。実機の試験は drvfs_in_use)
    // spec: 05 §4.3 の「xattr / ACL の複製」
    // verifies: FR-106
    #[test]
    fn 読めない_t_の_xattr_を黙って失わない() {
        if euid() == 0 {
            return; // root は読む権限に縛られない
        }
        let t = Tmp::new("xattr-unreadable");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"a").unwrap();
        if set_xattr(&File::open(&a).unwrap(), b"user.eve_test", b"v1").is_err() {
            return; // この FS は user xattr に対応しない
        }
        fs::set_permissions(&a, fs::Permissions::from_mode(0o200)).unwrap();
        let r = save(&ufs, &a, b"b", Expect::Any).unwrap();
        assert_eq!(
            r.warnings,
            vec![SaveWarning::AttrsNotPreserved {
                what: vec![AttrKind::StreamsXattr]
            }]
        );
    }

    #[test]
    fn 親が無ければ_parent_missing_で_errno_を写す() {
        let t = Tmp::new("parent");
        let ufs = UnixFs::default();
        let e = save(&ufs, &t.p("no/such/a.txt"), b"x", Expect::Any).unwrap_err();
        assert!(matches!(
            e.detail,
            Some(FsErrorDetail::ParentMissing { .. })
        ));
        let e = map_io_error(
            io::Error::from_raw_os_error(libc::ENOSPC),
            &FsPath::new(t.p("x")),
        );
        assert_eq!(e.kind, FsErrorKind::DiskFull);
    }

    // ---- システムコールの失敗の差し替え (hooks::inject_errno、docs/review/v0.3-findings.md の STR-T10) ----
    // `inject_errno` の戻り値は、落とすときにその点を通ったかを確かめる (通らずに試験が通るのを防ぐ)。

    fn stamp_of(ufs: &UnixFs, p: &Path) -> Expect {
        Expect::Stamp(FileStamp::from_meta(
            &ufs.metadata(&FsPath::new(p.to_path_buf())).unwrap(),
            None,
        ))
    }

    /// 保存中フラグを書く `UnixFs` (状態ディレクトリは `t` の下の `state`)。中断の後にフラグが残らないことを確かめる (05 §4.1 手順 8)。
    fn with_state(t: &Tmp) -> UnixFs {
        let sd = t.p("state");
        fs::create_dir_all(&sd).unwrap();
        UnixFs::new(sd)
    }

    fn leftovers_outside_state(t: &Tmp) -> Vec<String> {
        leftovers(t).into_iter().filter(|n| n != "state").collect()
    }

    // SAF-41: 中断の後片付けで一時ファイルを消せなければ、保存中フラグを残し、一時ファイルの名前を状態ディレクトリのログに残す
    // (05 §4.1 手順 8。本文は書かない)
    #[test]
    fn 中断の後に一時ファイルを消せなければ名前をログに残しフラグも残す() {
        let t = Tmp::new("unlink-tmp");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(
            &a, b"old
",
        )
        .unwrap();
        let expect = stamp_of(&ufs, &a);
        let _r = hooks::inject_errno("replace", libc::EIO);
        let _u = hooks::inject_errno("unlink_tmp", libc::EACCES);
        save(
            &ufs,
            &a,
            b"secret body
",
            expect,
        )
        .unwrap_err();
        assert_eq!(
            fs::read(&a).unwrap(),
            b"old
",
            "T は無傷"
        );
        let tmp = leftovers_outside_state(&t)
            .into_iter()
            .find(|n| n != "a.txt")
            .expect("一時ファイルが残る");
        let log = fs::read_to_string(t.p("state").join("log").join("evoeditor.log")).unwrap();
        assert!(log.contains(&tmp), "{log}");
        assert!(!log.contains("secret body"), "本文は書かない: {log}");
        // 保存中フラグのファイルが残る (自分のプロセスの記録なので list_inflight には出ない)
        let flags: Vec<_> = fs::read_dir(t.p("state").join("recovery").join("inflight"))
            .unwrap()
            .flatten()
            .flat_map(|k| fs::read_dir(k.path()).unwrap().flatten())
            .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
            .collect();
        assert_eq!(flags.len(), 1, "フラグは残る");
    }

    // Issue #704: 保存中にボリュームが外れると、一時ファイルの削除も ENOENT になる。T が見えなければフラグを残す (05 §4.1 手順 8)
    #[test]
    fn 後片付けの削除が_enoent_なら_t_が見えるときだけフラグを消す() {
        for t_seen in [true, false] {
            let t = Tmp::new(&format!("unlink-enoent-{t_seen}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let (point, expect) = if t_seen {
                fs::write(&a, b"old\n").unwrap();
                ("replace", stamp_of(&ufs, &a))
            } else {
                ("rename_noreplace", Expect::Absent)
            };
            let _r = hooks::inject_errno(point, libc::EIO);
            let _u = hooks::inject_errno("unlink_tmp", libc::ENOENT);
            save(&ufs, &a, b"new\n", expect).unwrap_err();
            let flags = fs::read_dir(t.p("state").join("recovery").join("inflight"))
                .unwrap()
                .flatten()
                .flat_map(|k| fs::read_dir(k.path()).unwrap().flatten())
                .count();
            assert_eq!(flags, usize::from(!t_seen), "t_seen={t_seen}");
        }
    }

    // SAF-23: 置換の rename が EXDEV / ENOTSUP で、取り直した T が無傷なら AtomicUnsupported (core が確認の後に直接上書きへ進む、
    // 05 §4.4 の表)。T・一時ファイル・保存中フラグも、本物の失敗と同じく片付く
    #[test]
    fn 置換の_rename_が_exdev_や_enotsup_で_t_が無傷なら_atomic_unsupported() {
        for errno in [libc::EXDEV, libc::ENOTSUP, libc::EOPNOTSUPP] {
            let t = Tmp::new(&format!("xdev{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _g = hooks::inject_errno("replace", errno);
            let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
            assert_eq!(e.kind, FsErrorKind::AtomicUnsupported, "errno {errno}");
            assert_eq!(fs::read(&a).unwrap(), b"old\n", "T は無傷");
            assert!(
                leftovers_outside_state(&t).is_empty(),
                "一時ファイルを片付ける: {:?}",
                leftovers(&t)
            );
            assert!(
                ufs.list_inflight().unwrap().is_empty(),
                "保存中フラグを消す"
            );
        }
    }

    // SAF-23 の守り: T が無傷でない (誰かが変えた) なら、EXDEV でも AtomicUnsupported にしない (直接上書きで他人の変更を潰さない)
    #[test]
    fn t_が無傷でなければ_exdev_でも_atomic_unsupported_にしない() {
        let p = FsPath::new(PathBuf::from("/x/a.txt"));
        let e = rename_error(io::Error::from_raw_os_error(libc::EXDEV), &p, false);
        assert_ne!(e.kind, FsErrorKind::AtomicUnsupported);
        let e = rename_error(io::Error::from_raw_os_error(libc::EXDEV), &p, true);
        assert_eq!(e.kind, FsErrorKind::AtomicUnsupported);
    }

    // 置換の rename の他の失敗 (EIO) は AtomicUnsupported にしない (直接上書きへ進めない)
    #[test]
    fn 置換の_rename_が_eio_なら_atomic_unsupported_にしない() {
        let t = Tmp::new("eio");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let _g = hooks::inject_errno("replace", libc::EIO);
        let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
        assert_ne!(e.kind, FsErrorKind::AtomicUnsupported);
        assert_eq!(fs::read(&a).unwrap(), b"old\n");
        assert!(
            leftovers_outside_state(&t).is_empty(),
            "{:?}",
            leftovers(&t)
        );
        let actual = ufs.list_inflight().unwrap();
        assert!(actual.is_empty(), "{actual:?}");
    }

    // 置換の rename が失敗し、T が消えた・入れ替わった (無傷と確かめられない): 新しい内容の唯一の写しかもしれない一時ファイルと
    // 保存中フラグを残し、core に伝える。状態ファイルはフラグが無いので残さない
    // spec: 05 §4.1, 03 §9.7.1 の (a)
    // verifies: FR-107
    #[test]
    fn 置換に失敗して_t_が無傷と確かめられなければ一時ファイルとフラグを残す() {
        for replaced in [false, true] {
            for errno in [libc::EIO, libc::EXDEV, libc::EACCES] {
                let t = Tmp::new(&format!("uncertain{errno}{replaced}"));
                let ufs = with_state(&t);
                let a = t.p("a.txt");
                fs::write(&a, b"old\n").unwrap();
                let expect = stamp_of(&ufs, &a);
                let target = a.clone();
                hooks::on_point("before_replace", move || {
                    fs::remove_file(&target).unwrap();
                    if replaced {
                        fs::write(&target, b"other writer\n").unwrap();
                    }
                });
                let _g = hooks::inject_errno("replace", errno);
                let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
                assert_eq!(e.detail, Some(FsErrorDetail::TargetUncertain), "{errno}");
                assert!(e.target_suspect());
                assert_ne!(e.kind, FsErrorKind::AtomicUnsupported, "{errno}");
                let left = leftovers_outside_state(&t);
                assert_eq!(left.len(), 1, "{left:?}");
                assert_eq!(fs::read(t.p(&left[0])).unwrap(), b"new\n");
                assert_eq!(flag_files(&t), 1);
            }
        }
        let t = Tmp::new("uncertain-state");
        let ufs = with_state(&t);
        let a = t.p("s.toml");
        fs::write(&a, b"old\n").unwrap();
        let target = a.clone();
        hooks::on_point("before_replace", move || fs::remove_file(&target).unwrap());
        let _g = hooks::inject_errno("replace", libc::EIO);
        let opts = SaveOptions {
            state_file: true,
            ..SaveOptions::user_file(Expect::Any)
        };
        let r = ufs.write_atomic(&FsPath::new(a), &mut Bytes(Some(b"new\n")), &opts);
        assert!(r.is_err());
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
    }

    /// `run_job` に渡す時計 (進まない)。
    struct StoppedClock;

    impl eve_core::Clock for StoppedClock {
        fn now(&self) -> eve_core::Tick {
            eve_core::Tick(0)
        }
    }

    /// 実ファイルの `UnixFs` でジョブを終わりまで走らせ、最後の結果を返す。
    fn run(t: &Tmp, kind: eve_core::JobKind) -> eve_core::JobResult {
        let ctx = crate::path::PathCtx {
            cwd: t.0.to_string_lossy().into_owned(),
            home: None,
        };
        let dirs = crate::dirs::Dirs::resolve_unix(&|_| None, None);
        let ports = eve_core::JobPorts {
            stdin: None,
            fs: std::sync::Arc::new(with_state(t)),
            clock: std::sync::Arc::new(StoppedClock),
            paths: std::sync::Arc::new(crate::dirs::UnixPaths::new(dirs, ctx, None)),
        };
        let cancel = eve_core::CancelToken::new();
        let mut out = Vec::new();
        let mut next = Some(eve_core::JobRequest {
            id: eve_view::JobId(1),
            doc: None,
            base: eve_view::Revision(0),
            kind,
        });
        while let Some(req) = next {
            let (id, doc, base) = (req.id, req.doc, req.base);
            let step = eve_core::run_job(req, &ports, &cancel, &mut |r| out.push(r));
            next = step.requeue(id, doc, base, &cancel, &mut |r| out.push(r));
        }
        out.pop().expect("結果がある").body
    }

    /// 残っている保存中フラグを、終わったプロセスが書いたものに付け替える (次の起動から見た形)。付け替えた数を返す。
    fn disown_flags(t: &Tmp) -> usize {
        let dead = 0xFFFF_FFF0_u32;
        let mine = format!("pid = {}\n", std::process::id());
        let mut n = 0;
        for key in fs::read_dir(t.p("state").join("recovery").join("inflight"))
            .unwrap()
            .flatten()
        {
            // 同じフォルダに作るので、先に列挙し終える
            let flags: Vec<_> = fs::read_dir(key.path()).unwrap().flatten().collect();
            for (i, e) in flags.iter().enumerate() {
                let body = fs::read_to_string(e.path()).unwrap();
                assert!(body.contains(&mine), "{body}");
                let body = body.replace(&mine, &format!("pid = {dead}\n"));
                fs::write(key.path().join(format!("{dead}-{}.toml", 900 + i)), body).unwrap();
                fs::remove_file(e.path()).unwrap();
                n += 1;
            }
        }
        n
    }

    // 置換に失敗して残した一時ファイル (新しい内容の唯一の写しかもしれない) の記録は、開く読込・同じ T への次の保存の成功・
    // 起動時の走査のどれでも消えず、次の起動で提案される (#709 の規則と Issue #704 の規則の組)
    // spec: 05 §4.1 手順 7・8, 05 §4.6
    // verifies: FR-107, NFR-301
    #[test]
    fn 無傷と確かめられない失敗の記録は消えずに次の起動で提案される() {
        for (replaced, saved_again) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let t = Tmp::new(&format!("uncertain-next-{replaced}-{saved_again}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let target = a.clone();
            hooks::on_point("before_replace", move || {
                fs::remove_file(&target).unwrap();
                if replaced {
                    fs::write(&target, b"other writer\n").unwrap();
                }
            });
            {
                let _g = hooks::inject_errno("replace", libc::EIO);
                let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
                assert_eq!(e.detail, Some(FsErrorDetail::TargetUncertain));
            }
            let case = format!("replaced={replaced} saved_again={saved_again}");
            run(
                &t,
                eve_core::JobKind::Open {
                    path: FsPath::new(a.clone()),
                    opts: eve_core::OpenOptions::default(),
                    known_ids: Vec::new(),
                },
            );
            assert_eq!(flag_files(&t), 1, "{case}: 開く読込");
            if saved_again {
                save(&ufs, &a, b"again\n", Expect::Any).unwrap();
                assert_eq!(flag_files(&t), 1, "{case}: 保存の後片付け");
            }
            assert_eq!(disown_flags(&t), 1, "{case}");
            let r = run(&t, eve_core::JobKind::LeftoverScan { walk: None });
            let eve_core::JobResult::LeftoversFound { leftovers } = r else {
                panic!("{r:?}");
            };
            assert_eq!(leftovers.len(), 1, "{case}: {leftovers:?}");
            let l = &leftovers[0];
            assert_eq!(l.kind, eve_core::LeftoverKind::Tmp, "{case}");
            let tmp = l.tmp.as_ref().expect("一時ファイルの場所");
            assert_eq!(fs::read(tmp.as_path()).unwrap(), b"new\n", "{case}");
            assert_eq!(flag_files(&t), 1, "{case}: 片付けるまで残す");
        }
    }

    // 終了が確定した後 (門が閉じている) に止めた保存は、T に触れず、一時ファイルもフラグも残さない
    // spec: 05 §4.1 の「置換中の計数」、05 §4.1 手順 8
    #[test]
    fn 門が閉じて止めた保存は一時ファイルもフラグも残さない() {
        for existing in [true, false] {
            let t = Tmp::new(&format!("gate-{existing}"));
            let count = eve_core::ReplacingCount::default();
            let ufs = with_state(&t).with_replacing(count.clone());
            let a = t.p("a.txt");
            let expect = if existing {
                fs::write(&a, b"old\n").unwrap();
                stamp_of(&ufs, &a)
            } else {
                Expect::Absent
            };
            assert!(count.close_if_idle());
            let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
            assert_eq!(e.kind, FsErrorKind::SourceFailed);
            assert_eq!(fs::read(&a).ok(), existing.then(|| b"old\n".to_vec()));
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
            assert_eq!(flag_files(&t), 0, "existing={existing}");
        }
    }

    // REF-07: 上書きしない移動 (Linux は renameat2) を使えない FS では、ハードリンク + 削除で新規ファイルを作る
    #[test]
    fn 上書きしない移動が使えなければハードリンクで新規ファイルを作る() {
        for errno in [libc::ENOSYS, libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP] {
            let t = Tmp::new(&format!("noreplace{errno}"));
            let ufs = UnixFs::default();
            let a = t.p("a.txt");
            let _g = hooks::inject_errno("rename_noreplace", errno);
            let r = save(&ufs, &a, b"one\n", Expect::Absent).unwrap();
            assert_eq!(r.method, SaveMethod::NewFile, "errno {errno}");
            assert_eq!(fs::read(&a).unwrap(), b"one\n");
            assert!(
                leftovers(&t).is_empty(),
                "errno {errno}: {:?}",
                leftovers(&t)
            );
        }
    }

    // ハードリンクの退路も上書きしない: その間に T ができていたら (link が EEXIST) Conflict で、T に触れない
    #[test]
    fn 退路の_link_が_eexist_なら_conflict_で_t_に触れない() {
        let t = Tmp::new("linkexist");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        let _g1 = hooks::inject_errno("rename_noreplace", libc::ENOSYS);
        let _g2 = hooks::inject_errno("link", libc::EEXIST);
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert!(
            matches!(e.kind, FsErrorKind::Conflict { .. }),
            "{:?}",
            e.kind
        );
        assert!(leftovers(&t).is_empty(), "{:?}", leftovers(&t));
    }

    /// 第 3 の退路 (空の T の上への置き換え) に入れる差し替え: 上書きしない移動も `link` も持たない FS の errno。
    fn no_move_no_link(noreplace: i32, link: i32) -> (hooks::Injected, hooks::Injected) {
        (
            hooks::inject_errno("rename_noreplace", noreplace),
            hooks::inject_errno("link", link),
        )
    }

    /// 状態ディレクトリに残る保存中フラグの数 (自分のプロセスの記録は `list_inflight` に出ないので数える)。
    fn flag_count(t: &Tmp) -> usize {
        let Ok(rd) = fs::read_dir(t.p("state").join("recovery").join("inflight")) else {
            return 0;
        };
        rd.flatten()
            .flat_map(|k| fs::read_dir(k.path()).into_iter().flatten().flatten())
            .count()
    }

    // 05 §4.1 の「空の T の上への置き換え」(Issue #635): 上書きしない移動もハードリンクも持たない FS でも新規ファイルを作る。
    // WSL の DrvFs (後ろが exFAT) は renameat2 が EINVAL・link が EPERM、macOS の exFAT は ENOSYS・ENOTSUP
    #[test]
    fn 上書きしない移動もハードリンクも無ければ空のファイルの上に置き換えて作る() {
        for (noreplace, link) in [
            (libc::ENOSYS, libc::EPERM),
            (libc::EINVAL, libc::EPERM),
            (libc::EINVAL, libc::EOPNOTSUPP),
            (libc::EOPNOTSUPP, libc::ENOSYS),
            (libc::ENOSYS, libc::ENOTSUP),
        ] {
            let what = format!("{noreplace}/{link}");
            let t = Tmp::new(&format!("excl{noreplace}-{link}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(noreplace, link);
            let r = save(&ufs, &a, b"one\n", Expect::Absent).expect(&what);
            assert_eq!(r.method, SaveMethod::NewFile, "{what}");
            assert_eq!(r.warnings, [], "{what}");
            assert_eq!(fs::read(&a).unwrap(), b"one\n", "{what}");
            assert_eq!(
                r.new_stamp,
                FileStamp::from_meta(&ufs.metadata(&FsPath::new(a.clone())).unwrap(), None)
            );
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new(), "{what}");
            assert_eq!(flag_count(&t), 0, "{what}: フラグを消す");
            // 続けて保存できる (new_stamp が照合に通る)
            save(&ufs, &a, b"two\n", Expect::Stamp(r.new_stamp)).expect(&what);
        }
    }

    // 空のファイル (O_EXCL) の作成で、既に T が在れば Conflict で、T に触れない (照合 (手順 4b) の後に作られた場合)
    #[test]
    fn 第_3_の退路で_t_が先に作られていれば_conflict_で触れない() {
        let t = Tmp::new("excl-exist");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"theirs").unwrap();
        fs::write(t.p("tmp"), b"mine").unwrap();
        let e = ufs
            .place_over_empty(&t.p("tmp"), &FsPath::new(a.clone()), 0o666)
            .unwrap_err();
        assert!(
            matches!(e.kind, FsErrorKind::Conflict { current: Some(_) }),
            "{e:?}"
        );
        assert_eq!(fs::read(&a).unwrap(), b"theirs");
    }

    // ダングリングのシンボリックリンクの先には作らない (O_EXCL は辿らない)
    #[test]
    fn 第_3_の退路はシンボリックリンクを辿って作らない() {
        let t = Tmp::new("excl-link");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        std::os::unix::fs::symlink(t.p("gone.txt"), &a).unwrap();
        fs::write(t.p("tmp"), b"mine").unwrap();
        let e = ufs
            .place_over_empty(&t.p("tmp"), &FsPath::new(a.clone()), 0o666)
            .unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { .. }), "{e:?}");
        assert!(!t.p("gone.txt").exists());
        assert!(fs::symlink_metadata(&a).unwrap().file_type().is_symlink());
    }

    // 空の T を作れない失敗は写して、何も残さない。同じフォルダに一時ファイルを作れた直後なので、EACCES・EPERM を
    // PermissionDenied (文書に書けない印が付く) にしない
    #[test]
    fn 第_3_の退路の空のファイルを作れなければ_失敗を写して何も残さない() {
        for (errno, kind) in [
            (libc::EACCES, FsErrorKind::Busy),
            // 削除待ちの T (削除の共有を許して開かれたまま消された。後ろが exFAT の DrvFs で実測)
            (libc::ENOENT, FsErrorKind::Busy),
            (libc::EPERM, FsErrorKind::Other),
            (libc::ENOSPC, FsErrorKind::DiskFull),
            (libc::EROFS, FsErrorKind::ReadOnlyFs),
        ] {
            let t = Tmp::new(&format!("excl-create{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
            let _c = hooks::inject_errno("excl_create", errno);
            let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
            assert_eq!(e.kind, kind);
            // 開いている・削除待ちの見込みなら、core は文書を変更ありにする (03 §9.7.1 の (a) の表)
            assert_eq!(e.target_suspect(), kind == FsErrorKind::Busy, "{errno}");
            assert!(!a.exists());
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
            assert_eq!(flag_count(&t), 0);
        }
    }

    // 空の T を作った後に他者が書いたら、置き換えずに Conflict (他者の内容を残す)
    #[test]
    fn 第_3_の退路で空のファイルに他者が書いたら置き換えない() {
        let t = Tmp::new("excl-written");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let b = a.clone();
        hooks::on_point("after_excl_create", move || {
            fs::write(&b, b"theirs").unwrap()
        });
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert!(
            matches!(e.kind, FsErrorKind::Conflict { current: Some(_) }),
            "{e:?}"
        );
        assert_eq!(fs::read(&a).unwrap(), b"theirs");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_count(&t), 0);
    }

    // 置き換えに失敗したら、自分の空の T を消して何も残さない (他者が開いている見込みの EACCES・EBUSY・ETXTBSY を除く)。FS が
    // 受け付けない値は NewFileUnsupported。PermissionDenied にしない (文書に書けない印が付く)
    #[test]
    fn 第_3_の退路の置き換えに失敗したら空のファイルを片付ける() {
        let unsupported = Some(FsErrorDetail::NewFileUnsupported);
        for (errno, kind, detail) in [
            (libc::EPERM, FsErrorKind::Other, unsupported.clone()),
            (libc::EINVAL, FsErrorKind::Other, unsupported.clone()),
            (libc::EOPNOTSUPP, FsErrorKind::Other, unsupported),
            (
                libc::ENOENT,
                FsErrorKind::Busy,
                Some(FsErrorDetail::TargetUncertain),
            ),
            (libc::ENOSPC, FsErrorKind::DiskFull, None),
            (libc::EIO, FsErrorKind::Other, None),
        ] {
            let t = Tmp::new(&format!("excl-fail{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
            let _r = hooks::inject_errno("replace_empty", errno);
            let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
            assert_eq!((e.kind, e.detail), (kind, detail), "errno {errno}");
            assert!(!a.exists(), "errno {errno}: 空の T を残さない");
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
            assert_eq!(flag_count(&t), 0);
        }
    }

    // 置き換えに失敗し、空の T を消せなければ、残ったことを返す (利用者に知らせる)
    #[test]
    fn 第_3_の退路の空のファイルを消せなければ_残ったことを返す() {
        let t = Tmp::new("excl-left");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let _r = hooks::inject_errno("replace_empty", libc::EIO);
        let _u = hooks::inject_errno("unlink_empty", libc::EACCES);
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert!(e.target_suspect(), "T は空: 文書を変更ありにする");
        assert_eq!((e.kind, e.detail), (FsErrorKind::Other, left(false)));
        assert_eq!(fs::read(&a).unwrap(), b"");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_count(&t), 0);
    }

    /// 置き換えに失敗した後・片付けの前に `f` を走らせ、失敗と、その後の T の内容を返す。
    fn fail_then(tag: &str, f: impl FnOnce(&Path) + 'static) -> (FsError, Option<Vec<u8>>) {
        let t = Tmp::new(tag);
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let _r = hooks::inject_errno("replace_empty", libc::EIO);
        let b = a.clone();
        hooks::on_point("replace_empty_failed", move || f(&b));
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        (e, fs::read(&a).ok())
    }

    // 片付けは、自分の作った空の T と確かめられるときだけ消す
    #[test]
    fn 第_3_の退路の片付けは自分の空のファイルだけを消す() {
        // 他者が書いた: 触れずに Conflict
        let (e, body) = fail_then("excl-c1", |a| fs::write(a, b"theirs").unwrap());
        assert!(matches!(e.kind, FsErrorKind::Conflict { .. }), "{e:?}");
        assert_eq!(body.as_deref(), Some(&b"theirs"[..]));
        // 他者の空のファイルに替わった (識別が違う): 残して知らせる
        let (e, body) = fail_then("excl-c2", |a| {
            let o = a.with_extension("other");
            fs::write(&o, b"").unwrap();
            fs::rename(&o, a).unwrap();
        });
        assert_eq!(e.detail, left(false));
        assert_eq!(body.as_deref(), Some(&b""[..]));
        // 消して作り直された (inode は使い回され得る): 更新時刻の違いで残す
        let (e, body) = fail_then("excl-c3", |a| {
            fs::remove_file(a).unwrap();
            fs::write(a, b"").unwrap();
            let past = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
            OpenOptions::new()
                .write(true)
                .open(a)
                .and_then(|f| f.set_modified(past))
                .unwrap();
        });
        assert_eq!(e.detail, left(false));
        assert_eq!(body.as_deref(), Some(&b""[..]));
        // 既に無い: 何も残っていないので元の失敗
        let (e, body) = fail_then("excl-c4", |a| fs::remove_file(a).unwrap());
        assert_eq!((e.kind, e.detail, body), (FsErrorKind::Other, None, None));
    }

    fn left(in_use: bool) -> Option<FsErrorDetail> {
        Some(FsErrorDetail::EmptyFileLeft { in_use })
    }

    /// 置き換えを `errno` で `n` 回失敗させる。
    fn fail_replace(n: usize, errno: i32) -> Vec<hooks::Injected> {
        (0..n)
            .map(|_| hooks::inject_errno("replace_empty", errno))
            .collect()
    }

    // 05 §4.1 の「空の T の上への置き換え」の 3: 他者が T を開いている見込みの失敗は再試行し、相手が閉じれば保存できる
    #[test]
    fn 第_3_の退路の置き換えは他者が開いている間だけ再試行する() {
        for errno in [libc::EACCES, libc::EBUSY, libc::ETXTBSY] {
            let t = Tmp::new(&format!("excl-retry{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
            let _r = fail_replace(SHARING_RETRY_MS.len(), errno);
            save(&ufs, &a, b"one\n", Expect::Absent).expect("再試行の最後の 1 回で成功する");
            assert_eq!(fs::read(&a).unwrap(), b"one\n");
            assert_eq!(flag_count(&t), 0);
        }
    }

    // 尽きたら空の T を消さない (削除の共有を許して開いている相手がこれから書く内容を失わせない)。使用中と知らせる
    #[test]
    fn 第_3_の退路の再試行が尽きたら空のファイルを消さずに知らせる() {
        for errno in [libc::EACCES, libc::EBUSY, libc::ETXTBSY] {
            let t = Tmp::new(&format!("excl-held{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
            let _r = fail_replace(SHARING_RETRY_MS.len() + 1, errno);
            // 相手が開いたまま、後で書く
            let holder = std::rc::Rc::new(std::cell::RefCell::new(None));
            let (h, b) = (holder.clone(), a.clone());
            hooks::on_point("after_excl_create", move || {
                *h.borrow_mut() = OpenOptions::new().write(true).open(&b).ok();
            });
            let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
            assert!(e.target_suspect(), "T は空: 文書を変更ありにする");
            assert_eq!((e.kind, e.detail), (FsErrorKind::Other, left(true)));
            let mut f = holder.borrow_mut().take().expect("相手が開いた");
            f.write_all(b"later").unwrap();
            assert_eq!(fs::read(&a).unwrap(), b"later", "相手の内容が残る");
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
            assert_eq!(flag_count(&t), 0);
        }
    }

    // 再試行の間に他者が書いた・作り直した・消したら、置き換えずに Conflict
    #[test]
    fn 第_3_の退路の再試行の間に他者が変えたら置き換えない() {
        type Change = fn(&Path);
        let cases: [(&str, Change, Option<&[u8]>); 3] = [
            ("w", |a| fs::write(a, b"theirs").unwrap(), Some(b"theirs")),
            ("g", |a| fs::remove_file(a).unwrap(), None),
            (
                "n",
                |a| {
                    let o = a.with_extension("other");
                    fs::write(&o, b"").unwrap();
                    fs::rename(&o, a).unwrap();
                },
                Some(b""),
            ),
        ];
        for (tag, change, body) in cases {
            let t = Tmp::new(&format!("excl-retry-{tag}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
            let _r = fail_replace(1, libc::EACCES);
            let b = a.clone();
            hooks::on_point("replace_empty_failed", move || change(&b));
            let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
            assert!(
                matches!(e.kind, FsErrorKind::Conflict { .. }),
                "{tag}: {e:?}"
            );
            assert_eq!(fs::read(&a).ok().as_deref(), body, "{tag}");
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        }
    }

    // 再試行の途中でほかの失敗に変わっても、一度でも他者が開いている見込みなら消さない
    #[test]
    fn 第_3_の退路で他者が開いている見込みの後のほかの失敗でも消さない() {
        let t = Tmp::new("excl-held-eio");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let _r1 = fail_replace(1, libc::EACCES);
        let _r2 = fail_replace(1, libc::EIO);
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert_eq!(e.detail, left(true));
        assert!(a.exists());
    }

    // 段 2 で T を調べられなければ、空かどうかが分からないので置き換えない。消されていたら Conflict
    #[test]
    fn 第_3_の退路で空のファイルを調べられなければ置き換えない() {
        let t = Tmp::new("excl-stat");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let _s = hooks::inject_errno("stat_empty", libc::EIO);
        let b = a.clone();
        hooks::on_point("after_excl_create", move || {
            fs::write(&b, b"theirs").unwrap()
        });
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert_eq!((e.kind, e.detail), (FsErrorKind::Other, left(false)));
        assert_eq!(fs::read(&a).unwrap(), b"theirs", "他者の内容を残す");

        let t = Tmp::new("excl-stat-gone");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let b = a.clone();
        hooks::on_point("after_excl_create", move || fs::remove_file(&b).unwrap());
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert!(
            matches!(e.kind, FsErrorKind::Conflict { current: None }),
            "{e:?}"
        );
        assert!(!a.exists(), "他者が消した名前に作り直さない");
    }

    // 第 3 の退路の前に、一時ファイルのフォルダを fsync する。失敗は警告 (1 件にまとめる)
    #[test]
    fn 第_3_の退路の前のフォルダの_fsync_の失敗は警告にする() {
        let t = Tmp::new("excl-fsync");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        let _f = hooks::inject_errno("fsync_dir_tmp", libc::EIO);
        let _d = hooks::inject_errno("fsync_dir", libc::EIO);
        let r = save(&ufs, &a, b"one\n", Expect::Absent).unwrap();
        assert_eq!(r.warnings, [SaveWarning::FsyncFailed]);
        assert_eq!(fs::read(&a).unwrap(), b"one\n");
    }

    // 05 §4.1 手順 0d: フラグの置き場所の fsync の失敗は警告 (保存は続ける)。FS が受け付けないだけなら知らせない
    #[test]
    fn フラグの置き場所の_fsync_の失敗は警告にして保存を続ける() {
        for (errno, want) in [
            (libc::EIO, vec![SaveWarning::InflightFlagNotWritten]),
            (libc::EINVAL, vec![]),
        ] {
            let t = Tmp::new(&format!("flag-fsync{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            let _f = hooks::inject_errno("fsync_flag_dir", errno);
            let r = save(&ufs, &a, b"one\n", Expect::Absent).unwrap();
            assert_eq!(r.warnings, want, "errno {errno}");
            assert_eq!(flag_count(&t), 0, "フラグは片付ける");
        }
    }

    // 識別を控えられなかった (inode が安定しない FS) 空の T は、長さ 0 でも消さない
    #[test]
    fn 識別を確かめられない空のファイルは消さない() {
        let t = Tmp::new("excl-noid");
        let a = t.p("a.txt");
        fs::write(&a, b"").unwrap();
        assert_eq!(discard_empty(&a, None), EmptyCleanup::Left);
        assert!(a.exists());
        let mine = EmptyId::of(&fs::symlink_metadata(&a).unwrap());
        assert_eq!(discard_empty(&a, Some(mine)), EmptyCleanup::Gone);
        assert!(!a.exists());
        assert_eq!(
            discard_empty(&a, Some(mine)),
            EmptyCleanup::Gone,
            "既に無い"
        );
    }

    // Port の `rename_no_replace` (起動時の復旧の bak → T) は第 3 の退路を使わない
    #[test]
    fn 復旧の改名は空のファイルの退路を使わない() {
        let t = Tmp::new("excl-port");
        let ufs = UnixFs::default();
        fs::write(t.p("bak"), b"orig").unwrap();
        let _g = no_move_no_link(libc::EINVAL, libc::EPERM);
        ufs.rename_no_replace(&FsPath::new(t.p("bak")), &FsPath::new(t.p("a.txt")))
            .unwrap_err();
        assert!(!t.p("a.txt").exists());
        assert_eq!(fs::read(t.p("bak")).unwrap(), b"orig");
    }

    // 05 §4.1 の「新規ファイル」: 退路の link の本当の権限の不足 (EACCES) は、これまでどおり `PermissionDenied` (Issue #635)
    #[test]
    fn 退路の_link_の権限の不足は_permission_denied_のまま() {
        let t = Tmp::new("nolink-eacces");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g1 = hooks::inject_errno("rename_noreplace", libc::EINVAL);
        let _g2 = hooks::inject_errno("link", libc::EACCES);
        let e = save(&ufs, &a, b"one\n", Expect::Absent).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::PermissionDenied);
        assert_eq!(e.detail, None);
        assert!(!a.exists(), "T を作らない");
    }

    // 05 §4.1 手順 3: 一時ファイルの fsync を FS が受け付けない (EINVAL / ENOTSUP / EOPNOTSUPP / ENOSYS。ネットワーク FS など) ときは警告にして保存を続ける
    #[test]
    fn 一時ファイルの_fsync_を受け付けない_fs_では警告にして保存する() {
        for errno in [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS] {
            let t = Tmp::new(&format!("fsync{errno}"));
            let ufs = UnixFs::default();
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _g = hooks::inject_errno("fsync", errno);
            let r = save(&ufs, &a, b"new\n", expect).unwrap();
            assert_eq!(fs::read(&a).unwrap(), b"new\n");
            assert!(
                r.warnings.contains(&SaveWarning::FsyncFailed),
                "errno {errno}: {:?}",
                r.warnings
            );
        }
    }

    // SAF-46: 一時ファイルの fsync が EIO・ENOSPC (データが届いていない恐れ) なら置換に進まず、一時ファイルを消して T を残す
    // (05 §4.1 手順 3)
    #[test]
    fn 一時ファイルの_fsync_が_eio_や_enospc_なら置換せずに_t_を残す() {
        for (errno, kind) in [
            (libc::EIO, FsErrorKind::Other),
            (libc::ENOSPC, FsErrorKind::DiskFull),
        ] {
            let t = Tmp::new(&format!("fsyncfail{errno}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _g = hooks::inject_errno("fsync", errno);
            let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
            assert_eq!(e.kind, kind, "errno {errno}");
            assert_eq!(fs::read(&a).unwrap(), b"old\n", "T は無傷");
            assert!(
                leftovers_outside_state(&t).is_empty(),
                "errno {errno}: {:?}",
                leftovers(&t)
            );
            assert_eq!(flag_files(&t), 0, "保存中フラグを消す");
        }
    }

    /// 状態ディレクトリに残る保存中フラグのファイルの数 (自分のプロセスの記録は `list_inflight` に出ないので、ファイルを数える)。
    fn flag_files(t: &Tmp) -> usize {
        let Ok(rd) = fs::read_dir(t.p("state").join("recovery").join("inflight")) else {
            return 0;
        };
        rd.flatten()
            .flat_map(|k| fs::read_dir(k.path()).into_iter().flatten().flatten())
            .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
            .count()
    }

    // SAF-36: 一時ファイルの所有者が T と違う (他ユーザー所有で root でない) なら、本文を書く前に空の一時ファイルとフラグを消して
    // AtomicUnsupported (core が確認の後に直接上書きし、所有者を保つ。05 §4.1 手順 1b・§4.4 の表)。uid は変えられないので、
    // 実効 uid と一時ファイルの st_uid を「T の所有者でも root でもない」に差し替える
    #[test]
    fn 一時ファイルの所有者が_t_と違えば本文を書く前に_atomic_unsupported() {
        let t = Tmp::new("other-owner");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let other = fs::metadata(&a).unwrap().uid().wrapping_add(1).max(1);
        let _e = hooks::pretend_uid("euid", other);
        let _u = hooks::pretend_uid("tmp_uid", other);
        let expect = stamp_of(&ufs, &a);
        let e = save(&ufs, &a, b"secret\n", expect).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::AtomicUnsupported);
        assert!(
            e.detail.is_none(),
            "確認付きの直接上書き (ハードリンク・一時ファイル規則ではない): {:?}",
            e.detail
        );
        assert_eq!(fs::read(&a).unwrap(), b"old\n");
        assert!(
            leftovers_outside_state(&t).is_empty(),
            "一時ファイルを消す: {:?}",
            leftovers(&t)
        );
        assert_eq!(flag_files(&t), 0, "保存中フラグを消す");
    }

    // SAF-36 の守り: uid を固定・写像して見せる FS (sshfs の idmap=none・CIFS・all_squash 等) では、他ユーザー所有に見えても
    // 一時ファイルが T と同じ uid になるので、置換を続ける (毎回直接上書きに落とさない)
    #[test]
    fn 一時ファイルの所有者が_t_と同じなら他ユーザー所有に見えても置換する() {
        let t = Tmp::new("idmap");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let owner = fs::metadata(&a).unwrap().uid();
        let _e = hooks::pretend_uid("euid", owner.wrapping_add(1).max(1));
        assert_eq!(
            ufs.metadata(&FsPath::new(a.clone())).unwrap().owner_is_me,
            Some(false)
        );
        let expect = stamp_of(&ufs, &a);
        let r = save(&ufs, &a, b"new\n", expect).unwrap();
        assert_eq!(r.method, SaveMethod::Atomic);
        assert_eq!(fs::read(&a).unwrap(), b"new\n");
        assert_eq!(fs::metadata(&a).unwrap().uid(), owner);
        assert!(leftovers(&t).is_empty(), "{:?}", leftovers(&t));
    }

    // SAF-37 の残り: root で fchown が黙って何もしない FS (一時ファイルの st_uid が変わらない) と、所有者を写さない
    // (preserve.security = false) 保存でも、所有者の違う一時ファイルで置換しない (05 §4.1 手順 1b・4)
    #[test]
    fn root_でも一時ファイルの所有者を_t_に合わせられなければ置換しない() {
        for security in [true, false] {
            let t = Tmp::new(&format!("root-noop{security}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let other = fs::metadata(&a).unwrap().uid().wrapping_add(1).max(1);
            let _e = hooks::pretend_uid("euid", 0);
            let _u = hooks::pretend_uid("tmp_uid", other);
            let mut opts = SaveOptions::user_file(stamp_of(&ufs, &a));
            opts.preserve.security = security;
            let mut body = Bytes(Some(b"new\n"));
            let e = ufs
                .write_atomic(&FsPath::new(a.clone()), &mut body, &opts)
                .unwrap_err();
            assert_eq!(
                e.kind,
                FsErrorKind::AtomicUnsupported,
                "security {security}"
            );
            assert!(body.0.is_some(), "本文を書く前に中止する");
            assert_eq!(fs::read(&a).unwrap(), b"old\n");
            assert!(
                leftovers_outside_state(&t).is_empty(),
                "{:?}",
                leftovers(&t)
            );
            assert_eq!(flag_files(&t), 0);
        }
    }

    // SAF-37: root で fchown(uid) が失敗したら (root_squash 等)、置換の前に一時ファイルを消して AtomicUnsupported
    // (05 §4.1 手順 4・§4.4 の表)。root でなければ実効 uid を 0 に差し替え、root なら T を別の uid に渡してから試す
    #[test]
    fn root_で所有者を合わせられなければ一時ファイルを消して_atomic_unsupported() {
        let t = Tmp::new("root-chown");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        // root でなければ実効 uid を 0 に、一時ファイルの所有者を T と別の uid に差し替える (root が作った一時ファイルを再現する)
        let other = fs::metadata(&a).unwrap().uid().wrapping_add(1).max(1);
        let _p = if euid() == 0 {
            std::os::unix::fs::chown(&a, Some(12345), None).unwrap();
            None
        } else {
            Some((
                hooks::pretend_uid("euid", 0),
                hooks::pretend_uid("tmp_uid", other),
            ))
        };
        let owner = fs::metadata(&a).unwrap().uid();
        let expect = stamp_of(&ufs, &a);
        let _g = hooks::inject_errno("fchown", libc::EPERM);
        let mut body = Bytes(Some(b"new\n"));
        let e = ufs
            .write_atomic(
                &FsPath::new(a.clone()),
                &mut body,
                &SaveOptions::user_file(expect),
            )
            .unwrap_err();
        assert_eq!(e.kind, FsErrorKind::AtomicUnsupported);
        assert!(
            body.0.is_some(),
            "本文を書く前に中止する (他人の所有の一時ファイルに書かない)"
        );
        assert_eq!(fs::read(&a).unwrap(), b"old\n", "T は無傷");
        assert_eq!(fs::metadata(&a).unwrap().uid(), owner, "所有者を変えない");
        assert!(
            leftovers_outside_state(&t).is_empty(),
            "一時ファイルを消す: {:?}",
            leftovers(&t)
        );
        assert_eq!(flag_files(&t), 0, "保存中フラグを消す");
    }

    // SAF-38: 1 ファイルだけの bind mount では置換の rename が EBUSY になる。T が無傷なら AtomicUnsupported (05 §4.4 の表)
    #[test]
    fn 置換の_rename_が_ebusy_で_t_が無傷なら_atomic_unsupported() {
        let t = Tmp::new("ebusy");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let _g = hooks::inject_errno("replace", libc::EBUSY);
        let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::AtomicUnsupported);
        assert_eq!(fs::read(&a).unwrap(), b"old\n");
        assert!(
            leftovers_outside_state(&t).is_empty(),
            "{:?}",
            leftovers(&t)
        );
        assert_eq!(flag_files(&t), 0);
        // T が無傷でなければ EBUSY でも直接上書きへ進めない
        let p = FsPath::new(PathBuf::from("/x/a.txt"));
        let e = rename_error(io::Error::from_raw_os_error(libc::EBUSY), &p, false);
        assert_eq!(e.kind, FsErrorKind::Busy);
    }

    /// 点 `point` を `errno` で `n` 回失敗させる。
    fn fail_times(point: &str, n: usize, errno: i32) -> Vec<hooks::Injected> {
        (0..n).map(|_| hooks::inject_errno(point, errno)).collect()
    }

    // Issue #705: DrvFs で Windows 側の他のプログラムが T を開いている間の EACCES は再試行し、相手が閉じれば保存できる。
    // 待つ間も「置換中」で、終了は門を閉じられない
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」、05 §4.1 の「置換中の計数」
    // verifies: FR-105
    #[test]
    fn drvfs_の使用中の置換は再試行して保存できる() {
        let t = Tmp::new("drvfs-retry");
        let count = eve_core::ReplacingCount::default();
        let ufs = with_state(&t).with_replacing(count.clone());
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let _p = hooks::pretend_9p();
        let _g = fail_times("replace", SHARING_RETRY_MS.len(), libc::EACCES);
        let gate = std::rc::Rc::new(std::cell::Cell::new(true));
        let seen = gate.clone();
        hooks::on_point("replace_waited", move || seen.set(count.close_if_idle()));
        let r = save(&ufs, &a, b"new\n", expect).expect("再試行の最後の 1 回で成功する");
        assert_eq!(r.method, SaveMethod::Atomic);
        assert!(!gate.get(), "待つ間は置換中");
        assert_eq!(fs::read(&a).unwrap(), b"new\n");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_files(&t), 0);
    }

    // 尽きたら、T は元の内容のまま、一時ファイルとフラグを片付けて Busy (`PermissionDenied` にすると文書に書けない印が付く)。
    // T は無傷と確かめてあるので detail は無い (文書を変更ありにしない)
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」、03 §9.7.1 の (a)
    #[test]
    fn drvfs_の使用中の置換の再試行が尽きたら_busy_で何も残さない() {
        let t = Tmp::new("drvfs-held");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let _p = hooks::pretend_9p();
        let _g = fail_times("replace", SHARING_RETRY_MS.len() + 1, libc::EACCES);
        let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
        assert_eq!(e.source.and_then(|e| e.raw_os_error()), Some(libc::EACCES));
        assert_eq!((e.kind, e.detail), (FsErrorKind::Busy, None));
        assert_eq!(fs::read(&a).unwrap(), b"old\n");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_files(&t), 0);
    }

    // 権限の不足は、どの場合もこれまでどおり PermissionDenied で、再試行しない: 9p でない FS の EACCES (LSM など)、9p の
    // 書けない・読めない T (DrvFs の mode は Windows の ACL と読み取り専用の属性を映す)、EPERM (sticky・不変フラグ)
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」
    // verifies: FR-116
    #[test]
    fn 権限の不足は使用中とみなさない() {
        for (tag, on_9p, mode, errno) in [
            ("local", false, 0o644, libc::EACCES),
            ("no-write", true, 0o444, libc::EACCES),
            ("no-read", true, 0o222, libc::EACCES),
            ("eperm", true, 0o644, libc::EPERM),
        ] {
            let t = Tmp::new(&format!("drvfs-denied-{tag}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            fs::set_permissions(&a, fs::Permissions::from_mode(mode)).unwrap();
            let opts = SaveOptions {
                clear_readonly: true,
                ..SaveOptions::user_file(stamp_of(&ufs, &a))
            };
            let _p = on_9p.then(hooks::pretend_9p);
            // 1 回だけ: 再試行すると保存が成功して、下の unwrap_err が落ちる
            let _g = hooks::inject_errno("replace", errno);
            let e = ufs
                .write_atomic(&FsPath::new(a.clone()), &mut Bytes(Some(b"new\n")), &opts)
                .unwrap_err();
            assert_eq!((e.kind, e.detail), (FsErrorKind::PermissionDenied, None));
            assert_eq!(leftovers_outside_state(&t), Vec::<String>::new(), "{tag}");
            assert_eq!(flag_files(&t), 0, "{tag}");
        }
    }

    // 見分けの条件 (3) の表: mode の読み・書きと `access` のどれか 1 つでも欠ければ使用中とみなさない。root の `access` は mode に
    // 依らず通るので、mode も要る
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」
    #[test]
    fn 使用中の見込みには_mode_と_access_の両方が要る() {
        let at = |mode, rw_granted| TargetAccess::Present { mode, rw_granted };
        for (t, want) in [
            (at(0o100_777, true), true),
            (at(0o100_644, true), true),
            (at(0o100_555, true), false), // root で、書くビットが無い
            (at(0o100_333, true), false), // root で、読むビットが無い
            (at(0o100_000, true), false),
            (at(0o100_777, false), false), // mode は許すが、access が通らない
            (at(0o100_555, false), false),
            (TargetAccess::Missing, true),
            (TargetAccess::Unknown, false),
        ] {
            assert_eq!(looks_held(t), want, "{t:?}");
        }
    }

    // 再試行の待ちの間に他者が T を書いたら、置き換えずに Conflict (手順 4b と同じ)
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」
    // verifies: FR-117
    #[test]
    fn drvfs_の再試行の間に他者が変えたら置き換えない() {
        let t = Tmp::new("drvfs-changed");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let _p = hooks::pretend_9p();
        let _g = hooks::inject_errno("replace", libc::EACCES);
        let b = a.clone();
        hooks::on_point("replace_waited", move || {
            fs::write(&b, b"theirs, longer\n").unwrap();
        });
        let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
        assert!(
            matches!(&e.kind, FsErrorKind::Conflict { current: Some(_) }),
            "{e:?}"
        );
        assert_eq!(fs::read(&a).unwrap(), b"theirs, longer\n");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_files(&t), 0);
    }

    // 待った後に T が無い・調べられないときは、rename を試した後なので原因が分からない: Busy + TargetUncertain で、一時ファイルと
    // フラグを残す
    // spec: 05 §4.1 手順 8、05 §4.3 の「使用中と権限の不足の見分け」
    // verifies: FR-107
    #[test]
    fn drvfs_の再試行の待ちの後に_t_を確かめられなければ一時ファイルを残す() {
        for gone in [true, false] {
            if !gone && euid() == 0 {
                continue; // root は検索の権限に縛られない
            }
            let t = Tmp::new(&format!("drvfs-lost-{gone}"));
            let ufs = with_state(&t);
            let sub = t.p("sub");
            fs::create_dir(&sub).unwrap();
            let restore = RestoreMode(sub.clone());
            let a = sub.join("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _p = hooks::pretend_9p();
            let _g = hooks::inject_errno("replace", libc::EACCES);
            let (b, dir) = (a.clone(), sub.clone());
            hooks::on_point("replace_waited", move || {
                if gone {
                    fs::remove_file(&b).unwrap();
                } else {
                    fs::set_permissions(&dir, fs::Permissions::from_mode(0o600)).unwrap();
                }
            });
            let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
            drop(restore);
            assert_eq!(
                (e.kind, e.detail),
                (FsErrorKind::Busy, Some(FsErrorDetail::TargetUncertain)),
                "gone={gone}"
            );
            let left: Vec<PathBuf> = fs::read_dir(&sub)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| *p != a)
                .collect();
            assert_eq!(left.len(), 1, "gone={gone} {left:?}");
            assert_eq!(fs::read(&left[0]).unwrap(), b"new\n");
            assert_eq!(flag_files(&t), 1, "gone={gone}");
        }
    }

    // 照合しない保存 (`Expect::Any`) は待った後も見直さず、再試行した rename で置き換える (手順 4b を省くのと同じ)
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」
    #[test]
    fn drvfs_の照合しない保存は待った後に見直さない() {
        let t = Tmp::new("drvfs-any");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let _p = hooks::pretend_9p();
        let _g = hooks::inject_errno("replace", libc::EACCES);
        let b = a.clone();
        hooks::on_point("replace_waited", move || {
            fs::write(&b, b"theirs, longer\n").unwrap();
        });
        save(&ufs, &a, b"new\n", Expect::Any).expect("置き換える");
        assert_eq!(fs::read(&a).unwrap(), b"new\n");
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_files(&t), 0);
    }

    // 照合しない直接上書きは、開く再試行の間に T が伸びても、古い末尾を残さない (長さは開いたハンドルで見る)
    // spec: 05 §4.4 手順 7
    #[test]
    fn 直接上書きの再試行の間に伸びた末尾を残さない() {
        let t = Tmp::new("drvfs-inplace-grown");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        fs::write(&a, b"o\n").unwrap();
        let _p = hooks::pretend_9p();
        let _g = hooks::inject_errno("in_place_open", libc::EACCES);
        let b = a.clone();
        hooks::on_point("in_place_open_failed", move || {
            fs::write(&b, b"theirs, much longer\n").unwrap();
        });
        ufs.write_in_place(
            &FsPath::new(a.clone()),
            &mut Bytes(Some(b"new\n")),
            4,
            &SaveOptions::user_file(Expect::Any),
            &eve_core::CancelToken::new(),
        )
        .expect("書ける");
        assert_eq!(fs::read(&a).unwrap(), b"new\n");
    }

    // 置換の失敗の後に T が無傷と確かめられなければ、使用中の見込みでも再試行せず、一時ファイルとフラグを残す。種類は Busy
    // (`PermissionDenied` にすると書けない印が付く)
    // spec: 05 §4.1 手順 8、05 §4.3 の「使用中と権限の不足の見分け」
    // verifies: FR-107
    #[test]
    fn drvfs_の使用中でも_t_が無傷と確かめられなければ一時ファイルを残す() {
        for replaced in [false, true] {
            // 2 回目の失敗の後でも同じ (再試行の間も一時ファイルを失わない)
            for before in [0, 1] {
                let t = Tmp::new(&format!("drvfs-uncertain-{replaced}-{before}"));
                let ufs = with_state(&t);
                let a = t.p("a.txt");
                fs::write(&a, b"old\n").unwrap();
                let expect = stamp_of(&ufs, &a);
                let _p = hooks::pretend_9p();
                let _g = fail_times("replace", before + 1, libc::EACCES);
                for _ in 0..before {
                    hooks::on_point("replace_failed", || {});
                }
                let b = a.clone();
                hooks::on_point("replace_failed", move || {
                    fs::remove_file(&b).unwrap();
                    if replaced {
                        fs::write(&b, b"other writer\n").unwrap();
                    }
                });
                let e = save(&ufs, &a, b"new\n", expect).unwrap_err();
                assert_eq!(e.kind, FsErrorKind::Busy);
                assert_eq!(e.detail, Some(FsErrorDetail::TargetUncertain));
                let left = leftovers_outside_state(&t);
                assert_eq!(left.len(), 1, "{left:?}");
                assert_eq!(fs::read(t.p(&left[0])).unwrap(), b"new\n");
                assert_eq!(flag_files(&t), 1);
            }
        }
    }

    // 直接上書きで T を開くときも同じ: 使用中なら再試行し、尽きたら Busy。取消しが届いたら待たずにやめる。どの場合も T は無傷で、
    // フラグと事前バックアップを残さない。9p でなければ、これまでどおり 1 回で PermissionDenied
    // spec: 05 §4.4 手順 3、05 §4.3 の「使用中と権限の不足の見分け」
    // verifies: FR-105
    #[test]
    fn drvfs_の使用中の直接上書きは開く前に再試行する() {
        let n = SHARING_RETRY_MS.len();
        for (on_9p, fails, cancelled, want) in [
            (true, n, false, None),
            (true, n + 1, false, Some(FsErrorKind::Busy)),
            (true, 2, true, Some(FsErrorKind::Busy)),
            (false, 1, false, Some(FsErrorKind::PermissionDenied)),
        ] {
            let t = Tmp::new(&format!("drvfs-inplace-{on_9p}-{fails}-{cancelled}"));
            let ufs = with_state(&t);
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _p = on_9p.then(hooks::pretend_9p);
            let _g = fail_times("in_place_open", fails, libc::EACCES);
            let cancel = eve_core::CancelToken::new();
            if cancelled {
                let c = cancel.clone();
                hooks::on_point("in_place_open_failed", || {});
                hooks::on_point("in_place_open_failed", move || c.cancel());
            }
            let r = ufs.write_in_place(
                &FsPath::new(a.clone()),
                &mut Bytes(Some(b"new\n")),
                4,
                &SaveOptions::user_file(expect),
                &cancel,
            );
            assert_eq!(r.err().map(|e| e.kind), want);
            let body: &[u8] = if want.is_none() { b"new\n" } else { b"old\n" };
            assert_eq!(fs::read(&a).unwrap(), body);
            assert_eq!(flag_files(&t), 0);
            let backups = fs::read_dir(t.p("state").join("backup")).map_or(0, Iterator::count);
            assert_eq!(backups, 0);
        }
    }

    // 読むために開くとき (開く・再読込・保存の前の照合) も同じ。読めない mode なら、これまでどおり PermissionDenied
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」
    #[test]
    fn drvfs_の使用中で読めなければ_busy() {
        let t = Tmp::new("drvfs-read");
        let ufs = UnixFs::default();
        let a = t.p("a.txt");
        fs::write(&a, b"x").unwrap();
        for (on_9p, mode, want) in [
            (true, 0o644, FsErrorKind::Busy),
            (true, 0o200, FsErrorKind::PermissionDenied),
            (false, 0o644, FsErrorKind::PermissionDenied),
        ] {
            fs::set_permissions(&a, fs::Permissions::from_mode(mode)).unwrap();
            let _p = on_9p.then(hooks::pretend_9p);
            let _g = hooks::inject_errno("open_read", libc::EACCES);
            let e = ufs.open_read(&FsPath::new(a.clone())).err().expect("失敗");
            assert_eq!(e.kind, want, "on_9p={on_9p} mode={mode:o}");
        }
    }

    // SAF-40: 退路の link が成功した後に一時ファイルを消せなくても、T は完成しているので成功を返す。一時ファイル (T のハードリンク)
    // は残し、名前をログに残して保存中フラグも残す (05 §4.1「新規ファイル」)。次の保存は nlink = 2 のハードリンクの確認になる
    #[test]
    fn 退路の_link_の後に一時ファイルを消せなくても保存は成功しフラグを残す() {
        let t = Tmp::new("unlink-after-link");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g1 = hooks::inject_errno("rename_noreplace", libc::ENOSYS);
        let _g2 = hooks::inject_errno("unlink_after_link", libc::EIO);
        let r = save(&ufs, &a, b"one\n", Expect::Absent).unwrap();
        assert_eq!(r.method, SaveMethod::NewFile);
        assert_eq!(fs::read(&a).unwrap(), b"one\n");
        let tmp = leftovers_outside_state(&t)
            .into_iter()
            .find(|n| n.contains(".eve-tmp-"))
            .expect("一時ファイルが残る");
        assert_eq!(
            r.warnings,
            vec![SaveWarning::TempNotRemoved {
                path: FsPath::new(t.p(&tmp))
            }],
            "利用者に知らせる"
        );
        assert_eq!(
            fs::metadata(t.p(&tmp)).unwrap().ino(),
            fs::metadata(&a).unwrap().ino()
        );
        let log = fs::read_to_string(t.p("state").join("log").join("evoeditor.log")).unwrap();
        assert!(log.contains(&tmp), "{log}");
        assert_eq!(flag_files(&t), 1, "フラグは残る");
        // 次の保存: 照合は合い (Conflict にならない)、ハードリンクの確認になる
        let e = save(&ufs, &a, b"two\n", stamp_of(&ufs, &a)).unwrap_err();
        assert!(matches!(
            e.detail,
            Some(FsErrorDetail::Hardlink { nlink: 2 })
        ));
    }

    // ---- 置換の後に事後の metadata(T) を取れないとき (05 §4.1 手順 7、Issue #637) ----
    // 呼び出し点 `after_replace` (hooks::on_point) で T を消すか、親のディレクトリの検索の権限を外して metadata を失敗させる。
    // 既存の T の rename と新規ファイルの renameat2 は save_check の on_disk の試験 (Windows と Linux) が確かめる

    /// `after_replace` で T を消す (事後の metadata(T) は `NotFound`)。
    fn remove_after_replace(a: &Path) {
        let a = a.to_path_buf();
        hooks::on_point("after_replace", move || {
            fs::remove_file(&a).expect("T を消す");
        });
    }

    #[test]
    fn 退路の_link_で作った後に事後の_metadata_を取れなくても成功のまま警告しフラグを消す() {
        let t = Tmp::new("postmeta-link");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g = hooks::inject_errno("rename_noreplace", libc::ENOSYS);
        remove_after_replace(&a);
        let r = save(&ufs, &a, b"one\n", Expect::Absent).expect("失敗にしない");
        assert_eq!(r.method, SaveMethod::NewFile);
        assert_eq!(r.warnings, vec![SaveWarning::ChangedAfterSave]);
        assert_eq!(r.new_stamp.len, 4, "自分の書いた長さ");
        assert!(r.new_stamp.file_id.is_some(), "控えた識別");
        assert!(!a.exists());
        assert_eq!(leftovers_outside_state(&t), Vec::<String>::new());
        assert_eq!(flag_files(&t), 0, "保存中フラグを消す");
    }

    // 退路の link の後に一時ファイルを消せなかったときは、事後の metadata を取れなくても、フラグを残す規則 (SAF-40) のまま
    #[test]
    fn 退路で一時ファイルも事後の_metadata_も失敗すれば両方を警告しフラグを残す() {
        let t = Tmp::new("postmeta-link-unlink");
        let ufs = with_state(&t);
        let a = t.p("a.txt");
        let _g1 = hooks::inject_errno("rename_noreplace", libc::ENOSYS);
        let _g2 = hooks::inject_errno("unlink_after_link", libc::EIO);
        remove_after_replace(&a);
        let r = save(&ufs, &a, b"one\n", Expect::Absent).expect("失敗にしない");
        let tmp = leftovers_outside_state(&t)
            .into_iter()
            .find(|n| n.contains(".eve-tmp-"))
            .expect("一時ファイルが残る");
        assert_eq!(
            r.warnings,
            vec![
                SaveWarning::TempNotRemoved {
                    path: FsPath::new(t.p(&tmp))
                },
                SaveWarning::ChangedAfterSave
            ]
        );
        assert_eq!(flag_files(&t), 1, "フラグは残る");
    }

    /// 落とすと (パニックでも) ディレクトリの権限を `0o755` に戻す (作業ディレクトリを消せるように)。
    struct RestoreMode(PathBuf);

    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    // 権限で取れない (EACCES): 置換の後に親のディレクトリの検索の権限を外す。root は外しても取れるので確かめない
    #[test]
    fn 置換の後に事後の_metadata_が_eacces_でも成功のまま警告しフラグを消す() {
        if euid() == 0 {
            return; // root は検索の権限に縛られない
        }
        let t = Tmp::new("postmeta-eacces");
        let ufs = with_state(&t);
        let sub = t.p("sub");
        fs::create_dir(&sub).unwrap();
        let _restore = RestoreMode(sub.clone());
        let a = sub.join("a.txt");
        fs::write(&a, b"old\n").unwrap();
        let expect = stamp_of(&ufs, &a);
        let blocked = std::rc::Rc::new(std::cell::Cell::new(false));
        {
            let (a, sub, blocked) = (a.clone(), sub.clone(), std::rc::Rc::clone(&blocked));
            hooks::on_point("after_replace", move || {
                fs::set_permissions(&sub, fs::Permissions::from_mode(0o600)).unwrap();
                blocked
                    .set(fs::metadata(&a).is_err_and(|e| e.raw_os_error() == Some(libc::EACCES)));
            });
        }
        let r = save(&ufs, &a, b"new\n", expect);
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            blocked.get(),
            "割り込みで事後の metadata が EACCES になっていない"
        );
        let r = r.expect("失敗にしない");
        assert_eq!(r.method, SaveMethod::Atomic);
        assert_eq!(r.warnings, vec![SaveWarning::ChangedAfterSave]);
        assert_eq!(r.new_stamp.len, 4, "自分の書いた長さ");
        // 識別も更新時刻も控えられたので、控えた値はディスクの値と同じ (Port の照合 (mtime, len, FileId) が合い、
        // 被せられていなければ次の保存は通る)。控えられなかった更新時刻の最小値 (照合で必ず止まる) は save_check の単体試験
        let disk = FileStamp::from_meta(&ufs.metadata(&FsPath::new(a.clone())).unwrap(), None);
        assert_eq!(r.new_stamp, disk, "控えた値はディスクの値と同じ");
        assert_eq!(fs::read(&a).unwrap(), b"new\n");
        assert_eq!(flag_files(&t), 0, "保存中フラグを消す");
        assert!(
            fs::read_dir(&sub)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().contains(".eve-")),
            "一時ファイルを残さない"
        );
        // (i) 同じ長さの別の内容をパスで被せる (rename で置き換える): 識別が変わるので、次の保存は照合で Conflict
        let other = sub.join("other");
        fs::write(&other, b"them").unwrap();
        fs::rename(&other, &a).unwrap();
        let e = save(&ufs, &a, b"next", Expect::Stamp(r.new_stamp)).unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { .. }), "{e:?}");
        assert_eq!(fs::read(&a).unwrap(), b"them", "他者の内容が残る");
    }

    // 05 §4.1 手順 6・§4.3: ディレクトリの fsync の失敗は (置換の後なので) 警告にする
    #[test]
    fn ディレクトリの_fsync_の失敗は警告にする() {
        for errno in [libc::EINVAL, libc::EIO] {
            let t = Tmp::new(&format!("fsyncdir{errno}"));
            let ufs = UnixFs::default();
            let a = t.p("a.txt");
            fs::write(&a, b"old\n").unwrap();
            let expect = stamp_of(&ufs, &a);
            let _g = hooks::inject_errno("fsync_dir", errno);
            let r = save(&ufs, &a, b"new\n", expect).unwrap();
            assert_eq!(fs::read(&a).unwrap(), b"new\n");
            assert!(
                r.warnings.contains(&SaveWarning::FsyncFailed),
                "errno {errno}: {:?}",
                r.warnings
            );
        }
    }
}
