//! WSL の `DrvFs` の上で、Windows 側の他のプログラムが使用中のファイルの保存を実機で確かめる (docs/05 §4.3 の「使用中と権限の不足の
//! 見分け」。Issue #705)。`EVE_TEST_DRVFS_DIR` に `DrvFs` の上のディレクトリ (後ろは NTFS) を指したときだけ確かめる
//! (CI には無い。05 §4.3 の「確かめ方」)。無ければ何もしない。使用中にするのは `powershell.exe` (WSL の相互運用が要る)。

#![cfg(target_os = "linux")]
#![allow(clippy::print_stderr)]

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use eve_core::{
    CancelToken, ChunkError, Expect, FileStamp, FileSystem, FsError, FsErrorKind, FsPath,
    ReadChunks, SaveOptions, SaveReport,
};
use eve_platform::unix_fs::UnixFs;

/// 共有違反の再試行の待ちの合計 (05 §4.2)。
const WAITS: Duration = Duration::from_millis(2550);

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Option<Dir> {
        let Some(base) = std::env::var_os("EVE_TEST_DRVFS_DIR") else {
            eprintln!("EVE_TEST_DRVFS_DIR が無い: 確かめない");
            return None;
        };
        let d = PathBuf::from(base).join(format!("eve-drvfs-{tag}-{}", std::process::id()));
        fs::create_dir_all(&d).expect("作業ディレクトリ");
        Some(Dir(d))
    }
}

impl Drop for Dir {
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

/// Windows のプロセスが `p` を開いている。`hold_ms` たつか、落とすと閉じる。
struct Holder(Child);

impl Holder {
    /// `access`・`share` は .NET の `FileAccess`・`FileShare` の値の名前。開き終えてから返る。
    fn open(p: &Path, access: &str, share: &str, hold_ms: u64) -> Holder {
        let win = Command::new("wslpath")
            .arg("-w")
            .arg(p)
            .output()
            .expect("wslpath");
        let win = String::from_utf8(win.stdout).expect("UTF-8");
        let script = format!(
            "$f=[IO.File]::Open('{}','Open','{access}','{share}');'ready';Start-Sleep -Milliseconds {hold_ms};$f.Dispose()",
            win.trim()
        );
        let mut c = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("powershell.exe (WSL の相互運用)");
        let mut line = String::new();
        BufReader::new(c.stdout.take().expect("標準出力"))
            .read_line(&mut line)
            .expect("開いた知らせ");
        assert_eq!(line.trim(), "ready", "Windows 側で開けた");
        Holder(c)
    }

    fn wait(mut self) {
        assert!(self.0.wait().expect("終わる").success());
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Case {
    dir: Dir,
    fsys: UnixFs,
    file: FsPath,
}

impl Case {
    fn new(tag: &str) -> Option<Case> {
        let dir = Dir::new(tag)?;
        let file = FsPath::new(dir.0.join("a.txt"));
        fs::write(file.as_path(), b"old\n").expect("元のファイル");
        let fsys = UnixFs::new(dir.0.join("state"));
        Some(Case { dir, fsys, file })
    }

    fn opts(&self) -> SaveOptions {
        let m = self.fsys.metadata(&self.file).expect("metadata");
        SaveOptions::user_file(Expect::Stamp(FileStamp::from_meta(&m, None)))
    }

    fn atomic(&self) -> Result<SaveReport, FsError> {
        self.fsys
            .write_atomic(&self.file, &mut Bytes(Some(b"new\n")), &self.opts())
    }

    fn in_place(&self) -> Result<SaveReport, FsError> {
        self.fsys.write_in_place(
            &self.file,
            &mut Bytes(Some(b"new\n")),
            4,
            &self.opts(),
            &CancelToken::new(),
        )
    }

    fn body(&self) -> Vec<u8> {
        fs::read(self.file.as_path()).expect("読む")
    }

    /// 元のファイルと状態ディレクトリのほかに何も残っていない。保存中フラグも無い。
    fn assert_clean(&self) {
        let mut names: Vec<String> = fs::read_dir(&self.dir.0)
            .expect("列挙")
            .map(|e| e.expect("項目").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a.txt", "state"]);
        let left = self
            .fsys
            .inflight_for(&self.file)
            .expect("保存中フラグの列挙");
        assert!(left.is_empty(), "{left:?}");
    }
}

// spec: 05 §4.3 の「使用中と権限の不足の見分け」
#[test]
fn 使用中の間だけ再試行して置き換える() {
    let Some(c) = Case::new("retry") else { return };
    let h = Holder::open(c.file.as_path(), "Read", "Read", 700);
    let start = Instant::now();
    c.atomic().expect("相手が閉じれば保存できる");
    assert!(start.elapsed() < WAITS, "{:?}", start.elapsed());
    assert_eq!(c.body(), b"new\n");
    c.assert_clean();
    h.wait();
}

// spec: 05 §4.3 の「使用中と権限の不足の見分け」
#[test]
fn 使用中のままなら_busy_で元のファイルを変えない() {
    for (access, share) in [
        ("Read", "ReadWrite"),
        ("ReadWrite", "Read"),
        ("Read", "None"),
    ] {
        let Some(c) = Case::new(&format!("held-{access}-{share}")) else {
            return;
        };
        let h = Holder::open(c.file.as_path(), access, share, 60_000);
        let start = Instant::now();
        let e = c.atomic().expect_err("使用中");
        assert!(start.elapsed() >= WAITS, "{:?}", start.elapsed());
        assert_eq!((e.kind, e.detail), (FsErrorKind::Busy, None), "{share}");
        c.assert_clean();
        drop(h);
        // powershell.exe を止めても、Windows 側で閉じ終わるまで少しかかる
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(c.body(), b"old\n");
        c.atomic().expect("閉じれば保存できる");
        assert_eq!(c.body(), b"new\n");
    }
}

// spec: 05 §4.4 手順 3
#[test]
fn 使用中の直接上書きと読込も_busy() {
    let Some(c) = Case::new("inplace") else {
        return;
    };
    let h = Holder::open(c.file.as_path(), "Read", "None", 60_000);
    let e = c.in_place().expect_err("使用中");
    assert_eq!(e.kind, FsErrorKind::Busy);
    c.assert_clean();
    let e = c.fsys.open_read(&c.file).err().expect("使用中");
    assert_eq!(e.kind, FsErrorKind::Busy);
    drop(h);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(c.body(), b"old\n");
    let h = Holder::open(c.file.as_path(), "Read", "None", 700);
    c.in_place().expect("相手が閉じれば保存できる");
    assert_eq!(c.body(), b"new\n");
    c.assert_clean();
    h.wait();
}

/// Linux 側の拡張属性の操作 (`python3`。この crate の試験だけのために xattr の依存を足さない)。
fn xattr(p: &Path, code: &str) -> String {
    let out = Command::new("python3")
        .args(["-c", &format!("import os,sys; p=sys.argv[1]; {code}")])
        .arg(p)
        .output()
        .expect("python3");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .expect("UTF-8")
        .trim()
        .to_owned()
}

/// 保存の準備の間は共有なしで開かれていて T を読むために開けなくても、再試行で置き換わったら拡張属性は写っている。
// spec: 05 §4.3 の「使用中と権限の不足の見分け」
// verifies: FR-106
#[test]
fn 共有なしで使用中の間に始めた保存も拡張属性を保つ() {
    let Some(c) = Case::new("xattr") else { return };
    xattr(c.file.as_path(), "os.setxattr(p, 'user.t', b'v')");
    let h = Holder::open(c.file.as_path(), "Read", "None", 900);
    assert!(
        fs::File::open(c.file.as_path()).is_err(),
        "保存を始めるときは開けない"
    );
    let r = c.atomic().expect("相手が閉じれば保存できる");
    assert_eq!(c.body(), b"new\n");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(
        xattr(c.file.as_path(), "print(os.getxattr(p, 'user.t').decode())"),
        "v"
    );
    h.wait();
}

// 削除の共有を許して開いている相手には、これまでどおり待たずに置き換わる
#[test]
fn 削除の共有を許していれば待たずに置き換わる() {
    let Some(c) = Case::new("share-delete") else {
        return;
    };
    let h = Holder::open(c.file.as_path(), "Read", "ReadWrite, Delete", 60_000);
    c.atomic().expect("置き換わる");
    assert_eq!(c.body(), b"new\n");
    drop(h);
}

/// Windows の ACL で書く権限が無い T は、使用中とみなさずにすぐ `PermissionDenied`。
// spec: 05 §4.3 の「使用中と権限の不足の見分け」
#[test]
fn acl_で書けなければ権限の不足のまま() {
    let Some(c) = Case::new("acl") else { return };
    let win = Command::new("wslpath")
        .arg("-w")
        .arg(c.file.as_path())
        .output()
        .expect("wslpath");
    let win = String::from_utf8(win.stdout).expect("UTF-8");
    let acl = |change: &str| {
        let script = format!("icacls '{}' {change} | Out-Null", win.trim());
        let ok = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .status()
            .expect("powershell.exe");
        assert!(ok.success());
    };
    acl("/inheritance:r /grant:r \"${env:USERDOMAIN}\\${env:USERNAME}:(RX)\"");
    let mut opts = c.opts();
    // 「読み取り専用を解除して保存」を選んだ後でも、ACL は解除できない
    opts.clear_readonly = true;
    let start = Instant::now();
    let atomic = c
        .fsys
        .write_atomic(&c.file, &mut Bytes(Some(b"new\n")), &opts)
        .map(|_| ());
    let atomic_took = start.elapsed();
    let start = Instant::now();
    let in_place = c.in_place().map(|_| ());
    let in_place_took = start.elapsed();
    acl("/reset");
    assert_eq!(
        atomic.expect_err("書けない").kind,
        FsErrorKind::PermissionDenied
    );
    assert_eq!(
        in_place.expect_err("書けない").kind,
        FsErrorKind::PermissionDenied
    );
    // 再試行が尽きるまで待てば、1 つの操作だけで WAITS 以上かかる (操作ごとに比べて、遅い FS の分を足し合わせない)
    assert!(
        atomic_took < WAITS && in_place_took < WAITS,
        "再試行しない: {atomic_took:?} {in_place_took:?}"
    );
    assert_eq!(c.body(), b"old\n");
    c.assert_clean();
}
