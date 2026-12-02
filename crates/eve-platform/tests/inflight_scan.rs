//! 起動時の走査 (docs/05 §4.6、03 §10.3 手順 1b): `list_inflight` と `list_orphan_backups`。実ファイルで、
//! 動いていないプロセスが残したフラグ・事前バックアップだけを返し、動いているプロセスのものは除く。

#![cfg(any(windows, target_os = "linux"))]

use std::fs;
use std::path::{Path, PathBuf};

use eve_core::{FileSystem, SaveMethod};
#[cfg(windows)]
use eve_platform::fs::WinFs as NativeFs;
#[cfg(unix)]
use eve_platform::unix_fs::UnixFs as NativeFs;

/// 動いていない pid (Windows の pid は 4 の倍数で、この値は割り当てられない)。
const DEAD_PID: u32 = 0xFFFF_FFF0;

struct Env {
    root: PathBuf,
    state: PathBuf,
    fs: NativeFs,
}

impl Env {
    fn new(tag: &str) -> Env {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("eve-scan-{tag}-{}-{n}", std::process::id()));
        let state = root.join("state");
        fs::create_dir_all(&state).unwrap();
        Env {
            fs: NativeFs::new(&state),
            root,
            state,
        }
    }

    /// `recovery/inflight/<key>/<name>` にフラグを置く。
    fn flag(&self, key: &str, name: &str, body: &str) -> PathBuf {
        let dir = self.state.join("recovery").join("inflight").join(key);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        fs::write(&p, body).unwrap();
        p
    }

    fn backup(&self, name: &str, body: &[u8]) -> PathBuf {
        let dir = self.state.join("backup");
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        fs::write(&p, body).unwrap();
        p
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn flag_body(target: &Path, pid: u32, method: &str) -> String {
    format!(
        "format_version = 1\ntarget = \"{}\"\npid = {pid}\nmethod = \"{method}\"\nbackup_recorded = false\nbackup_complete = false\n",
        target.display().to_string().replace('\\', "\\\\")
    )
}

#[test]
fn 動いていないプロセスのフラグを全部返す() {
    let e = Env::new("flags");
    let a = e.root.join("a.txt");
    let b = e.root.join("b.txt");
    e.flag(
        "aaaa",
        &format!("{DEAD_PID}-1.toml"),
        &flag_body(&a, DEAD_PID, "atomic"),
    );
    e.flag(
        "aaaa",
        &format!("{DEAD_PID}-2.toml"),
        &flag_body(&a, DEAD_PID, "in_place"),
    );
    e.flag(
        "bbbb",
        &format!("{DEAD_PID}-1.toml"),
        &flag_body(&b, DEAD_PID, "new_file"),
    );
    let recs = e.fs.list_inflight().unwrap();
    assert_eq!(recs.len(), 3, "{recs:?}");
    assert!(recs.iter().all(|r| !r.malformed && r.pid == DEAD_PID));
    let methods: Vec<_> = recs.iter().map(|r| r.method).collect();
    assert!(methods.contains(&SaveMethod::InPlace));
    assert!(methods.contains(&SaveMethod::NewFile));
    assert!(recs.iter().any(|r| r.target.as_path() == b));
}

#[test]
fn 動いているプロセスのフラグは除く() {
    let e = Env::new("alive");
    let a = e.root.join("a.txt");
    let me = std::process::id();
    e.flag(
        "aaaa",
        &format!("{me}-1.toml"),
        &flag_body(&a, me, "atomic"),
    );
    e.flag(
        "aaaa",
        &format!("{DEAD_PID}-1.toml"),
        &flag_body(&a, DEAD_PID, "atomic"),
    );
    let recs = e.fs.list_inflight().unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].pid, DEAD_PID);
}

#[test]
fn 壊れたフラグは_malformed_で返す() {
    let e = Env::new("bad");
    e.flag("aaaa", &format!("{DEAD_PID}-1.toml"), "garbage");
    e.flag("aaaa", "readme.txt", "toml ではない");
    let recs = e.fs.list_inflight().unwrap();
    assert_eq!(recs.len(), 1, "{recs:?}");
    assert!(recs[0].malformed);
    assert_eq!(recs[0].pid, DEAD_PID, "pid はファイル名から");
}

#[test]
fn 状態ディレクトリが空ならどちらも空() {
    let e = Env::new("empty");
    let actual = e.fs.list_inflight().unwrap();
    assert!(actual.is_empty(), "{actual:?}");
    let actual = e.fs.list_orphan_backups().unwrap();
    assert!(actual.is_empty(), "{actual:?}");
}

#[test]
fn 孤児の事前バックアップを列挙する() {
    let e = Env::new("bak");
    let me = std::process::id();
    let full = e.backup(
        &format!("0123456789abcdef-20261030T010203Z-{DEAD_PID}.bak"),
        b"hello",
    );
    let part = e.backup(
        &format!("0123456789abcdef-20261030T010204Z-{DEAD_PID}.bak.tmp"),
        b"he",
    );
    // 動いているプロセスの分、形に合わない名前、サブディレクトリは含めない
    e.backup(
        &format!("0123456789abcdef-20261030T010205Z-{me}.bak"),
        b"live",
    );
    e.backup("notes.txt", b"x");
    e.backup("no-pid.bak", b"x");
    fs::create_dir_all(e.state.join("backup").join("fr119")).unwrap();
    let got = e.fs.list_orphan_backups().unwrap();
    assert_eq!(got.len(), 2, "{got:?}");
    let f = got.iter().find(|o| o.path.as_path() == full).unwrap();
    assert!(!f.partial);
    assert_eq!((f.pid, f.len), (DEAD_PID, 5));
    let p = got.iter().find(|o| o.path.as_path() == part).unwrap();
    assert!(p.partial);
    assert_eq!(p.len, 2);
}

#[test]
fn 名前の変更は既存のファイルを置き換えない() {
    use eve_core::FsPath;
    let e = Env::new("rename");
    let a = e.root.join("a.bak");
    let b = e.root.join("a.txt");
    fs::write(&a, b"old").unwrap();
    e.fs.rename_no_replace(&FsPath::new(&a), &FsPath::new(&b))
        .unwrap();
    assert!(!a.exists());
    assert_eq!(fs::read(&b).unwrap(), b"old");
    // 行き先が在れば失敗し、どちらも変えない
    fs::write(&a, b"other").unwrap();
    assert!(
        e.fs.rename_no_replace(&FsPath::new(&a), &FsPath::new(&b))
            .is_err()
    );
    assert_eq!(fs::read(&a).unwrap(), b"other");
    assert_eq!(fs::read(&b).unwrap(), b"old");
}

// 05 §4.6「フラグを消すのは『確かに無い』と分かるときだけ」の 6 (Issue #704): 在るのに列挙できないことを、空と区別する
#[test]
fn フラグの置き場所を列挙できなければエラー() {
    let e = Env::new("unlistable");
    let dir = e.state.join("recovery");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("inflight"), b"not a directory").unwrap();
    let actual = e.fs.list_inflight();
    assert!(actual.is_err(), "{actual:?}");
}

#[test]
fn 読めないフラグのあるキーの書込途中の写しは孤児にしない() {
    let e = Env::new("bak-malformed");
    // 16 桁の 16 進のキー。固定の並びの文字列は秘密情報の検出 (gitleaks) に当たるので、繰り返しで作る
    let key = "a1".repeat(8);
    e.backup(&format!("{key}-20261030T010204Z-{DEAD_PID}.bak.tmp"), b"he");
    let flag = e.flag(&key, &format!("{DEAD_PID}-1.toml"), "garbage");
    let actual = e.fs.list_orphan_backups().unwrap();
    assert!(actual.is_empty(), "{actual:?}");
    // 解析できるフラグだけなら返す (どのフラグが記録したかは core が照合する)
    fs::write(
        &flag,
        flag_body(&e.root.join("a.txt"), DEAD_PID, "in_place"),
    )
    .unwrap();
    assert_eq!(e.fs.list_orphan_backups().unwrap().len(), 1);
    // その写しを記録したフラグがあれば返さない
    let last = e
        .state
        .join("backup")
        .join(format!("{key}-20261030T010204Z-{DEAD_PID}.bak"));
    let last = last.display().to_string().replace('\\', "\\\\");
    let body = flag_body(&e.root.join("a.txt"), DEAD_PID, "in_place");
    fs::write(&flag, format!("{body}backup = \"{last}\"\n")).unwrap();
    let actual = e.fs.list_orphan_backups().unwrap();
    assert!(actual.is_empty(), "{actual:?}");
}

// 外れたボリュームの見え方と `FsError` の写像 (05 §4.6 の 1): フォルダごと無い = ParentMissing、空のフォルダ = 詳細なし
#[test]
fn フォルダごと無いパスと空のフォルダの中のパスを区別できる() {
    use eve_core::{FsErrorDetail, FsErrorKind, FsPath};
    let e = Env::new("unplugged");
    let meta = |p: &Path| e.fs.metadata(&FsPath::new(p)).unwrap_err();
    let mount = e.root.join("mnt");
    let err = meta(&mount.join("a.txt"));
    assert_eq!(err.kind, FsErrorKind::NotFound);
    assert!(
        matches!(err.detail, Some(FsErrorDetail::ParentMissing { .. })),
        "{err:?}"
    );
    fs::create_dir(&mount).unwrap();
    let err = meta(&mount.join("a.txt"));
    assert_eq!((err.kind, err.detail), (FsErrorKind::NotFound, None));
}

// Windows の外れたドライブ文字は、直下のパスでも ERROR_PATH_NOT_FOUND (ParentMissing) になり「無い」にならない
#[cfg(windows)]
#[test]
fn 無いドライブの直下のパスは親が無い扱い() {
    use eve_core::{FsErrorDetail, FsPath};
    let e = Env::new("no-drive");
    let Some(letter) = ('D'..='Z')
        .rev()
        .find(|c| !Path::new(&format!("{c}:\\")).exists())
    else {
        return; // 空いているドライブ文字が無い
    };
    let err =
        e.fs.metadata(&FsPath::from(format!("{letter}:\\a.txt").as_str()))
            .unwrap_err();
    assert!(
        matches!(err.detail, Some(FsErrorDetail::ParentMissing { .. }))
            || err.kind != eve_core::FsErrorKind::NotFound,
        "{err:?}"
    );
}
