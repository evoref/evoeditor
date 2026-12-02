//! `NativeFs::write_in_place` の実ファイルでの検査 (docs/05 §4.4 の手順 1〜9、09 §3.6 の in-place の項)。

#![cfg(any(windows, target_os = "linux"))]
#![allow(clippy::print_stderr)]

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eve_core::{
    CancelToken, ChunkError, Clock, Encoding, Expect, FileMeta, FileStamp, FileSystem, FsError,
    FsErrorDetail, FsErrorKind, FsPath, InPlaceBackup, JobKind, JobPorts, JobRequest, JobResult,
    Paths, PreservedMap, ReadChunks, SaveMethod, SaveOptions, SaveReport, SaveStrategy, TextFormat,
    Tick, run_job,
};
#[cfg(windows)]
use eve_platform::fs::WinFs as NativeFs;
#[cfg(unix)]
use eve_platform::unix_fs::UnixFs as NativeFs;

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
        let root =
            std::env::temp_dir().join(format!("eve-inplace-{tag}-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let state = root.join("state");
        Env {
            fs: NativeFs::new(&state),
            root,
            state,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn path(&self, name: &str) -> FsPath {
        FsPath::new(self.file(name))
    }

    fn stamp(&self, name: &str) -> FileStamp {
        FileStamp::from_meta(&self.fs.metadata(&self.path(name)).unwrap(), None)
    }

    fn count(&self, dir: &Path) -> usize {
        fn walk(d: &Path) -> usize {
            fs::read_dir(d)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| {
                            if e.path().is_dir() {
                                walk(&e.path())
                            } else {
                                1
                            }
                        })
                        .sum()
                })
                .unwrap_or(0)
        }
        walk(dir)
    }

    fn save(&self, name: &str, data: &[u8]) -> Result<eve_core::SaveReport, eve_core::FsError> {
        let o = SaveOptions::user_file(Expect::Stamp(self.stamp(name)));
        self.save_with(name, data, &o)
    }

    fn save_with(
        &self,
        name: &str,
        data: &[u8],
        o: &SaveOptions,
    ) -> Result<eve_core::SaveReport, eve_core::FsError> {
        self.fs.write_in_place(
            &self.path(name),
            &mut Data::new(data),
            data.len() as u64,
            o,
            &CancelToken::new(),
        )
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Data {
    d: Vec<u8>,
    pos: usize,
}

impl Data {
    fn new(d: &[u8]) -> Data {
        Data {
            d: d.to_vec(),
            pos: 0,
        }
    }
}

impl ReadChunks for Data {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        if self.pos >= self.d.len() {
            return Ok(None);
        }
        let end = (self.pos + 4096).min(self.d.len());
        let c = &self.d[self.pos..end];
        self.pos = end;
        Ok(Some(c))
    }
}

#[test]
fn 長くする_ファイルの_id_と作成物は変わらず_後片付けされる() {
    let e = Env::new("longer");
    fs::write(e.file("a.txt"), b"short").unwrap();
    let before = e.stamp("a.txt");
    let r = e.save("a.txt", "もっと長い内容にする".as_bytes()).unwrap();
    assert_eq!(r.method, SaveMethod::InPlace);
    assert_eq!(
        fs::read(e.file("a.txt")).unwrap(),
        "もっと長い内容にする".as_bytes()
    );
    assert_eq!(
        r.new_stamp.file_id, before.file_id,
        "同じファイルに書くので FileId は変わらない"
    );
    assert_eq!(r.new_stamp, e.stamp("a.txt"));
    assert_eq!(e.count(&e.state), 0, "フラグもバックアップも消える");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn 短くすると書き終えた後に縮める() {
    let e = Env::new("shorter");
    fs::write(e.file("a.txt"), b"0123456789").unwrap();
    e.save("a.txt", b"abc").unwrap();
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"abc");
    // 空にもできる
    e.save("a.txt", b"").unwrap();
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"");
}

#[test]
fn 大きな内容を書く() {
    let e = Env::new("big");
    let orig: Vec<u8> = (0..2 * 1024 * 1024)
        .map(|i| u8::try_from(i % 253).expect("253 未満"))
        .collect();
    fs::write(e.file("a.bin"), &orig).unwrap();
    let new: Vec<u8> = (0..3 * 1024 * 1024)
        .map(|i| u8::try_from(i % 241).expect("241 未満"))
        .collect();
    e.save("a.bin", &new).unwrap();
    assert_eq!(fs::read(e.file("a.bin")).unwrap(), new);
    assert_eq!(e.count(&e.state), 0);
}

#[test]
fn 書込の途中でも事前バックアップは完全で_フラグは_backup_complete() {
    let e = Env::new("during");
    let orig = b"original content".to_vec();
    fs::write(e.file("a.txt"), &orig).unwrap();
    let state = e.state.clone();
    // 本書込の最初のチャンクを渡す時点で、バックアップとフラグを調べる
    struct Peek<'a> {
        state: PathBuf,
        orig: &'a [u8],
        seen: Cell<bool>,
        done: bool,
    }
    impl ReadChunks for Peek<'_> {
        fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
            if self.done {
                return Ok(None);
            }
            self.done = true;
            let baks: Vec<_> = fs::read_dir(self.state.join("backup"))
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .collect();
            assert_eq!(baks.len(), 1, "{baks:?}");
            assert!(
                baks[0].extension().unwrap() == "bak",
                "一時名ではなく最終名"
            );
            assert_eq!(
                fs::read(&baks[0]).unwrap(),
                self.orig,
                "元のバイト列そのもの"
            );
            let flag = fs::read_dir(self.state.join("recovery").join("inflight"))
                .unwrap()
                .flatten()
                .flat_map(|d| fs::read_dir(d.path()).unwrap().flatten())
                .next()
                .unwrap()
                .path();
            let t = fs::read_to_string(flag).unwrap();
            assert!(
                t.contains("method = \"in_place\"") && t.contains("backup_complete = true"),
                "{t}"
            );
            assert!(t.contains("backup_recorded = true"));
            self.seen.set(true);
            Ok(Some(b"new"))
        }
    }
    let mut src = Peek {
        state,
        orig: &orig,
        seen: Cell::new(false),
        done: false,
    };
    let o = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    e.fs.write_in_place(&e.path("a.txt"), &mut src, 3, &o, &CancelToken::new())
        .unwrap();
    assert!(src.seen.get());
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"new");
}

#[test]
fn バックアップなしの承認ではバックアップを作らずフラグは_recorded_false() {
    let e = Env::new("skip");
    fs::write(e.file("a.txt"), b"old").unwrap();
    let mut o = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    o.in_place_backup = InPlaceBackup::SkipConfirmed;
    e.save_with("a.txt", b"new", &o).unwrap();
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"new");
    assert!(!e.state.join("backup").exists(), "バックアップを作らない");
    assert_eq!(e.count(&e.state), 0);
}

#[test]
fn 状態ディレクトリが無いと_backup_failed_で何も書かない() {
    let e = Env::new("nostate");
    fs::write(e.file("a.txt"), b"keep").unwrap();
    let no_state = NativeFs::default();
    let o = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    let err = no_state
        .write_in_place(
            &e.path("a.txt"),
            &mut Data::new(b"new"),
            3,
            &o,
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::BackupFailed);
    assert!(matches!(err.detail, Some(FsErrorDetail::InflightFlag)));
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"keep");
    // 承認の後 (バックアップなし) は警告して書く
    let mut o2 = o;
    o2.in_place_backup = InPlaceBackup::SkipConfirmed;
    let r = no_state
        .write_in_place(
            &e.path("a.txt"),
            &mut Data::new(b"new"),
            3,
            &o2,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(
        r.warnings
            .contains(&eve_core::SaveWarning::InflightFlagNotWritten)
    );
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"new");
}

#[test]
fn 照合の不一致は_conflict_で何も書かず後片付けする() {
    let e = Env::new("conflict");
    fs::write(e.file("a.txt"), b"mine").unwrap();
    let s0 = e.stamp("a.txt");
    std::thread::sleep(std::time::Duration::from_millis(30));
    fs::write(e.file("a.txt"), b"theirs!").unwrap();
    let err = e
        .save_with("a.txt", b"x", &SaveOptions::user_file(Expect::Stamp(s0)))
        .unwrap_err();
    assert!(
        matches!(err.kind, FsErrorKind::Conflict { current: Some(_) }),
        "{err:?}"
    );
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"theirs!");
    assert_eq!(e.count(&e.state), 0);
    // 消えた
    fs::remove_file(e.file("a.txt")).unwrap();
    let err = e
        .save_with("a.txt", b"x", &SaveOptions::user_file(Expect::Stamp(s0)))
        .unwrap_err();
    assert!(matches!(err.kind, FsErrorKind::Conflict { current: None }));
}

#[test]
fn 取消しは書く前の段で見て_元は無傷でバックアップも消える() {
    let e = Env::new("cancel");
    fs::write(e.file("a.txt"), b"orig").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let o = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    let err =
        e.fs.write_in_place(&e.path("a.txt"), &mut Data::new(b"new"), 3, &o, &cancel)
            .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::SourceFailed);
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"orig");
    assert_eq!(e.count(&e.state), 0);
}

#[test]
fn ハードリンクの両方に書いた内容が見える() {
    let e = Env::new("hardlink");
    fs::write(e.file("a.txt"), b"shared").unwrap();
    fs::hard_link(e.file("a.txt"), e.file("b.txt")).unwrap();
    e.save("a.txt", b"updated").unwrap();
    assert_eq!(
        fs::read(e.file("b.txt")).unwrap(),
        b"updated",
        "リンクを維持する (直接上書き)"
    );
}

// Windows の共有モード・ADS・属性
#[cfg(windows)]
#[test]
fn 他のプロセスが書込アクセスで開いていると_busy() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new("busy");
    fs::write(e.file("a.txt"), b"busy").unwrap();
    let s0 = e.stamp("a.txt");
    let _hold = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(1 | 2 | 4)
        .open(e.file("a.txt"))
        .unwrap();
    let t = std::time::Instant::now();
    let err = e
        .save_with("a.txt", b"new", &SaveOptions::user_file(Expect::Stamp(s0)))
        .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::Busy, "{err:?}");
    assert!(
        t.elapsed().as_millis() >= 2000,
        "指数バックオフで再試行する"
    );
    drop(_hold);
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"busy");
    assert_eq!(e.count(&e.state), 0, "フラグを消す");
}

#[test]
fn 元のファイルが無いときは_not_found() {
    let e = Env::new("missing");
    let err = e
        .save_with("nope.txt", b"x", &SaveOptions::user_file(Expect::Any))
        .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::NotFound);
}

// Windows の共有モード・ADS・属性
#[cfg(windows)]
#[test]
fn ads_と_hidden_属性はそのまま残る() {
    let e = Env::new("ads");
    fs::write(e.file("a.txt"), b"old").unwrap();
    let ads = format!("{}:Zone.Identifier", e.file("a.txt").display());
    fs::write(&ads, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    assert!(
        std::process::Command::new("attrib")
            .arg("+H")
            .arg(e.file("a.txt"))
            .status()
            .unwrap()
            .success()
    );
    e.save("a.txt", b"new").unwrap();
    assert_eq!(fs::read(&ads).unwrap(), b"[ZoneTransfer]\r\nZoneId=3\r\n");
    let out = std::process::Command::new("attrib")
        .arg(e.file("a.txt"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains('H'));
}

/// 書込の最中に見えた置換中の状態 (下りていたか、置換中のパス)。
type Seen = std::rc::Rc<Cell<Option<(bool, Vec<String>)>>>;

/// 書込の最中 (チャンクを読むとき) の置換中の計数を記録する供給側。
struct Probe {
    count: eve_core::ReplacingCount,
    seen: Seen,
    done: bool,
}

impl ReadChunks for Probe {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        if self.done {
            return Ok(None);
        }
        self.done = true;
        self.seen
            .set(Some((self.count.is_zero(), self.count.paths())));
        Ok(Some(b"new content"))
    }
}

#[test]
fn 直接上書きの書込の間だけ置換中の計数が上がる() {
    let mut e = Env::new("replacing");
    let count = eve_core::ReplacingCount::default();
    e.fs = NativeFs::new(&e.state).with_replacing(count.clone());
    fs::write(e.file("a.txt"), b"old").unwrap();
    let opts = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    let seen = std::rc::Rc::new(Cell::new(None));
    let mut src = Probe {
        count: count.clone(),
        seen: seen.clone(),
        done: false,
    };
    assert!(count.is_zero());
    e.fs.write_in_place(&e.path("a.txt"), &mut src, 11, &opts, &CancelToken::new())
        .expect("書ける");
    let (was_zero, paths) = seen.take().expect("チャンクを読んだ");
    assert!(!was_zero, "書込の間は上がっている");
    assert_eq!(paths.len(), 1);
    assert!(paths[0].ends_with("a.txt"), "{paths:?}");
    assert!(count.is_zero(), "終われば下りる");
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"new content");
}

/// 終わりまで読むと門を閉じる供給側 (書き出しの後、置換の前に「保存を中止して終了」が確定した形)。
struct ClosingSource {
    count: eve_core::ReplacingCount,
    done: bool,
}

impl ReadChunks for ClosingSource {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        if self.done {
            assert!(self.count.close_if_idle(), "置換の前は上がっていない");
            return Ok(None);
        }
        self.done = true;
        Ok(Some(b"new content"))
    }
}

// spec: 05 §4.1 の「置換中の計数」の門、03 §9.7.1 の (c)
// verifies: FR-107
#[test]
fn 門が閉じた後は_元のファイルを置き換えず_残り物も作らない() {
    // 原子的置換: 一時ファイルに書き終えてから、置換の前に閉じた
    let mut e = Env::new("gate-atomic");
    let count = eve_core::ReplacingCount::default();
    e.fs = NativeFs::new(&e.state).with_replacing(count.clone());
    fs::write(e.file("a.txt"), b"old").unwrap();
    let mut src = ClosingSource {
        count: count.clone(),
        done: false,
    };
    let opts = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
    let err =
        e.fs.write_atomic(&e.path("a.txt"), &mut src, &opts)
            .expect_err("置換しない");
    assert_eq!(err.kind, FsErrorKind::SourceFailed);
    // 直接上書きと、新規ファイル: 始める前に閉じている
    let err =
        e.fs.write_in_place(
            &e.path("a.txt"),
            &mut Probe {
                count: count.clone(),
                seen: std::rc::Rc::new(Cell::new(None)),
                done: false,
            },
            11,
            &SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt"))),
            &CancelToken::new(),
        )
        .expect_err("上書きしない");
    assert_eq!(err.kind, FsErrorKind::SourceFailed);
    let mut src = Probe {
        count,
        seen: std::rc::Rc::new(Cell::new(None)),
        done: false,
    };
    let opts = SaveOptions::user_file(Expect::Absent);
    let err =
        e.fs.write_atomic(&e.path("new.txt"), &mut src, &opts)
            .expect_err("作らない");
    assert_eq!(err.kind, FsErrorKind::SourceFailed);
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"old");
    let left: Vec<_> = fs::read_dir(e.file("a.txt").parent().expect("親"))
        .unwrap()
        .flatten()
        .map(|d| d.file_name())
        .filter(|n| n != "state")
        .collect();
    assert_eq!(left, ["a.txt"], "一時ファイルを残さない");
    assert!(
        e.fs.list_inflight().expect("一覧").is_empty(),
        "保存中フラグを残さない"
    );
}

/// 本物の FS に渡し、本書込の `after` 個目のチャンクを渡した後に取消しを立てる (利用者の `Esc`・「保存を中止して終了」・
/// 終了で、ほかのスレッドが立てる形)。
struct CancelMidWrite {
    inner: NativeFs,
    cancel: CancelToken,
    after: usize,
}

/// `CancelMidWrite` が Port に渡す供給側 (中身は core のエンコーダ)。
struct CancelAfter<'a> {
    inner: &'a mut dyn ReadChunks,
    cancel: &'a CancelToken,
    left: usize,
}

impl ReadChunks for CancelAfter<'_> {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        if self.left == 0 {
            self.cancel.cancel();
        }
        self.left = self.left.saturating_sub(1);
        self.inner.next_chunk()
    }
}

impl FileSystem for CancelMidWrite {
    fn metadata(&self, p: &FsPath) -> Result<FileMeta, FsError> {
        self.inner.metadata(p)
    }
    fn canonicalize(&self, p: &FsPath) -> Result<FsPath, FsError> {
        self.inner.canonicalize(p)
    }
    fn open_read(&self, p: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
        self.inner.open_read(p)
    }
    fn write_atomic(
        &self,
        p: &FsPath,
        data: &mut dyn ReadChunks,
        opts: &SaveOptions,
    ) -> Result<SaveReport, FsError> {
        let mut data = CancelAfter {
            inner: data,
            cancel: &self.cancel,
            left: self.after,
        };
        self.inner.write_atomic(p, &mut data, opts)
    }
    fn write_in_place(
        &self,
        p: &FsPath,
        data: &mut dyn ReadChunks,
        len: u64,
        opts: &SaveOptions,
        cancel: &CancelToken,
    ) -> Result<SaveReport, FsError> {
        let mut data = CancelAfter {
            inner: data,
            cancel: &self.cancel,
            left: self.after,
        };
        self.inner.write_in_place(p, &mut data, len, opts, cancel)
    }
}

struct NoClock;

impl Clock for NoClock {
    fn now(&self) -> Tick {
        Tick(0)
    }
}

struct NoPaths;

impl Paths for NoPaths {
    fn config_dir(&self) -> FsPath {
        FsPath::from("")
    }
    fn state_dir(&self) -> FsPath {
        FsPath::from("")
    }
    fn data_dir(&self) -> FsPath {
        FsPath::from("")
    }
    fn runtime_dir(&self) -> FsPath {
        FsPath::from("")
    }
    fn normalize(&self, raw: &str) -> Result<FsPath, FsError> {
        Ok(FsPath::from(raw))
    }
}

/// core の保存ジョブ (`run_job`) で `text` を `strategy` で書き、本書込の `after` 個目のチャンクの後に取消しを立てる。
fn save_job_cancelled(e: &Env, text: &str, strategy: SaveStrategy, after: usize) -> JobResult {
    let cancel = CancelToken::new();
    let ports = JobPorts {
        stdin: None,
        fs: Arc::new(CancelMidWrite {
            inner: NativeFs::new(&e.state),
            cancel: cancel.clone(),
            after,
        }),
        clock: Arc::new(NoClock),
        paths: Arc::new(NoPaths),
    };
    let req = JobRequest {
        id: eve_view::JobId(1),
        doc: None,
        base: eve_view::Revision(0),
        kind: JobKind::Save {
            path: e.path("a.txt"),
            snapshot: eve_text::Text::from(text).snapshot(),
            encoding: Encoding::Utf8,
            bom: false,
            escape: TextFormat::new_document().save_escape_policy(Encoding::Utf8),
            expected: Expect::Stamp(e.stamp("a.txt")),
            strategy,
            clear_readonly: false,
            create_link_target: false,
            preserved: PreservedMap::default(),
            escape_merge_ok: None,
        },
    };
    let mut out = Vec::new();
    assert!(run_job(req, &ports, &cancel, &mut |r| out.push(r)).is_done());
    assert!(cancel.is_cancelled(), "取消しを立てるところを通った");
    out.pop().expect("終端の結果").body
}

// 直接上書きの本書込の途中の取消しは見ない。見ると、元のファイルが途中まで書き換わった状態で止まる (Issue #729)
// spec: 05 §4.4 手順 6、02 §4.5 の「取消し」、03 §9.3 手順 5'b
// verifies: FR-105, FR-107
#[test]
fn 直接上書きの本書込の途中の取消しでは止まらず_全部書いて成功する() {
    let new = "new: 新しい内容の行\n".repeat(20_000);
    let long = "o".repeat(new.len() * 2);
    let mut failed = Vec::new();
    for backup in [InPlaceBackup::Required, InPlaceBackup::SkipConfirmed] {
        // 書き始めた直後 (最初のチャンクの前)・途中。元より長くなる保存と短くなる保存
        for (after, old) in [
            (
                0, "old
",
            ),
            (
                1, "old
",
            ),
            (
                2, "old
",
            ),
            (2, long.as_str()),
        ] {
            let e = Env::new("cancel-mid");
            fs::write(e.file("a.txt"), old).unwrap();
            let r = save_job_cancelled(&e, &new, SaveStrategy::InPlace { backup }, after);
            let body = fs::read(e.file("a.txt")).unwrap();
            let same = body.iter().zip(new.as_bytes());
            let same = same.take_while(|(a, b)| a == b).count();
            let ok = body == new.as_bytes()
                && e.count(&e.state) == 0
                && matches!(&r, JobResult::Saved { report }
                    if report.method == SaveMethod::InPlace && report.warnings.is_empty());
            if !ok {
                failed.push(format!(
                    "{backup:?}、{after} 個目の後に取消し、元 {} バイト: 先頭の {same} / {} バイトが新しい内容、長さ {}、残り物 {} 個、{r:?}",
                    old.len(),
                    new.len(),
                    body.len(),
                    e.count(&e.state),
                ));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "書きかけ:
{}",
        failed.join(
            "
"
        )
    );
}

// 原子的保存の一時ファイルへの書込は、これまでどおり取消しで止まる (元のファイルは無傷)
// spec: 05 §4.1 手順 2、02 §4.5 の「取消し」
// verifies: FR-105
#[test]
fn 原子的保存の書込の途中の取消しは止まり_元は無傷で何も残らない() {
    let new = "new: 新しい内容の行\n".repeat(20_000);
    let e = Env::new("cancel-atomic");
    fs::write(e.file("a.txt"), "old\n").unwrap();
    let r = save_job_cancelled(&e, &new, SaveStrategy::default(), 1);
    assert!(!matches!(r, JobResult::Saved { .. }), "{r:?}");
    assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"old\n");
    assert_eq!(
        e.count(&e.root),
        1,
        "a.txt だけ (一時ファイルもフラグも無い)"
    );
}

// 使用中の T を開くのを待つ間に届いた取消し: 開けても書き始めない。事前バックアップを作らない `SkipConfirmed` でも見る
// (Issue #729)
// spec: 05 §4.4 の「取消し」(手順 1〜5 で見る)
// verifies: FR-105
#[cfg(windows)]
#[allow(clippy::disallowed_methods)] // 待つ間に、ほかのスレッドから取り消して T を放す
#[test]
fn 使用中で開くのを待つ間の取消しは_開けても書き始めない() {
    use std::os::windows::fs::OpenOptionsExt;
    for backup in [InPlaceBackup::Required, InPlaceBackup::SkipConfirmed] {
        let e = Env::new("cancel-wait");
        fs::write(e.file("a.txt"), b"old").unwrap();
        let mut o = SaveOptions::user_file(Expect::Stamp(e.stamp("a.txt")));
        o.in_place_backup = backup;
        let hold = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(e.file("a.txt"))
            .unwrap();
        let cancel = CancelToken::new();
        let other = {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                cancel.cancel();
                drop(hold);
            })
        };
        let err =
            e.fs.write_in_place(&e.path("a.txt"), &mut Data::new(b"new!"), 4, &o, &cancel)
                .expect_err("書き始めない");
        other.join().unwrap();
        // 取り消した後、T を放す前に開くのをやめれば `Busy` (core は、取り消した保存ならどちらも `Cancelled` に写す)
        assert!(
            matches!(err.kind, FsErrorKind::SourceFailed | FsErrorKind::Busy),
            "{backup:?}: {err:?}"
        );
        assert_eq!(fs::read(e.file("a.txt")).unwrap(), b"old", "{backup:?}");
        assert_eq!(e.count(&e.state), 0, "{backup:?}: フラグとバックアップ");
    }
}
