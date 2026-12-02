//! Unix の API の安全な包み (R5)。原子的保存・直接上書き・スワップの走査などのアルゴリズムの側は unsafe を持たず、ここの関数だけを呼ぶ。
//!
//! - この mod: 実効ユーザー・所有者のみのディレクトリ・空き容量・プロセスの起動時刻と生存・ホーム・自プロセスの強制終了 (テストのフック)。
//! - `fs`: 書けるかの問い合わせ・xattr・上書きしない名前の変更・領域の確保・fsync。Linux 専用のもの (`renameat2`・`f*xattr`・
//!   `fallocate`) は `cfg(target_os = "linux")` に閉じ、他の Unix は「使えない」の値を返す差し替え点にする (中身は v1.x)。
//! - `owner`: 所有者の検査 (07 §12.1) の `fstatat`・`openat`・`fstatfs`・uid の名前。

#![allow(unsafe_code)]

mod fs;
pub(crate) mod owner;

use std::io;
use std::path::Path;

use eve_core::FileTime;

use crate::save_check::IdAcrossReplace;

pub(crate) use fs::{
    can_read_write, can_write, clear_nonblocking, fallocate_keep_size, fsync, get_xattr,
    get_xattr_at, list_xattrs, rename_noreplace, set_xattr,
};

pub(crate) fn euid() -> u32 {
    // SAFETY: 引数の無いシステムコール。
    unsafe { libc::geteuid() }
}

pub(crate) fn delete(path: &Path) -> bool {
    std::fs::remove_file(path).is_ok()
}

/// 代替の退避先などの既存のディレクトリを使ってよいか (05 §7.5): シンボリックリンクでない・所有者が自分・mode が 0700。
pub(crate) fn owned_by_me(path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path)?;
    Ok(!m.file_type().is_symlink() && m.uid() == euid() && m.mode() & 0o777 == 0o700)
}

/// `path` のある FS の、呼び出し元が使える空き容量 (バイト、`statvfs` の `f_bavail`)。調べられなければ `None`。
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: ゼロ初期化した `statvfs` (全フィールドが整数) に書かせる。
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: NUL 終端のパスと有効な書込先。
    if unsafe { libc::statvfs(c.as_ptr(), &raw mut st) } != 0 {
        return None;
    }
    #[allow(clippy::useless_conversion)]
    Some(u64::from(st.f_bavail).saturating_mul(u64::from(st.f_frsize)))
}

/// FS の種類 (05 §5.5 の `FsKind` の判定) と、そこの `(st_dev, st_ino)` を同じファイルの判定に使ってよいか (05 §5.4 の (1)、
/// `FileMeta.file_id_unique`)、置換 (`rename`・`link`) をまたいで識別が保たれるか (05 §5.4 の「置換をまたいで識別が保たれる FS」、
/// §4.1 手順 7)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FsClass {
    /// FS の種類。
    pub kind: eve_core::FsKind,
    /// 識別を同じファイルの判定に使ってよい。
    pub id_trusted: bool,
    /// 置換をまたいで識別が保たれるか (`id_trusted` とは別の性質。今は材料が同じ)。
    pub across_replace: IdAcrossReplace,
}

impl FsClass {
    /// 判定できなかった (`Unknown`。識別は信頼せず、置換をまたいで保たれるとも見ない)。
    const UNKNOWN: FsClass = FsClass {
        kind: eve_core::FsKind::Unknown,
        id_trusted: false,
        across_replace: IdAcrossReplace::MayChange,
    };
}

/// 9p の `f_type` (`linux/magic.h` の `V9FS_MAGIC`)。WSL2 の `DrvFs` (`/mnt/c` など) はこれを返す。
#[cfg(any(target_os = "linux", test))]
const P9_FS: u32 = 0x0102_1997;

/// ネットワーク・共有の FS の `f_type` (05 §5.5)。値はカーネルの公開されたヘッダで確かめたものだけ (`linux/magic.h` の
/// NFS・SMB・CIFS・SMB2・9p (WSL の `DrvFs` を含む)・FUSE・AFS・kAFS・Coda・Ceph・NCP・OCFS2 と、`linux/gfs2_ondisk.h` の
/// GFS2)。Lustre・GPFS は公開されたヘッダに値が無いので入れない (`Local` になる)。vboxsf はカーネルのソースの値で、
/// `FsKind` では `Local` のまま、所有者の検査では判定できない側に入れる (`OWNER_MAPPED_FS`)。
#[cfg(any(target_os = "linux", test))]
const NETWORK_FS: [(u32, &str); 13] = [
    (0x6969, "nfs"),
    (0x517B, "smb"),
    (0xFF53_4D42, "cifs"),
    (0xFE53_4D42, "smb2"),
    (P9_FS, "9p"),
    (0x6573_5546, "fuse"),
    (0x5346_414F, "afs"),
    (0x6B41_4653, "kafs"),
    (0x7375_7245, "coda"),
    (0x00C3_6400, "ceph"),
    (0x564C, "ncp"),
    (0x7461_636F, "ocfs2"),
    (0x0116_1970, "gfs2"),
];

/// 識別を信頼しない FS の `f_type` (`linux/magic.h` の MSDOS (vfat を含む)・`exFAT`)。識別はカーネルが割り当てる番号
/// (`iunique()`) で、ディスクには無い。rename では保たれるが、inode のキャッシュから追い出された後に読み直すと別の番号になる
/// ことがあり、削除の後に使い回される (05 §5.4)。
#[cfg(any(target_os = "linux", test))]
const REUSED_ID_FS: [u32; 2] = [0x4D44, 0x2011_BAB0];

/// 所有者と mode をマウントの指定で写す、ローカルの FS の `f_type` (07 §12.1 の OWN-3 の (ii))。値は `linux/magic.h`
/// (MSDOS (vfat を含む)・`exFAT`・ISO 9660・UDF。NTFS (古いドライバ) は Linux 6.8 までの `linux/magic.h` の
/// `NTFS_SB_MAGIC`) と、カーネルのソースの定数 (`fs/ntfs3/super.c` の `s_magic`、`fs/vboxsf/super.c` の
/// `VBOXSF_SUPER_MAGIC`、`include/linux/hfs_common.h` の `HFS_SUPER_MAGIC`・`HFSPLUS_SUPER_MAGIC` (statfs が返す値)) で
/// 確かめた (2026-11-23)。ntfs-3g は FUSE なので `NETWORK_FS` の側で判定できない。
#[cfg(any(target_os = "linux", test))]
const OWNER_MAPPED_FS: [(u32, &str); 9] = [
    (0x4D44, "vfat"),
    (0x2011_BAB0, "exfat"),
    (0x7366_746E, "ntfs3"),
    (0x5346_544E, "ntfs"),
    (0x9660, "iso9660"),
    (0x1501_3346, "udf"),
    (0x786F_4256, "vboxsf"),
    (0x4244, "hfs"),
    (0x482B, "hfsplus"),
];

/// 所有者を判定できない FS なら、その名前 (07 §12.1 の OWN-3。05 §5.5 の `FsKind::Network` の FS のすべてと、
/// 所有者を写すローカルの FS)。判定できる FS (ext4・xfs・btrfs・tmpfs・zfs・overlayfs など) は `None`。
#[cfg(any(target_os = "linux", test))]
pub(crate) fn owner_unknown_fs(f_type: u32) -> Option<&'static str> {
    NETWORK_FS
        .iter()
        .chain(OWNER_MAPPED_FS.iter())
        .find(|(t, _)| *t == f_type)
        .map(|(_, name)| *name)
}

/// `statfs` の `f_type` (下位 32 bit) から FS の種類を決める (純粋な関数。05 §5.5 の表)。
#[cfg(any(target_os = "linux", test))]
pub(crate) fn classify(f_type: u32) -> FsClass {
    if NETWORK_FS.iter().any(|(t, _)| *t == f_type) {
        // FUSE・9p (WSL の DrvFs) を含む: 後ろの FS 次第なので、置換をまたいで保たれるとも見ない
        FsClass {
            kind: eve_core::FsKind::Network,
            id_trusted: false,
            across_replace: IdAcrossReplace::MayChange,
        }
    } else {
        let fat = REUSED_ID_FS.contains(&f_type);
        FsClass {
            kind: eve_core::FsKind::Local,
            id_trusted: !fat,
            across_replace: if fat {
                IdAcrossReplace::MayChange
            } else {
                IdAcrossReplace::Kept
            },
        }
    }
}

/// `path` のある FS の種類 (`classify`)。Linux は `statfs` の `f_type` で見分ける (シンボリックリンクは辿った先の FS)。
/// `statfs` の失敗と Linux 以外の Unix は `FsClass::UNKNOWN`。
#[cfg(target_os = "linux")]
pub(crate) fn fs_class(path: &Path) -> FsClass {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return FsClass::UNKNOWN;
    };
    // SAFETY: ゼロ初期化した `statfs` (全フィールドが整数) に書かせる。
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: NUL 終端のパスと有効な書込先。
    if unsafe { libc::statfs(c.as_ptr(), &raw mut st) } != 0 {
        return FsClass::UNKNOWN;
    }
    classify(f_type_bits(&st))
}

/// `path` のある FS の `statfs` の `f_type` (下位 32 bit。シンボリックリンクは辿った先の FS)。ファイル監視の FS の判定
/// (05 §12.2 の 4) に使う。
///
/// # Errors
///
/// `statfs` の失敗 (無い・権限が無いなど) と、パスが NUL を含むとき。
#[cfg(target_os = "linux")]
pub(crate) fn statfs_type(path: &Path) -> io::Result<u32> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: ゼロ初期化した `statfs` (全フィールドが整数) に書かせる。
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: NUL 終端のパスと有効な書込先。
    if unsafe { libc::statfs(c.as_ptr(), &raw mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(f_type_bits(&st))
}

/// `statfs` の `f_type` の下位 32 bit (`linux/magic.h` の値と比べる形)。`f_type` の型は libc と target ごとに違い
/// (glibc は符号付きで 64 bit では `i64`・32 bit では `i32`、musl は符号無し、macOS は `u32`)、`0x9123683E` のような値は
/// 符号付きの型では負になる。`as` でビットをそのまま下位 32 bit にする (`try_from` は負の値で失敗し、`& 0xFFFF_FFFF` は
/// 32 bit の型で桁あふれのリテラルになる)。
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::unnecessary_cast,
    reason = "f_type の型が target ごとに違い、どの lint が出るかも target で変わる (expect にすると出ない target で警告になる)"
)]
pub(crate) fn f_type_bits(st: &libc::statfs) -> u32 {
    st.f_type as u32
}

/// Linux 以外の Unix: 判定しない (`Unknown`。識別は信頼しない)。macOS へ移すときは `statfs` の `f_fstypename` で見分ける。
#[cfg(not(target_os = "linux"))]
pub(crate) fn fs_class(_path: &Path) -> FsClass {
    FsClass::UNKNOWN
}

/// `path` が 9p (WSL2 の `DrvFs` を含む) の上にあるか。`path` を調べられなければ (無いなど) 親のフォルダで見る。
#[cfg(target_os = "linux")]
pub(crate) fn on_9p(path: &Path) -> bool {
    statfs_type_or_parent(path).is_ok_and(|t| t == P9_FS)
}

/// `path` の FS の `f_type`。`path` を調べられなければ親のフォルダのもの。
#[cfg(target_os = "linux")]
fn statfs_type_or_parent(path: &Path) -> io::Result<u32> {
    statfs_type(path).or_else(|e| path.parent().map_or(Err(e), statfs_type))
}

/// Linux 以外の Unix に WSL は無い。
#[cfg(not(target_os = "linux"))]
pub(crate) fn on_9p(_path: &Path) -> bool {
    false
}

/// 1 段だけ 0700 で作る (05 §5.6。在れば何もしない)。
pub(crate) fn create_dir_private(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Ok(()),
        // 並行して作られた
        Err(_) if dir.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// pid のプロセスの起動時刻 (Linux: `/proc/<pid>/stat` の starttime + `/proc/stat` の btime)。取れなければ `None`。
pub(crate) fn process_start_of(pid: u32) -> Option<FileTime> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm は括弧で囲まれ、空白や括弧を含み得るので、最後の `)` の後ろから数える (state が 3 番目、starttime が 22 番目)
    let rest = &stat[stat.rfind(')')? + 1..];
    let ticks: u64 = rest.split_whitespace().nth(19)?.parse().ok()?;
    let btime: i64 = std::fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    // SAFETY: 引数の値だけを読む問い合わせ。
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let hz = u64::try_from(hz).ok().filter(|h| *h > 0)?;
    let secs = btime + i64::try_from(ticks / hz).ok()?;
    let nanos = u32::try_from((ticks % hz) * 1_000_000_000 / hz).ok()?;
    Some(FileTime { secs, nanos })
}

/// パスワードデータベースの自分 (`geteuid()`) のホーム (`getpwuid_r`)。引けなければ `None`。
pub(crate) fn passwd_home() -> Option<String> {
    let mut buf = vec![0u8; 4096];
    // SAFETY: ゼロ初期化した passwd に、`buf` を作業領域として書かせる。結果のポインタは `buf` か `pw` を指す。
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut out: *mut libc::passwd = std::ptr::null_mut();
        let r = libc::getpwuid_r(
            euid(),
            &raw mut pw,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &raw mut out,
        );
        if r != 0 || out.is_null() || pw.pw_dir.is_null() {
            return None;
        }
        let dir = std::ffi::CStr::from_ptr(pw.pw_dir)
            .to_string_lossy()
            .into_owned();
        (!dir.is_empty()).then_some(dir)
    }
}

/// pid のプロセスが動いているか (`kill(pid, 0)`。`EPERM` は「いるが送れない」)。
pub(crate) fn pid_running(pid: u32) -> bool {
    // 0 や負の値 (プロセスグループ) にならない pid だけを問い合わせる
    let Ok(p) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if p <= 0 {
        return false;
    }
    // SAFETY: シグナル 0 は送らずに存在と権限だけを確かめる。
    if unsafe { libc::kill(p, 0) } == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// プロセスを今すぐ終了する (`SIGKILL`。Drop も `atexit` も走らせない。テストのフックだけ)。
#[cfg(feature = "test-hooks")]
pub(crate) fn kill_self() -> ! {
    // SAFETY: 自プロセスに SIGKILL を送る (捕まえられない)。
    unsafe {
        libc::kill(libc::getpid(), libc::SIGKILL);
    }
    std::process::abort()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::create_private;

    #[test]
    fn fs_の種類の表() {
        use eve_core::FsKind;
        let net = FsClass {
            kind: FsKind::Network,
            id_trusted: false,
            across_replace: IdAcrossReplace::MayChange,
        };
        let local = |id_trusted, across_replace| FsClass {
            kind: FsKind::Local,
            id_trusted,
            across_replace,
        };
        // ネットワーク・共有の FS は識別を信頼しない (値は linux/magic.h・linux/gfs2_ondisk.h)
        for (t, name) in NETWORK_FS {
            assert_eq!(classify(t), net, "{name} ({t:#x})");
        }
        // ローカルでも FAT (msdos・vfat)・exFAT は識別を信頼せず、置換をまたいで保たれるとも見ない
        let fat = local(false, IdAcrossReplace::MayChange);
        assert_eq!(classify(0x4D44), fat, "msdos");
        assert_eq!(classify(0x2011_BAB0), fat, "exfat");
        // ext4・tmpfs・btrfs・xfs は信頼し、置換をまたいで保たれる
        for t in [0xEF53, 0x0102_1994, 0x9123_683E, 0x5846_5342] {
            assert_eq!(classify(t), local(true, IdAcrossReplace::Kept), "{t:#x}");
        }
        // FUSE・9p (WSL の DrvFs) はネットワークの側 (保たれない側)
        assert_eq!(classify(0x6573_5546), net, "fuse");
        assert_eq!(classify(0x0102_1997), net, "9p");
        assert_eq!(FsClass::UNKNOWN.across_replace, IdAcrossReplace::MayChange);
    }

    // 無い T (置換の途中で消えたなど) は、親のフォルダの FS で見る
    // spec: 05 §4.3 の「使用中と権限の不足の見分け」の (2)
    #[cfg(target_os = "linux")]
    #[test]
    fn 無いパスの_fs_の種類は親のフォルダで見る() {
        let dir = std::env::temp_dir();
        let missing = dir.join(format!("eve-no-such-file-{}", std::process::id()));
        assert!(statfs_type(&missing).is_err());
        assert_eq!(
            statfs_type_or_parent(&missing).unwrap(),
            statfs_type(&dir).unwrap()
        );
        // /proc は一時ディレクトリと違う FS: 在るパスは自分の FS で見る
        assert_eq!(
            statfs_type_or_parent(Path::new("/proc/self/stat")).unwrap(),
            0x9fa0
        );
        assert!(statfs_type_or_parent(Path::new("/no/such/dir/file")).is_err());
    }

    #[test]
    fn 所有者を判定できない_fs_の表() {
        // ネットワーク・共有の FS (05 §5.5 の表をそのまま引く) は名前を返す
        for (t, name) in NETWORK_FS {
            assert_eq!(owner_unknown_fs(t), Some(name), "{t:#x}");
        }
        assert_eq!(owner_unknown_fs(0x0102_1997), Some("9p"), "WSL2 の DrvFs");
        assert_eq!(
            owner_unknown_fs(0x6573_5546),
            Some("fuse"),
            "virtiofs・sshfs・ntfs-3g"
        );
        // 所有者を写すローカルの FS
        for (t, name) in [
            (0x4D44, "vfat"),
            (0x2011_BAB0, "exfat"),
            (0x7366_746E, "ntfs3"),
            (0x9660, "iso9660"),
            (0x1501_3346, "udf"),
            (0x786F_4256, "vboxsf"),
            (0x4244, "hfs"),
            (0x482B, "hfsplus"),
        ] {
            assert_eq!(owner_unknown_fs(t), Some(name), "{t:#x}");
        }
        // ext4・tmpfs・btrfs・xfs・zfs・overlayfs は判定する
        for t in [
            0xEF53,
            0x0102_1994,
            0x9123_683E,
            0x5846_5342,
            0x2FC1_2FC1,
            0x794C_7630,
        ] {
            assert_eq!(owner_unknown_fs(t), None, "{t:#x}");
        }
    }

    #[test]
    fn 自分の起動時刻と生存を取れる() {
        let me = std::process::id();
        let t = process_start_of(me).expect("起動時刻");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let now = i64::try_from(now).unwrap();
        assert!(t.secs <= now + 2 && t.secs > now - 24 * 3600, "{t:?}");
        assert!(pid_running(me));
        assert!(!pid_running(0));
        assert!(!pid_running(0xFFFF_FFF0));
    }

    #[test]
    fn 所有者のみのディレクトリとファイル() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("eve-sys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("private");
        create_dir_private(&p).unwrap();
        create_dir_private(&p).unwrap();
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(owned_by_me(&p).unwrap());
        let f = p.join("a.toml");
        create_private(&f).unwrap();
        assert_eq!(
            std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!owned_by_me(&p).unwrap(), "0700 でなければ使わない");
        assert!(free_bytes(&d).is_some_and(|f| f > 0));
        let _ = std::fs::remove_dir_all(&d);
    }
}
