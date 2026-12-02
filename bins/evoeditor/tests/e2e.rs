//! L5 端末 E2E (docs/09 §3.6): 実バイナリを擬似端末 (portable-pty。Windows は ConPTY、Linux は openpty) で起動し、
//! `vt100` で画面を解釈して検査する。遅く不安定になりやすいので最小限。生バイト列は比較しない (`ConPTY` は出力を再合成するため)。
//! Windows 固有の経路 (コンソールイベント・DLL の探索・UNC・Win32 のクリップボード) は `cfg(windows)`、Unix のシグナルの経路は
//! `cfg(unix)` の試験にする。
//!
//! 主なシナリオ: (1) 起動と終了、(2) 未保存の終了の確認ダイアログ、(3) 制御キーがアプリに届く、
//! (5) 端末の復元、(9) 貼り付けの安全。(7) のパニック注入は feature test-hooks のときだけ走る。

#![cfg(any(windows, target_os = "linux"))]
// 検査の失敗は panic で伝える。
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, MasterPty, PtySize};

#[path = "common/pty.rs"]
mod pty;

static STATE_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// ビルドしたままの exe。`helper_exe` などの、隣のファイルを探す用。
const BUILT: &str = env!("CARGO_BIN_EXE_evoeditor");

/// 検査する exe。環境変数 `EVE_EXE` があればそれ (配布 zip から展開した exe のスモーク、docs/09 §3.6 / §9.2 手順 6)。
fn exe() -> String {
    std::env::var("EVE_EXE").unwrap_or_else(|_| BUILT.to_owned())
}
const COLS: u16 = 100;
const ROWS: u16 = 30;
/// 画面の変化を待つ上限 (失敗として扱う。時間の許容ではない)。
const WAIT: Duration = Duration::from_secs(15);

struct Session {
    child: Box<dyn Child + Send + Sync>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    parser: Arc<Mutex<vt100::Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    // pty を閉じないよう保持する (`close_console` で手放すと CTRL_CLOSE_EVENT が起きる)
    master: Option<Box<dyn MasterPty + Send>>,
    state: PathBuf,
    /// 状態ディレクトリをこのセッションが作ったか (作ったものだけを、成功で終わるときに `Drop` で消す)。
    owns_state: bool,
}

impl Session {
    fn start(args: &[&str]) -> Session {
        Session::start_in(args, None)
    }

    /// `state` を指定すると、その状態ディレクトリで起動する (前の実行が残した退避・フラグを見せる)。
    fn start_in(args: &[&str], state: Option<PathBuf>) -> Session {
        Session::start_with(args, state, &[])
    }

    /// 環境変数を足して起動する (`EVE_TEST_HOOK` など)。
    fn start_with(args: &[&str], state: Option<PathBuf>, envs: &[(&str, &str)]) -> Session {
        // 利用者の状態ディレクトリを汚さない (保存中フラグ・退避はここに書く)
        let owns_state = state.is_none();
        let state = state.unwrap_or_else(|| {
            let dir = std::env::temp_dir().join(format!(
                "evo-e2e-state-{}-{}",
                std::process::id(),
                STATE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            // 前の実行が落ちて片付けなかった同じ名前のディレクトリを拾わない (Windows はプロセス番号を使い回すので、
            // 名前が重なると前の退避が残って「退避は 1 件」などの検査が落ちる)。試験が渡した state には触れない
            let _ = std::fs::remove_dir_all(&dir);
            dir
        });
        // OS の言語に依らず日本語で始める (言語の選択を試すテストは `envs` や引数で上書きする)
        let mut cmd = pty::command(&exe(), args, &state);
        // 開発者の実際の設定 (%APPDATA%) を読まない。設定ディレクトリを指定しない試験は、スワップを切った空に近い設定で動かす
        // (スワップの書込・復旧の提案は負荷で時機が揺れ、無関係の試験を邪魔する)。スワップを試す試験は `E2E_SWAP` を渡す
        // (この変数は製品へは渡さない、試験側の目印)。
        if !envs.iter().any(|(k, _)| *k == "EVE_CONFIG_DIR") {
            let swap = envs.iter().any(|(k, _)| *k == "E2E_SWAP");
            let cfg = state.join("e2e-config");
            std::fs::create_dir_all(&cfg).expect("設定ディレクトリを作れません");
            std::fs::write(
                cfg.join("config.toml"),
                format!(
                    "[file.swap]
enabled = {swap}
"
                ),
            )
            .expect("設定を書けません");
            cmd.env("EVE_CONFIG_DIR", &cfg);
        }
        for (k, v) in envs {
            if *k != "E2E_SWAP" {
                cmd.env(k, v);
            }
        }
        let parser = pty::parser(COLS, ROWS);
        let raw = Arc::new(Mutex::new(Vec::new()));
        let on_chunk = {
            let (parser, raw) = (parser.clone(), raw.clone());
            move |chunk: &[u8]| {
                raw.lock().unwrap().extend_from_slice(chunk);
                parser.lock().unwrap().process(chunk);
            }
        };
        let pty = pty::spawn(cmd, COLS, ROWS, 4096, on_chunk);
        Session {
            child: pty.child,
            writer: pty.writer,
            parser,
            raw,
            master: Some(pty.master),
            state,
            owns_state,
        }
    }

    fn send(&self, bytes: &[u8]) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(bytes).expect("入力を書けません");
        w.flush().expect("flush");
    }

    /// 端末の大きさを変える (`ConPTY` と、画面を解釈する側の両方)。
    ///
    /// 画面を解釈する側のロックを持ったまま、先にその大きさを変えてから pty の大きさを変える (Issue #373)。
    /// pty を先に変えると、子が新しい大きさで描いた出力を、読み取りスレッドが古い大きさのままの解釈側に
    /// 流し得る (vt100 は自動折り返しの無効化に対応しないので、はみ出した文字が折り返して画面が崩れたまま残る)。
    /// 古い大きさの出力が新しい解釈側に入っても、子は大きさが変わると全面を描き直すので上書きされる。
    fn resize(&self, cols: u16, rows: u16) {
        let mut parser = self.parser.lock().unwrap();
        parser.screen_mut().set_size(
            std::num::NonZeroU16::new(rows).expect("rows は 1 以上"),
            std::num::NonZeroU16::new(cols).expect("cols は 1 以上"),
        );
        self.master
            .as_ref()
            .expect("pty がある")
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("リサイズ");
        drop(parser);
    }

    fn screen(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }

    fn row(&self, y: u16) -> String {
        let p = self.parser.lock().unwrap();
        p.screen().rows(0, COLS).nth(y as usize).unwrap_or_default()
    }

    /// 画面が条件を満たすまで待つ。満たさなければ画面を添えて失敗。
    fn wait_for(&self, what: &str, pred: impl Fn(&str) -> bool) {
        let t = Instant::now();
        while t.elapsed() < WAIT {
            if pred(&self.screen()) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("待っても {what} にならない。画面:\n{}", self.screen());
    }

    /// 見えている確認ダイアログに、アクセラレータで答える。読込・復旧の提案など非同期に開いた確認は、開いてから 300 ms の間
    /// 受けない (docs/04 §8.3.1) ので、見えてから置いて送る。
    fn answer(&self, key: &[u8]) {
        thread::sleep(Duration::from_millis(500));
        self.send(key);
    }

    /// プロセスの終了を待つ。終了コードを返す。
    fn wait_exit(&mut self) -> u32 {
        let t = Instant::now();
        while t.elapsed() < WAIT {
            if let Some(st) = self.child.try_wait().expect("try_wait") {
                return st.exit_code();
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("終了しない。画面:\n{}", self.screen());
    }

    /// 疑似コンソールを閉じる (ウィンドウを閉じた状態。プロセスに `CTRL_CLOSE_EVENT` が届く、09 §3.6 (8b))。
    /// 閉じる呼出し (`ClosePseudoConsole`) は版によって子の終了を待ってブロックするので、別スレッドで呼ぶ。
    #[cfg(windows)]
    fn close_console(&mut self) {
        if let Some(m) = self.master.take() {
            #[allow(clippy::disallowed_methods)]
            thread::spawn(move || drop(m));
        }
    }

    /// プロセスにシグナルを送る (`kill -<name>`。外部からの終了要求・端末の切断の再現、09 §3.6 (8))。
    #[cfg(unix)]
    fn signal(&self, name: &str) {
        let pid = self.child.process_id().expect("pid");
        let st = std::process::Command::new("kill")
            .args([&format!("-{name}"), &pid.to_string()])
            .status()
            .expect("kill を起動できません");
        assert!(st.success(), "kill -{name}: {st:?}");
    }

    /// 外から終わらせる (Windows はコンソールを閉じる、Unix は端末の切断 = SIGHUP)。
    fn hang_up(&mut self) {
        #[cfg(windows)]
        self.close_console();
        #[cfg(unix)]
        self.signal("HUP");
    }

    /// 終了を待つ (上限つき)。終了の状態 (シグナルで終わったときはその名前) を返す。終了しなければ `None`。
    #[cfg(unix)]
    fn status_within(&mut self, limit: Duration) -> Option<portable_pty::ExitStatus> {
        let t = Instant::now();
        while t.elapsed() < limit {
            if let Some(st) = self.child.try_wait().expect("try_wait") {
                return Some(st);
            }
            thread::sleep(Duration::from_millis(25));
        }
        None
    }

    /// 終了を待つ (上限つき)。終了しなければ `None`。
    fn exit_within(&mut self, limit: Duration) -> Option<u32> {
        let t = Instant::now();
        while t.elapsed() < limit {
            if let Some(st) = self.child.try_wait().expect("try_wait") {
                return Some(st.exit_code());
            }
            thread::sleep(Duration::from_millis(25));
        }
        None
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().expect("try_wait").is_none()
    }

    /// 出力（生）に `needle` が現れるまで待つ。終了の直後は読み取りスレッドがまだ残りを読んでいることがある。
    fn wait_raw(&self, needle: &str) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if self.raw_text().contains(needle) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn raw_text(&self) -> String {
        String::from_utf8_lossy(&self.raw.lock().unwrap()).into_owned()
    }

    /// 最初の画面 (ステータスバーが出る) まで待つ。
    fn wait_ready(&self) {
        self.wait_for("最初の画面", |s| {
            s.contains("無題-1") || s.contains("Untitled-1")
        });
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        // 自分で作った状態ディレクトリを消す (試験ごとに %TEMP% に残さない)。試験が落ちたとき (panic の巻き戻し) は、
        // 退避・ログを後から見られるよう残す。子が終わってファイルを手放してから消す。前のセッションの状態ディレクトリを
        // 引き継いだセッション (`start_in` に渡した) は消さない (作ったセッションが後で消す)
        if self.owns_state && !thread::panicking() {
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.state);
        }
    }
}

const CTRL_Q: &[u8] = b"\x11";
const CTRL_C: &[u8] = b"\x03";
const CTRL_S: &[u8] = b"\x13";
const CTRL_Z: &[u8] = b"\x1a";

/// 文字を 1 つずつ (バーストにならないよう間隔をあけて) 送る。
fn type_slowly(s: &Session, text: &str) {
    for ch in text.chars() {
        let mut b = [0u8; 4];
        s.send(ch.encode_utf8(&mut b).as_bytes());
        thread::sleep(Duration::from_millis(40));
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("evo-e2e-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

// (1) 起動 → 終了 (未保存の変更なし)。(5) 端末の復元のシーケンスが出力に含まれる
#[test]
fn 起動して最初の画面が出て_ctrl_q_で終了コード_0() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    assert!(s.screen().contains("終了"), "ヒントバー:\n{}", s.screen());
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
}

#[test]
fn 終了すると代替スクリーンを抜けカーソルを表示に戻す() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    thread::sleep(Duration::from_millis(300));
    let raw = s.raw_text();
    assert!(raw.contains("\x1b[?1049h"), "代替スクリーンに入る");
    let leave = raw.rfind("\x1b[?1049l");
    assert!(leave.is_some(), "代替スクリーンを抜ける: {raw:?}");
    let tail = &raw[leave.unwrap()..];
    // 抜けた後にカーソルが非表示のままになっていない
    let hide = raw.rfind("\x1b[?25l");
    let show = raw.rfind("\x1b[?25h");
    assert!(
        show.is_some() && hide.is_none_or(|h| show.unwrap() > h),
        "カーソルを表示に戻す (末尾: {tail:?})"
    );
}

// (2) 未保存で Ctrl+Q → 確認ダイアログが見える。Tab → Enter と d のそれぞれで「破棄」を選べる
#[test]
fn 未保存で_ctrl_q_は確認ダイアログを出し_tab_enter_で破棄できる() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "abc");
    s.wait_for("入力が見える", |t| t.contains("abc"));
    s.send(CTRL_Q);
    s.wait_for("確認ダイアログ", |t| {
        t.contains("[S]") && t.contains("[D]")
    });
    assert!(s.running(), "ダイアログが出ている間は終了しない");
    s.send(b"\t");
    thread::sleep(Duration::from_millis(150));
    s.send(b"\r");
    assert_eq!(s.wait_exit(), 0);
}

#[test]
fn 未保存で_ctrl_q_の確認は_d_で破棄できる() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "abc");
    s.send(CTRL_Q);
    s.wait_for("確認ダイアログ", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-FR-609-1
#[test]
fn 確認ダイアログは_esc_でキャンセルして編集に戻る() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "abc");
    s.send(CTRL_Q);
    s.wait_for("確認ダイアログ", |t| t.contains("[D]"));
    s.send(b"\x1b");
    s.wait_for("ダイアログが閉じる", |t| !t.contains("[D]"));
    assert!(s.running());
    assert!(s.screen().contains("abc"));
    s.send(CTRL_Q);
    s.wait_for("再び確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// (3) raw モードで端末の制御キーがアプリに届く
// verifies: AC-FR-609-1
#[test]
fn ctrl_c_はプロセスを殺さず_ctrl_z_は_undo_として届く() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    s.send(CTRL_C);
    thread::sleep(Duration::from_millis(500));
    assert!(s.running(), "Ctrl+C でプロセスが死なない");
    type_slowly(&s, "ab");
    s.wait_for("入力が見える", |t| t.contains("ab"));
    s.send(CTRL_Z);
    s.wait_for("Undo で消える", |t| !t.contains("ab"));
    assert!(s.running());
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-FR-609-1
#[test]
fn ctrl_s_はコマンドとして届き_無題なら名前の入力が出る() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "x");
    s.send(CTRL_S);
    // 無題の保存は名前を尋ねる (入力プロンプトのヒントは overlay 文脈: Esc が出る)
    s.wait_for("プロンプト", |t| t.contains("Esc"));
    assert!(
        !s.screen().contains("^Q"),
        "overlay 文脈のヒント:\n{}",
        s.screen()
    );
    s.send(b"\x1b");
    s.wait_for("プロンプトが閉じる", |t| {
        t.contains("^Q") || t.contains("Ctrl+Q")
    });
    s.send(CTRL_Q);
    s.wait_for("確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// ファイル引数で開く (日本語の内容とファイル名)
#[test]
fn 日本語のファイルを引数で開いて表示する() {
    let dir = temp_dir("open");
    let path = dir.join("日本語.txt");
    std::fs::write(&path, "こんにちは\nsecond\n").unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    s.wait_for("本文", |t| {
        t.contains("こんにちは") && t.contains("second")
    });
    assert!(s.screen().contains("日本語.txt"), "{}", s.screen());
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0, "変更なしなら確認なしで終了");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "こんにちは\nsecond\n"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// 複数のファイル引数と `+行`: すべてバッファになり、最初のものを表示して指定の行へ移る (07 §18.2)
#[test]
fn 複数のファイルと_行指定で開く() {
    let dir = temp_dir("multi");
    let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
    std::fs::write(
        &a,
        "a1
a2
a3
",
    )
    .unwrap();
    std::fs::write(
        &b,
        "b1
b2
b3
",
    )
    .unwrap();
    let mut s = Session::start(&["+2", a.to_str().unwrap(), b.to_str().unwrap()]);
    s.wait_for("最初のファイルの 2 行目", |t| {
        t.contains("a1") && t.contains("a.txt (1/2)") && t.contains("行 2, 桁 1")
    });
    // Ctrl+PageDown で次のバッファへ
    s.send(b"[6;5~");
    s.wait_for("2 つ目のバッファ", |t| {
        t.contains("b1") && t.contains("b.txt (2/2)")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0, "変更なしなら確認なしで終了");
    let _ = std::fs::remove_dir_all(dir);
}

const CTRL_P: &[u8] = b"\x10";

/// コマンドパレットを開いて `query` で探し、先頭の候補を実行する。
fn run_from_palette(s: &Session, query: &str) {
    // 直前の入力と続けて届くと貼り付けとして扱われるので、間を空ける (ヒントバーにも「コマンド」があるので、入力欄の案内で待つ)
    thread::sleep(Duration::from_millis(300));
    s.send(CTRL_P);
    s.wait_for("パレット", |t| t.contains("コマンドを入力"));
    type_slowly(s, query);
    s.wait_for("候補", |t| t.contains(query));
    thread::sleep(Duration::from_millis(300));
    s.send(b"\r");
}

/// コミットメッセージのひな形 (1 行目は空。`#` の行は、読込が済んだことを画面で確かめるための本文)。
const COMMIT_TEMPLATE: &[u8] = b"\n# message\n";

/// [`COMMIT_TEMPLATE`] の読込が済むまで待つ。
///
/// ファイル名は読込の前からタブに出る。読込中の文書は編集できず、その間に打った文字は捨てられるので、
/// 本文が見えるまで待ってから打つ。
fn wait_commit_loaded(s: &Session) {
    s.wait_for("本文", |t| {
        t.contains("COMMIT_EDITMSG") && t.contains("# message")
    });
}

// 失敗として終了 (`app.quit_with_error`、07 §18.4): 未保存の確認の後、保存せずに終了コード 4 で終わる
#[test]
fn 失敗として終了はパレットから実行して終了コード_4() {
    let dir = temp_dir("quit_error");
    let path = dir.join("COMMIT_EDITMSG");
    std::fs::write(&path, COMMIT_TEMPLATE).unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    wait_commit_loaded(&s);
    type_slowly(&s, "wip");
    s.wait_for("編集した", |t| t.contains("[+]"));
    run_from_palette(&s, "app.quit_with_error");
    s.wait_for("未保存の確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 4);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        COMMIT_TEMPLATE,
        "保存していない"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// 保存して終了 (`app.save_and_quit`、07 §18.6): 1 操作で保存して終了コード 0 で終わる
#[test]
fn 保存して終了はパレットから実行して保存し終了コード_0() {
    let dir = temp_dir("save_quit");
    let path = dir.join("COMMIT_EDITMSG");
    std::fs::write(&path, COMMIT_TEMPLATE).unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    wait_commit_loaded(&s);
    type_slowly(&s, "fix");
    s.wait_for("編集した", |t| t.contains("[+]"));
    run_from_palette(&s, "app.save_and_quit");
    assert_eq!(s.wait_exit(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), b"fix\n# message\n");
    let _ = std::fs::remove_dir_all(dir);
}

// (1) 起動 → 文字入力 → Ctrl+S → Ctrl+Q、ファイルの内容が一致する (無題は名前を尋ねる)
#[test]
fn 入力して保存して終了するとファイルの内容が一致する() {
    let dir = temp_dir("save");
    let path = dir.join("saved.txt");
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "hello");
    s.send(CTRL_S);
    s.wait_for("名前の入力", |t| t.contains("Esc"));
    s.send(path.to_str().unwrap().as_bytes());
    thread::sleep(Duration::from_millis(300));
    s.send(b"\r");
    s.wait_for("保存した", |t| {
        t.contains("saved.txt") && !t.contains("[+]")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0, "保存済みなので確認なしで終了する");
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    let _ = std::fs::remove_dir_all(dir);
}

// 設定ディレクトリが無い環境でも起動・編集・保存・終了ができ、設定ディレクトリは作られない (FR-702 AC-1、07 §4)
// verifies: AC-FR-702-1
#[test]
fn 設定ディレクトリが無くても使え_設定ディレクトリは作られない() {
    let dir = temp_dir("nocfg");
    let missing = dir.join("no-such-config-dir");
    let path = dir.join("saved.txt");
    let mut s = Session::start_with(&[], None, &[("EVE_CONFIG_DIR", missing.to_str().unwrap())]);
    s.wait_ready();
    type_slowly(&s, "hello");
    s.send(CTRL_S);
    s.wait_for("名前の入力", |t| t.contains("Esc"));
    s.send(path.to_str().unwrap().as_bytes());
    thread::sleep(Duration::from_millis(300));
    s.send(b"\r");
    s.wait_for("保存した", |t| {
        t.contains("saved.txt") && !t.contains("[+]")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert!(!missing.exists(), "設定ディレクトリは作らない");
    let _ = std::fs::remove_dir_all(dir);
}

// ファイル由来の文字列の無害化 (07 §4.3、NFR-503): 設定ファイルのキーと値の ESC・OSC・CSI・C1 は、ログの行にも生のまま残らない
// verifies: NFR-503
#[test]
fn 設定のキーと値の制御文字はログに残らない() {
    let cfg = temp_dir("cfg-ctl");
    std::fs::create_dir_all(cfg.join("locales")).unwrap();
    std::fs::write(
        cfg.join("config.toml"),
        r#"[editor]
"x\u001B[2J\u009Bq" = 1
[file]
default_encoding = "a\u001B]0;t\u0007"
"#,
    )
    .unwrap();
    std::fs::write(
        cfg.join("locales").join("ja.toml"),
        r#"["k\u001B[31m"]
v = "x"
"#,
    )
    .unwrap();
    let mut s = Session::start_with(&[], None, &[("EVE_CONFIG_DIR", cfg.to_str().unwrap())]);
    s.wait_ready();
    s.wait_for("言語ファイルの問題", |t| {
        t.contains("設定の問題 (locales/ja.toml")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let text =
        std::fs::read_to_string(s.state.join("log").join("evoeditor.log")).unwrap_or_default();
    assert!(text.contains("<U+001B>"), "{text}");
    assert!(
        !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r'),
        "{text:?}"
    );
    let _ = std::fs::remove_dir_all(&s.state);
    let _ = std::fs::remove_dir_all(&cfg);
}

// ユーザーの言語ファイル (07 §17.4): 重ねた文言が画面に出て、見つからない言語 (`--locale`) の診断もメッセージ行に出る
// verifies: AC-NFR-603-9
#[test]
fn 言語ファイルの文言が画面に出て_見つからない言語は画面で知らせる() {
    let dir = temp_dir("user-locale");
    let cfg = dir.join("cfg");
    std::fs::create_dir_all(cfg.join("locales")).unwrap();
    std::fs::write(
        cfg.join("locales").join("ja.toml"),
        "[hint.app]
quit = \"おわり\"
",
    )
    .unwrap();
    let mut s = Session::start_with(
        &["--locale", "xx"],
        None,
        &[("EVE_CONFIG_DIR", cfg.to_str().unwrap())],
    );
    s.wait_ready();
    s.wait_for("重ねた文言と見つからない言語の診断", |t| {
        t.contains("おわり") && t.contains("言語 xx の言語ファイルがありません")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let _ = std::fs::remove_dir_all(&s.state);
    let _ = std::fs::remove_dir_all(dir);
}

/// 状態ディレクトリのログ (`log/evoeditor.log`)。退避の試験が落ちたときに、退避の段の時間 (遅いときだけ書く) を見るため
/// (Issue #342)。
fn state_log(s: &Session) -> String {
    std::fs::read_to_string(s.state.join("log").join("evoeditor.log"))
        .unwrap_or_else(|_| "(ログなし)".to_owned())
}

/// 時間の判定を基準機の手動実行で行う明示の指定 (`EVE_PERF_STRICT`) があるか (docs/09 §3.6 の「時間の判定」)。
fn perf_strict() -> bool {
    std::env::var_os("EVE_PERF_STRICT").is_some()
}

/// 緊急退避の区間の時間を記録する (docs/09 §3.6 の「時間の判定」)。CI では stderr に出すだけで合否にしない (共有ランナーの
/// 時間はノイズが大きい)。`EVE_PERF_STRICT` があるときだけ、02 §11.2.1 の予算 `budget` の内であることを判定する。
/// 製品が `evoeditor.log` に書いた退避の段の時間 (「退避」を含む行) も添える。
///
/// `took` は外から測った区間の幅: 届いた時刻は送る操作 (補助プロセス・`kill`) の前と後の間のどこかなので、送った後から測った
/// 値 (短め) から、送る前から測った値 (長め) まで。判定は短めの値で行う (送る操作の遅れを製品の時間に数えない)。
fn record_rescue_time(
    s: &Session,
    scenario: &str,
    span: &str,
    took: std::ops::RangeInclusive<Duration>,
    budget: Duration,
) {
    let (short, long) = (*took.start(), *took.end());
    let log = state_log(s);
    eprintln!("[時間の記録] {scenario}: {span} {short:?} 〜 {long:?} (予算 {budget:?})");
    for line in log.lines().filter(|l| l.contains("退避")) {
        eprintln!("[時間の記録]   {line}");
    }
    if perf_strict() {
        assert!(
            short <= budget,
            "{scenario}: {span} {short:?} が予算 {budget:?} を超えた\n--- log\n{log}"
        );
    }
}

/// 退避の試験が落ちたときの材料 (Issue #342): 閉じてから子が終わるまでの経過時間、退避ディレクトリのファイルの一覧と大きさ、
/// `evoeditor.log` の中身。外から終わらされた (猶予切れ)・予算切れ・書込の失敗を、後から見分ける。
#[cfg(any(windows, feature = "test-hooks"))]
fn rescue_report(s: &Session, exited_after: Option<Duration>) -> String {
    let mut out = format!(
        "--- 閉じてから終わるまで: {}\n--- 退避ディレクトリ\n",
        exited_after.map_or_else(|| "(終わらなかった)".to_owned(), |d| format!("{d:?}"))
    );
    let recovery = s.state.join("recovery");
    match std::fs::read_dir(&recovery) {
        Err(e) => out.push_str(&format!("({}: {e})\n", recovery.display())),
        Ok(rd) => {
            for d in rd.flatten() {
                out.push_str(&format!("{}/\n", d.file_name().to_string_lossy()));
                for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                    let len = f
                        .metadata()
                        .map_or_else(|e| e.to_string(), |m| format!("{} B", m.len()));
                    out.push_str(&format!("  {} ({len})\n", f.file_name().to_string_lossy()));
                }
            }
        }
    }
    out.push_str("--- log\n");
    out.push_str(&state_log(s));
    out
}

// (8b ii) コンソールを閉じる (CTRL_CLOSE): 未保存の内容を退避して終了する。退避は受信スレッドがメインを待たずに書く
// verifies: AC-FR-107-2
// verifies: AC-NFR-302-2
#[cfg(windows)]
#[test]
fn コンソールを閉じると未保存の内容を退避して終了する() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let recovery = s.state.join("recovery");
    let closed = Instant::now();
    s.close_console();
    let code = s.exit_within(Duration::from_secs(10));
    let exited_after = code.map(|_| closed.elapsed());
    assert!(
        code.is_some(),
        "コンソールを閉じたら終了する (CTRL_CLOSE は約 5 秒で強制終了される)\n{}",
        rescue_report(&s, exited_after)
    );
    if let Some(took) = exited_after {
        record_rescue_time(
            &s,
            "CTRL_CLOSE",
            "閉じてから終了まで",
            took..=took,
            Duration::from_millis(4500),
        );
    }
    // 退避ディレクトリ: <UTC timestamp>-<pid>/ に本文と manifest
    let dirs: Vec<_> = std::fs::read_dir(&recovery)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().contains('Z'))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        dirs.len(),
        1,
        "退避は 1 件: {dirs:?} ({recovery:?})\n{}",
        rescue_report(&s, exited_after)
    );
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        manifest.contains("reason = \"console_close\""),
        "{manifest}"
    );
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n{}",
        rescue_report(&s, exited_after)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1, "{}", rescue_report(&s, exited_after));
    assert_eq!(
        std::fs::read_to_string(body[0].path()).unwrap(),
        "unsaved text"
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// 起動時に、前の異常終了が残した退避の場所を案内する (msg.recovery.found、02 §11.2.1 の復旧 v0.1)
#[test]
fn 退避が残っていると起動時に場所を案内する() {
    let mut s1 = Session::start(&[]);
    s1.wait_ready();
    type_slowly(&s1, "lost work");
    s1.wait_for("入力が見える", |t| t.contains("lost work"));
    let state = s1.state.clone();
    s1.hang_up();
    assert!(s1.exit_within(Duration::from_secs(10)).is_some());
    // 同じ状態ディレクトリで再び起動する
    let mut s2 = Session::start_in(&[], Some(state.clone()));
    // 本文は長いパスの手前で省略される (04 §8.9: 対処 (hint) を残し、本文の詳細から縮める。履歴 UI は v0.2)。案内が出ること自体を確かめる
    s2.wait_for("退避の案内", |t| {
        t.contains("異常終了の時に") && t.contains("そのフォルダを削除してください")
    });
    s2.send(CTRL_Q);
    assert_eq!(s2.wait_exit(), 0);
    let _ = std::fs::remove_dir_all(&state);
}

// 保存すると保存中フラグを書いて消す (05 §4.6): 状態ディレクトリにフラグが残らない
#[test]
fn 保存の後に保存中フラグが残らない() {
    let dir = temp_dir("flag");
    let path = dir.join("f.txt");
    std::fs::write(&path, "abc").unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    s.wait_for("本文", |t| t.contains("abc"));
    type_slowly(&s, "x");
    s.send(CTRL_S);
    s.wait_for("保存した", |t| !t.contains("[+]"));
    let inflight = s.state.join("recovery").join("inflight");
    let leftovers: Vec<_> = std::fs::read_dir(&inflight)
        .map(|rd| {
            rd.flatten()
                .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
                .collect()
        })
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let _ = std::fs::remove_dir_all(&s.state);
    let _ = std::fs::remove_dir_all(dir);
}

// 配布 exe のスモーク S3 に相当: 日本語のファイルを開く → 1 文字入力 → Ctrl+S → Ctrl+Q、バイト列が期待どおり
#[test]
fn 日本語のファイルを開いて編集して保存する() {
    let dir = temp_dir("save-jp");
    let path = dir.join("日本語.txt");
    std::fs::write(
        &path,
        "こんにちは
",
    )
    .unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    s.wait_for("本文", |t| t.contains("こんにちは"));
    type_slowly(&s, "x");
    s.wait_for("変更あり", |t| t.contains("[+]"));
    s.send(CTRL_S);
    s.wait_for("保存した", |t| !t.contains("[+]"));
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        "xこんにちは
"
        .as_bytes()
    );
    // 一時ファイル・退避名が残らない
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["日本語.txt"], "{names:?}");
    let _ = std::fs::remove_dir_all(dir);
}

// 文字コード: Shift_JIS のファイルを判定して開く。`--encoding` の指定と、名前の誤り
#[test]
fn shift_jis_のファイルを開いて文字コードを表示する() {
    let dir = temp_dir("sjis");
    let path = dir.join("sjis.txt");
    let text = "日本語のテキストエディタです。これは文章の見本で、文字コードの判定に使います。
";
    let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(text);
    std::fs::write(&path, &bytes).unwrap();
    let mut s = Session::start(&[path.to_str().unwrap()]);
    s.wait_for("本文と文字コード", |t| {
        t.contains("日本語のテキストエディタです") && t.contains("Shift_JIS")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes.as_ref(),
        "開いて閉じただけではバイトが変わらない"
    );
    // 指定して開く (UTF-8 と指定すると不正バイトを含む読み取り専用)
    let mut s = Session::start(&["--encoding", "utf-8", path.to_str().unwrap()]);
    // 不正バイトが多いので確認が出る (03 §8.3): 読み取り専用で開く
    s.wait_for("不正バイトの確認", |t| {
        t.contains("不正なバイトが多いファイル")
    });
    s.answer(b"r");
    s.wait_for("UTF-8 と読み取り専用", |t| {
        t.contains("UTF-8") && t.contains("RO")
    });
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// 保持方式 (03 §8.6 E2、§8.7.1。01 NFR-303 AC-5): 再符号化で別のバイト列になる文字 (区分 B) を 1 行目に持つ `bytes` を、
/// `encoding` を指定して開き、2 行目の行頭に 1 文字入力して保存・終了する。確認は出ず (出れば保存が済まず `[+]` が残る)、
/// ファイルは「元のバイト列 + 入力した 1 文字」になる。
fn 区分_b_を含むファイルの別の行に入力して保存する(
    name: &str,
    encoding: &str,
    label: &str,
    line1: &[u8],
    line2: &[u8],
    typed: (&str, &[u8]),
    shown: &str,
) {
    let dir = temp_dir(name);
    let path = dir.join("preserve.txt");
    let orig = [line1, b"\n", line2, b"\n"].concat();
    std::fs::write(&path, &orig).unwrap();
    let mut s = Session::start(&["--encoding", encoding, "+2", path.to_str().unwrap()]);
    // 読込が済んで (2 行目が見え、その行頭にカーソルがある) から打つ。待たずに打つと読込中の入力は捨てられる
    s.wait_for("本文と文字コードと 2 行目への移動", |t| {
        t.contains(shown) && t.contains(label) && t.contains("行 2, 桁 1")
    });
    type_slowly(&s, typed.0);
    s.wait_for("変更あり", |t| t.contains("[+]"));
    s.send(CTRL_S);
    s.wait_for("保存した (確認は出ない)", |t| !t.contains("[+]"));
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0, "保存済みなので確認なしで終了する");
    let want = [line1, b"\n", typed.1, line2, b"\n"].concat();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        want,
        "編集していない範囲は元のバイト列のまま"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// verifies: AC-NFR-303-5
#[test]
fn shift_jis_の区分_b_の文字を含むファイルは別の行に入力して保存しても元のバイト列のまま() {
    // 1 行目: 区分B: ￢ (IBM 拡張の重複符号化 0xFA54。再符号化すると 0x81CA になる) です。
    let line1 = [
        encoding_rs::SHIFT_JIS.encode("区分B: ").0.as_ref(),
        b"\xFA\x54",
        encoding_rs::SHIFT_JIS.encode("です。").0.as_ref(),
    ]
    .concat();
    let line2 = encoding_rs::SHIFT_JIS.encode("編集する行").0.into_owned();
    区分_b_を含むファイルの別の行に入力して保存する(
        "preserve-sjis",
        "shift_jis",
        "Shift_JIS",
        &line1,
        &line2,
        ("x", b"x"),
        "区分B: ￢です。",
    );
}

// 01 §5.5 の NFR-303 AC-5。EUC-JP の補助漢字は、v0.3 までは表現不能で保存が止まった (FR-112 AC-4 (b))
// verifies: AC-NFR-303-5
#[test]
fn euc_jp_の補助漢字を含むファイルは別の行に入力して保存しても元のバイト列のまま() {
    // 1 行目: 補助漢字: 丂 (JIS X 0212 の 0x8FB0A1。符号化できない)
    let line1 = [
        encoding_rs::EUC_JP.encode("補助漢字: ").0.as_ref(),
        b"\x8F\xB0\xA1",
    ]
    .concat();
    let line2 = encoding_rs::EUC_JP.encode("編集する行").0.into_owned();
    区分_b_を含むファイルの別の行に入力して保存する(
        "preserve-euc",
        "euc-jp",
        "EUC-JP",
        &line1,
        &line2,
        ("x", b"x"),
        "補助漢字: 丂",
    );
}

/// 不正バイトを含む `Shift_JIS` のファイル (v0.4 の M23。01 NFR-304 AC-4 / AC-5): 1 行目に単独の 0xA0 (不正バイト)、2 行目が
/// 編集する行。不正バイトの比率の確認 (1% 超) を出さないよう、後ろに ASCII の詰め物を置く。
fn 不正バイトを含む_shift_jis_のファイル(line1_tail: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let line1 = [
        encoding_rs::SHIFT_JIS.encode("日本語の行").0.as_ref(),
        line1_tail,
    ]
    .concat();
    let line2 = encoding_rs::SHIFT_JIS.encode("編集する行").0.into_owned();
    let pad = "0123456789".repeat(40);
    (
        line1.clone(),
        [&line1[..], b"\n", &line2, b"\n", pad.as_bytes(), b"\n"].concat(),
    )
}

// 01 §5.5 の NFR-304 AC-4。読み取り専用で開く → 編集を拒否する案内 → パレットで「編集を許可」→ 確認で [A] → 別の行に
// 入力 → 保存 → 終了。ファイルは「元のバイト列 + 入力分」になる (不正バイト 0xA0 はそのまま残る)
// verifies: AC-NFR-304-4
#[test]
fn 不正バイトを含むファイルは_編集を許可して別の行に入力して保存すると元のバイト列のまま() {
    let dir = temp_dir("invalid-bytes-edit");
    let path = dir.join("invalid.txt");
    let (_, orig) = 不正バイトを含む_shift_jis_のファイル(b"\xA0");
    std::fs::write(&path, &orig).unwrap();
    let mut s = Session::start(&["--encoding", "shift_jis", "+2", path.to_str().unwrap()]);
    // 読込が済んで (2 行目が見え、不正バイトが <0xA0> で見え、読み取り専用で、その行頭にカーソルがある) から打つ
    s.wait_for("本文と読み取り専用と 2 行目への移動", |t| {
        t.contains("編集する行")
            && t.contains("<0xA0>")
            && t.contains("RO")
            && t.contains("行 2, 桁 1")
    });
    // 読み取り専用では入力できず、案内が出る
    type_slowly(&s, "x");
    s.wait_for("編集の拒否の案内", |t| {
        t.contains("確認の後に編集できます")
    });
    assert!(!s.screen().contains("[+]"), "入力されない:\n{}", s.screen());
    // パレットで「読み取り専用の切替」→ 確認 → [A] 編集を許可
    run_from_palette(&s, "file.toggle_read_only");
    s.wait_for("編集を許可の確認", |t| {
        t.contains("不正なバイトを含む文書の編集") && t.contains("[A]")
    });
    s.send(b"a");
    s.wait_for("編集を許可した", |t| {
        t.contains("編集を許可しました")
    });
    // 別の行 (2 行目の行頭) に入力して保存する。つながらないので確認は出ない
    type_slowly(&s, "x");
    s.wait_for("変更あり", |t| t.contains("[+]"));
    s.send(CTRL_S);
    s.wait_for("保存した (確認は出ない)", |t| !t.contains("[+]"));
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0, "保存済みなので確認なしで終了する");
    let (line1, _) = 不正バイトを含む_shift_jis_のファイル(b"\xA0");
    let split = line1.len() + 1;
    let want = [&orig[..split], b"x", &orig[split..]].concat();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        want,
        "不正バイトは元のバイトのまま、入力した 1 文字だけが増える"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// 01 §5.5 の NFR-304 AC-5。Shift_JIS の 0x81 (行末の不正バイト) の直後に `@` を入れて保存すると、0x81 0x40 が別の文字
// (U+3000) になるので、ファイルに書く前の確認が出る。Esc (キャンセル) ではファイルは変わらない
// verifies: AC-NFR-304-5
#[test]
fn 不正バイトが隣とつながる保存は確認が出て_キャンセルすると何も書かない() {
    let dir = temp_dir("invalid-bytes-merge");
    let path = dir.join("merge.txt");
    let (_, orig) = 不正バイトを含む_shift_jis_のファイル(b"\x81");
    std::fs::write(&path, &orig).unwrap();
    let mut s = Session::start(&["--encoding", "shift_jis", "+1:7", path.to_str().unwrap()]);
    s.wait_for(
        "本文と読み取り専用と <0x81> の直後への移動",
        |t| {
            t.contains("編集する行")
                && t.contains("<0x81>")
                && t.contains("RO")
                && t.contains("行 1, 桁 7")
        },
    );
    run_from_palette(&s, "file.toggle_read_only");
    s.wait_for("編集を許可の確認", |t| {
        t.contains("不正なバイトを含む文書の編集") && t.contains("[A]")
    });
    s.send(b"a");
    s.wait_for("編集を許可した", |t| {
        t.contains("編集を許可しました")
    });
    // 1 行目の末尾 (<0x81> の直後) に `@` を入れて保存する
    s.send(b"\x1b[F");
    thread::sleep(Duration::from_millis(300));
    type_slowly(&s, "@");
    s.wait_for("変更あり", |t| t.contains("[+]"));
    s.send(CTRL_S);
    s.wait_for("つながりの確認", |t| {
        t.contains("開き直すと文字が変わる箇所") && t.contains("[S]")
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        orig,
        "確認の間は何も書かない"
    );
    // Esc でキャンセル: 保存せず、ファイルは変わらない
    s.send(b"\x1b");
    s.wait_for("保存しなかった", |t| {
        t.contains("保存しませんでした")
    });
    assert!(s.screen().contains("[+]"), "未保存のまま:\n{}", s.screen());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        orig,
        "キャンセルでは書かない"
    );
    // 確認の後の終了: 未保存の確認で破棄する
    s.send(CTRL_Q);
    s.wait_for("未保存の確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), orig);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 未知の文字コードの指定は使い方の誤り() {
    let out = std::process::Command::new(exe())
        .args(["--encoding", "latin1", "x.txt"])
        .output()
        .expect("起動");
    assert_eq!(out.status.code(), Some(2));
}

// (9) 貼り付けの安全: 本文の Ctrl+S (0x13) はコマンドにならず、文字として入る
// verifies: AC-FR-206-2
#[test]
fn 貼り付けの本文の制御文字はコマンドとして実行されない() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    // Windows: 1 回の書込 (個別キーのバースト。04 §6.6 のバースト検出で貼り付けになる) で送る。0x13 を含む。
    // Unix: ブラケットペースト (`CSI 200~` 〜 `CSI 201~`) の本文に 0x13 を入れる
    let mut body = Vec::new();
    #[cfg(unix)]
    body.extend_from_slice(b"[200~");
    body.extend_from_slice(b"head-");
    body.push(0x13);
    body.extend_from_slice(b"-middle-text-that-makes-a-long-burst-");
    body.extend_from_slice(b"\x1b[201~");
    body.extend_from_slice(b"-tail");
    s.send(&body);
    s.wait_for("本文が入る", |t| {
        t.contains("head-") && t.contains("-tail")
    });
    // 保存の入力プロンプトは出ない (Ctrl+S がコマンドにならなかった)。ヒントバーは normal 文脈のまま
    let hint = s.row(ROWS - 1);
    assert!(
        hint.contains("^Q") || hint.contains("Ctrl+Q"),
        "overlay になっていない: {hint:?}"
    );
    assert!(s.running());
    s.send(CTRL_Q);
    s.wait_for("確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// 配布 exe のスモーク S2: --version (pty 不要)
#[test]
fn version_は版を出して終了コード_0() {
    let out = std::process::Command::new(exe())
        .arg("--version")
        .output()
        .expect("起動");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.trim() == format!("evoeditor {}", env!("CARGO_PKG_VERSION")),
        "{text:?}"
    );
}

#[test]
fn 使い方の誤りは終了コード_2() {
    let out = std::process::Command::new(exe())
        .arg("--nope")
        .output()
        .expect("起動");
    assert_eq!(out.status.code(), Some(2));
}

// (7) internal.debug_panic (test-hooks): パニック → 端末復元 + 退避 + クラッシュログ。stderr は 04 §15.2 の順。
// 実行: cargo test -p evoeditor --features test-hooks --test e2e
// verifies: AC-NFR-302-1
// verifies: AC-NFR-504-1
#[cfg(feature = "test-hooks")]
#[test]
fn パニックすると端末を戻し_未保存の内容を退避してクラッシュログを残す() {
    let mut s = Session::start_with(&[], None, &[("EVE_TEST_HOOK", "panic_command")]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    s.send(b"[24~"); // F12 = internal.debug_panic
    assert_eq!(s.wait_exit(), 70, "パニックの終了コード");
    s.wait_raw("問題を報告するときは");
    let raw = s.raw_text();
    let pos = |needle: &str| {
        raw.find(needle)
            .unwrap_or_else(|| panic!("{needle} が無い: {raw}"))
    };
    let leave = pos("[?1049l");
    let header = pos("予期しないエラーのため");
    let saved = pos("保存されていない変更を退避しました");
    let next = pos("次に evoeditor を起動したときに");
    let crash = pos("クラッシュログ:");
    let report = pos("問題を報告するときは");
    assert!(
        leave < header && header < saved && saved < next && next < crash && crash < report,
        "端末の復元 → header → 退避 → next → crash_log → report の順: {raw}"
    );
    // 退避: 本文がそのまま、manifest が panic
    let recovery = s.state.join("recovery");
    let dirs: Vec<_> = std::fs::read_dir(&recovery)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains('Z'))
        .map(|e| e.path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(manifest.contains("reason = \"panic\""), "{manifest}");
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n--- log\n{}",
        state_log(&s)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1);
    assert_eq!(
        std::fs::read_to_string(body[0].path()).unwrap(),
        "unsaved text"
    );
    // クラッシュログ: パニックの場所はあるが、文書の内容は含まない (`evoeditor.log` は数えない。退避が遅いと段の記録を書く)
    let logs: Vec<_> = std::fs::read_dir(s.state.join("log"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("crash-"))
        .collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    let log = std::fs::read_to_string(logs[0].path()).unwrap();
    assert!(
        log.contains("internal.debug_panic") && !log.contains("unsaved text"),
        "{log}"
    );
    // 端末に出した案内にも本文は含まない (退避の場所だけを示す)
    assert!(!raw.contains("unsaved text"), "{raw}");
    let _ = std::fs::remove_dir_all(&s.state);
}

/// 補助プロセス `eve-test-helpers` の場所 (evoeditor と同じ出力ディレクトリ)。無ければ cargo で作る。Windows だけ。
#[cfg(windows)]
fn helper_exe() -> PathBuf {
    let dir = std::path::Path::new(BUILT).parent().unwrap().to_path_buf();
    let exe = dir.join("eve-test-helpers.exe");
    if !exe.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let ok = std::process::Command::new(cargo)
            .args(["build", "-p", "eve-test-helpers"])
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok && exe.exists(), "eve-test-helpers を作れません");
    }
    exe
}

/// 疑似コンソールの evoeditor に Ctrl+Break を送り (Ctrl+C は raw モードでは conhost が配らず入力になるので、ここでは扱わない)、未保存の内容を退避して終了コード 130 で終わることを確かめる (09 §3.6 (8))。
#[cfg(windows)]
fn コンソールイベントで退避して終了する(kind: &str) {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let pid = s.child.process_id().expect("pid");
    let before = Instant::now();
    let st = std::process::Command::new(helper_exe())
        .args(["console-event", &pid.to_string(), kind])
        .status()
        .unwrap();
    assert!(st.success(), "console-event: {st:?}");
    let after = Instant::now();
    // 上限はハングの検出だけ (時間の判定は下の記録。合計 5 s は基準機で判定する)
    let code = s.exit_within(WAIT);
    let end = Instant::now();
    assert_eq!(code, Some(130), "--- log\n{}", state_log(&s));
    record_rescue_time(
        &s,
        kind,
        "受信から終了まで",
        end - after..=end - before,
        Duration::from_secs(5),
    );
    s.wait_raw("[?1049l");
    let dirs: Vec<_> = std::fs::read_dir(s.state.join("recovery"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains('Z'))
        .map(|e| e.path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(manifest.contains("reason = \"signal\""), "{manifest}");
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n--- log\n{}",
        state_log(&s)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1);
    assert_eq!(
        std::fs::read_to_string(body[0].path()).unwrap(),
        "unsaved text"
    );
    assert!(s.raw_text().contains("[?1049l"), "端末を戻した");
    let _ = std::fs::remove_dir_all(&s.state);
}

// 外部からの CTRL_C_EVENT は、端末を生の入力モード (ENABLE_PROCESSED_INPUT なし、04 §6.1) にしているので届かない。
// キーの Ctrl+C はコマンドとして届く (`ctrl_c_はプロセスを殺さず_ctrl_z_は_undo_として届く`)。外部からの終了は CTRL_BREAK と CTRL_CLOSE。
// verifies: AC-NFR-302-2
#[cfg(windows)]
#[test]
fn ctrl_break_を受けると未保存の内容を退避して終了する() {
    コンソールイベントで退避して終了する("ctrl-break");
}

/// 退避のディレクトリ (`<UTC の時刻>-<pid>/`) の一覧。
#[cfg(any(unix, feature = "test-hooks"))]
fn recovery_dirs(state: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(state.join("recovery"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().contains('Z'))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

/// Unix: 終了のシグナル (`name`) を外から送ると、未保存の内容を退避し、端末を戻して、同じシグナルで終わる
/// (05 §11.1 / §11.4 / §11.5、09 §3.6 (8))。`want` は strsignal の名前。
#[cfg(unix)]
fn シグナルで退避して同じシグナルで終わる(name: &str, want: &str) {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let before = Instant::now();
    s.signal(name);
    let after = Instant::now();
    // 上限はハングの検出だけ (時間の判定は下の記録。合計 5 s は基準機で判定する)
    let st = s.status_within(WAIT).expect("終了する");
    let end = Instant::now();
    assert_eq!(st.signal(), Some(want), "同じシグナルで終わる: {st}");
    record_rescue_time(
        &s,
        &format!("SIG{name}"),
        "受信から終了まで",
        end - after..=end - before,
        Duration::from_secs(5),
    );
    s.wait_raw("\x1b[?1049l");
    assert!(s.raw_text().contains("\x1b[?1049l"), "端末を戻した");
    let dirs = recovery_dirs(&s.state);
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(manifest.contains("reason = \"signal\""), "{manifest}");
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n--- log\n{}",
        state_log(&s)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1);
    assert_eq!(
        std::fs::read_to_string(body[0].path()).unwrap(),
        "unsaved text"
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// verifies: AC-NFR-302-2
#[cfg(unix)]
#[test]
fn sigterm_を受けると未保存の内容を退避して同じシグナルで終わる() {
    シグナルで退避して同じシグナルで終わる("TERM", "Terminated");
}

// 端末が閉じた・SSH が切れた (SIGHUP)。端末は既に無い前提で、復元の書込の失敗は無視する
// verifies: AC-NFR-302-2
#[cfg(unix)]
#[test]
fn sighup_を受けると未保存の内容を退避して同じシグナルで終わる() {
    シグナルで退避して同じシグナルで終わる("HUP", "Hangup");
}

// raw モードでは Ctrl+C は SIGINT にならない (キーとして届く)。外からの `kill -INT` は終了要求
#[cfg(unix)]
#[test]
fn 外からの_sigint_を受けると未保存の内容を退避して同じシグナルで終わる() {
    シグナルで退避して同じシグナルで終わる("INT", "Interrupt");
}

// (8) Unix: メインが止まった状態の SIGTERM (test-hooks `main_stall`): シグナルスレッドが退避を書き、2 秒待ってもメインが
// 終わらないので、端末を緊急に復元して同じシグナルで終わる (02 §9.6 手順 4、受信から 5 s の内)
#[cfg(all(unix, feature = "test-hooks"))]
#[test]
fn メインが止まっていても_sigterm_で端末を戻して同じシグナルで終わる() {
    let mut s = Session::start_with(&[], None, &[("EVE_TEST_HOOK", "main_stall")]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let before = Instant::now();
    s.signal("TERM");
    let after = Instant::now();
    // 上限はハングの検出だけ (時間の判定は下の記録。合計 5 s は基準機で判定する)
    let st = s.status_within(WAIT).expect("終了する");
    let end = Instant::now();
    assert_eq!(st.signal(), Some("Terminated"), "{st}");
    // 下限はメインの終了を待ったことの検査 (負荷で縮むことはないので CI でも判定する)
    assert!(
        end - before >= Duration::from_secs(2),
        "メインの終了を 2 秒待つ: {:?}",
        end - before
    );
    record_rescue_time(
        &s,
        "SIGTERM (main_stall)",
        "受信から終了まで",
        end - after..=end - before,
        Duration::from_secs(5),
    );
    s.wait_raw("\x1b[?1049l");
    assert!(s.raw_text().contains("\x1b[?1049l"), "端末を戻した");
    let dirs = recovery_dirs(&s.state);
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n--- log\n{}",
        state_log(&s)
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// Unix: 異常終了のシグナル (SIGSEGV など) では端末の復元だけを行い (CAN で書きかけの列を打ち切ってから)、退避はせずに
// 同じシグナルで終わる (05 §11.1 の表の最後の行)。外から送った SIGSEGV で確かめる
#[cfg(unix)]
#[test]
fn 異常終了のシグナルでは端末だけを戻して同じシグナルで終わる() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    s.signal("SEGV");
    let st = s.status_within(Duration::from_secs(5)).expect("終了する");
    assert_eq!(st.signal(), Some("Segmentation fault"), "{st}");
    s.wait_raw("\x1b[?1049l");
    let raw = s.raw_text();
    let can = raw.rfind('\x18').expect("CAN を書く");
    assert!(raw[can..].contains("\x1b[?1049l"), "CAN の後に復元の列");
    assert!(recovery_dirs(&s.state).is_empty(), "退避はしない");
    let _ = std::fs::remove_dir_all(&s.state);
}

// (7) recovery_timeout (test-hooks): 退避の段の予算が尽きても、打ち切りの manifest (complete = false) を残し、
// 端末復元・クラッシュログ・終了コード 70 までは進む。
#[cfg(feature = "test-hooks")]
#[test]
fn パニックの退避が時間切れでも終了コードとクラッシュログまで進む() {
    let mut s = Session::start_with(
        &[],
        None,
        &[("EVE_TEST_HOOK", "panic_command,recovery_timeout=0")],
    );
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    s.send(b"\x1b[24~");
    assert_eq!(s.wait_exit(), 70);
    s.wait_raw("問題を報告するときは");
    let raw = s.raw_text();
    assert!(raw.contains("予期しないエラーのため"), "{raw}");
    assert!(raw.contains("クラッシュログ:"), "{raw}");
    let dirs: Vec<_> = std::fs::read_dir(s.state.join("recovery"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains('Z'))
        .map(|e| e.path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(manifest.contains("complete = false"), "{manifest}");
    assert!(
        !manifest.contains("written = true"),
        "時間切れなので本文は書けていない: {manifest}"
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// (8) メインが止まった状態の Ctrl+Break (test-hooks `main_stall`): 受信スレッドが退避を書き、2 秒待ってもメインが終わらないので
// 端末を緊急に復元して終了コード 130 で終わる (02 §9.6 手順 4、合計 5 s の内)。
#[cfg(all(windows, feature = "test-hooks"))]
#[test]
fn メインが止まっていても_ctrl_break_で端末を戻して終了する() {
    let mut s = Session::start_with(&[], None, &[("EVE_TEST_HOOK", "main_stall")]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let pid = s.child.process_id().expect("pid");
    // イベントが届いた時刻は、補助プロセスの起動前 (`before`) と終了後 (`after`) の間のどこか。補助プロセスの起動は負荷で
    // 秒単位で遅れ得るので、製品の時間の下限は `before` から (保守的に長く)、上限は `after` から (保守的に短く) 測る
    let before = Instant::now();
    let st = std::process::Command::new(helper_exe())
        .args(["console-event", &pid.to_string(), "ctrl-break"])
        .status()
        .unwrap();
    assert!(st.success(), "console-event: {st:?}");
    let after = Instant::now();
    // 上限はハングの検出だけ (時間の判定は下の記録。合計 5 s は基準機で判定する)
    let code = s.exit_within(WAIT);
    let end = Instant::now();
    assert_eq!(code, Some(130), "{:?}", end - before);
    // 下限はメインの終了を待ったことの検査 (負荷で縮むことはないので CI でも判定する)
    assert!(
        end - before >= Duration::from_secs(2),
        "メインの終了を 2 秒待つ: {:?}",
        end - before
    );
    record_rescue_time(
        &s,
        "ctrl-break (main_stall)",
        "受信から終了まで",
        end - after..=end - before,
        Duration::from_secs(5),
    );
    s.wait_raw("\x1b[?1049l");
    assert!(s.raw_text().contains("\x1b[?1049l"), "端末を戻した");
    let dirs: Vec<_> = std::fs::read_dir(s.state.join("recovery"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains('Z'))
        .map(|e| e.path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n--- log\n{}",
        state_log(&s)
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// (8b iii) メインが止まった状態のコンソールの閉鎖 (test-hooks `main_stall`): 受信スレッドが退避を書く。メインを待たずに
// 書き終えるので、CTRL_CLOSE の強制終了 (約 5 秒) の内に本文が残る (02 §9.6 手順 2)。
// verifies: AC-NFR-302-3
#[cfg(all(windows, feature = "test-hooks"))]
#[test]
fn メインが止まっていてもコンソールを閉じると未保存の内容を退避して終了する() {
    let mut s = Session::start_with(&[], None, &[("EVE_TEST_HOOK", "main_stall")]);
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let recovery = s.state.join("recovery");
    let closed = Instant::now();
    s.close_console();
    let code = s.exit_within(Duration::from_secs(10));
    let exited_after = code.map(|_| closed.elapsed());
    assert!(
        code.is_some(),
        "強制終了までに終わる\n{}",
        rescue_report(&s, exited_after)
    );
    if let Some(took) = exited_after {
        record_rescue_time(
            &s,
            "CTRL_CLOSE (main_stall)",
            "閉じてから終了まで",
            took..=took,
            Duration::from_millis(4500),
        );
    }
    let dirs: Vec<_> = std::fs::read_dir(&recovery)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().contains('Z'))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        dirs.len(),
        1,
        "退避は 1 件: {dirs:?}\n{}",
        rescue_report(&s, exited_after)
    );
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        manifest.contains("reason = \"console_close\""),
        "{manifest}"
    );
    assert!(
        // 退避できた = 全文書が OS に渡った (`stored = true`、NFR-302 AC-5)。`complete` (fsync まで済み) は
        // 時間予算の残りで決まり、負荷の下では false になり得る (02 §11.2.1 の 2 段の書く順)
        manifest.contains("stored = true"),
        "{manifest}\n{}",
        rescue_report(&s, exited_after)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1);
    assert_eq!(
        std::fs::read_to_string(body[0].path()).unwrap(),
        "unsaved text"
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// Issue #342: 退避の予算切れの形を確定的に再現する (test-hooks の `rescue_stall_after_manifest` で manifest 1 の直後に、期限が
// 過ぎるまで眠ってからさらに少し眠らせ、本文を作る前に予算を切らす。`recovery_timeout` は負荷の下でも manifest 1 まで届く長さ)。manifest は `complete = false`・`written = false` で本文が無く、
// ログに始めの行・最後の段 (本文を書く前の時間切れ)・「書き終えられなかった (… 時間切れ)」が残る。外から終わらされた形
// (猶予切れ。ログに「書き終えられなかった」が無い) や書込の失敗 (「書込の失敗」) と見分けられる。
// Windows はコンソールを閉じ (CTRL_CLOSE)、Unix は SIGTERM で同じ経路 (受信スレッドの退避) を通す。
#[cfg(feature = "test-hooks")]
#[test]
fn 退避の予算が本文の前に尽きると本文なしの打切りがログで分かる() {
    let mut s = Session::start_with(
        &[],
        None,
        &[(
            "EVE_TEST_HOOK",
            "recovery_timeout=2000,rescue_stall_after_manifest=50",
        )],
    );
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    let closed = Instant::now();
    #[cfg(windows)]
    let (reason, ended) = {
        s.close_console();
        (
            "console_close",
            s.exit_within(Duration::from_secs(10)).is_some(),
        )
    };
    #[cfg(unix)]
    let (reason, ended) = {
        s.signal("TERM");
        ("signal", s.status_within(Duration::from_secs(10)).is_some())
    };
    let exited_after = ended.then(|| closed.elapsed());
    let report = rescue_report(&s, exited_after);
    assert!(ended, "終了する\n{report}");
    let dirs = recovery_dirs(&s.state);
    assert_eq!(dirs.len(), 1, "退避は 1 件: {dirs:?}\n{report}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        manifest.contains(&format!("reason = \"{reason}\""))
            && manifest.contains("complete = false")
            && manifest.contains("written = false"),
        "{manifest}\n{report}"
    );
    let bodies: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert!(bodies.is_empty(), "本文を作らない\n{report}");
    let log = state_log(&s);
    // manifest 1 の段は、受信から 500 ms の内なら「途中」、過ぎていれば「遅い」の行に載る
    assert!(
        log.lines()
            .any(|l| (l.contains(&format!("退避の段の時間 ({reason}、途中)"))
                || l.contains(&format!("退避の段の時間 ({reason}、遅い)")))
                && l.contains("manifest 1 ")),
        "manifest 1 の段の行
{report}"
    );
    for want in [
        format!("退避を始めた ({reason}、受信から "),
        "本文 1 (時間切れ、書く前)".to_owned(),
        "書き終えられなかった (確定 0/1 件・OS に渡した 0/1 件、時間切れ)".to_owned(),
    ] {
        assert!(log.contains(&want), "{want}\n{report}");
    }
    let _ = std::fs::remove_dir_all(&s.state);
}

// Issue #342 (02 §11.2.1 の「書く順」): 段 1 (本文を OS に渡す) の後、段 2 (fsync による確定) の前に予算が尽きても (test-hooks の
// `rescue_stall_before_sync` で期限が過ぎるまで眠らせる)、本文は残り、manifest は `stored = true`・`written = false`・
// `complete = false` で xxh3 が本文と一致する。終了時の stderr は「退避しました」と、確定できなかった件数 (`stderr.recovery.unsynced`)
// を示す (パニックの経路。`recovery_timeout` は負荷の下でも段 1 を終えられる長さ)
#[cfg(feature = "test-hooks")]
#[test]
fn 退避の予算が確定の前に尽きても本文が残り_確定できなかった件数を示す() {
    let mut s = Session::start_with(
        &[],
        None,
        &[(
            "EVE_TEST_HOOK",
            "panic_command,recovery_timeout=2000,rescue_stall_before_sync=50",
        )],
    );
    s.wait_ready();
    type_slowly(&s, "unsaved text");
    s.wait_for("入力が見える", |t| t.contains("unsaved text"));
    s.send(b"[24~");
    assert_eq!(s.wait_exit(), 70);
    s.wait_raw("問題を報告するときは");
    let raw = s.raw_text();
    assert!(raw.contains("保存されていない変更を退避しました"), "{raw}");
    assert!(raw.contains("退避したうち 1 件は"), "{raw}");
    let dirs = recovery_dirs(&s.state);
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    let manifest = std::fs::read_to_string(dirs[0].join("manifest.toml")).unwrap();
    assert!(
        manifest.contains("complete = false")
            && manifest.contains("written = false\nstored = true\nxxh3 = "),
        "{manifest}\n{}",
        state_log(&s)
    );
    let body: Vec<_> = std::fs::read_dir(&dirs[0])
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".txt"))
        .collect();
    assert_eq!(body.len(), 1);
    let bytes = std::fs::read(body[0].path()).unwrap();
    assert_eq!(bytes, b"unsaved text");
    let hash = manifest
        .lines()
        .find_map(|l| l.strip_prefix("xxh3 = \""))
        .and_then(|l| l.strip_suffix('"'))
        .unwrap_or_else(|| panic!("{manifest}"));
    assert_eq!(hash, format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&bytes)));
    let log = state_log(&s);
    assert!(
        log.contains("確定 1 (時間切れ、fsync の前)")
            && log.contains("書き終えられなかった (確定 0/1 件・OS に渡した 1/1 件、時間切れ)"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&s.state);
}

// 設定ファイルの問題は、最初の画面の後にメッセージ行へ出し、全件をログ (state_dir/log/evoeditor.log) に書く (07 §4.3、05 §7.3)
#[test]
fn 設定の問題はメッセージ行に出てログに書かれる() {
    let cfg = temp_dir("cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(
        cfg.join("config.toml"),
        "[editor]
tab_width = 0
indent_width = 99
[search]
regex_size_limit = 1
",
    )
    .unwrap();
    let mut s = Session::start_with(&[], None, &[("EVE_CONFIG_DIR", cfg.to_str().unwrap())]);
    s.wait_ready();
    s.wait_for("設定の問題の要約", |t| t.contains("設定に 2 件の"));
    // ログ: 警告 2 件が書かれる (未対応の情報診断は既定のレベル warn では書かれない)
    let log = s.state.join("log").join("evoeditor.log");
    s.send(b"");
    let _ = s.wait_exit();
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(
        text.lines().filter(|l| l.contains(" WARN ")).count(),
        2,
        "{text}"
    );
    assert!(text.contains("editor.tab_width"), "{text}");
    assert!(!text.contains("search"), "{text}");
    let _ = std::fs::remove_dir_all(&s.state);
    let _ = std::fs::remove_dir_all(&cfg);
}

// ---- システムクリップボード (05 §8、09 §3.6 / §3.4 の clip-delay)。実クリップボードを使うので、プロセスをまたいで直列にする。
// Win32 のクリップボードを補助プロセスで握る・読むので Windows だけ (Linux の外部コマンドの経路は eve-platform の試験) ----

/// クリップボードを使うテストの排他 (ファイルの排他作成。nextest の別プロセスの間でも直列にする)。
#[cfg(all(windows, feature = "test-hooks"))]
struct ClipLock(PathBuf);

#[cfg(all(windows, feature = "test-hooks"))]
impl ClipLock {
    fn acquire() -> ClipLock {
        let path = std::env::temp_dir().join("evo-e2e-clipboard.lock");
        let t = Instant::now();
        loop {
            if std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .is_ok()
            {
                return ClipLock(path);
            }
            // 異常終了で残った古い鎖は 60 秒で捨てる
            if let Ok(m) = std::fs::metadata(&path)
                && m.modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|e| e > Duration::from_secs(60))
            {
                let _ = std::fs::remove_file(&path);
            }
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "クリップボードの排他を取れない"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(all(windows, feature = "test-hooks"))]
impl Drop for ClipLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 補助プロセスを起動し、`ready` の行が出るまで待つ。
#[cfg(all(windows, feature = "test-hooks"))]
fn spawn_clip_helper(args: &[&str]) -> std::process::Child {
    use std::io::BufRead;
    use std::process::Stdio;
    let mut child = std::process::Command::new(helper_exe())
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .expect("clip 補助プロセス");
    let out = child.stdout.take().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(out).read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "ready", "補助プロセスの準備");
    child
}

/// `clip-read` の出力 (読めるまで 3 秒待つ)。
#[cfg(all(windows, feature = "test-hooks"))]
fn clip_read() -> String {
    let t = Instant::now();
    loop {
        let out = std::process::Command::new(helper_exe())
            .arg("clip-read")
            .output()
            .unwrap();
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).into_owned();
        }
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "クリップボードを読めない"
        );
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(all(windows, feature = "test-hooks"))]
// verifies: AC-FR-603-1
#[test]
fn コピーは実際のクリップボードに入り_貼り付けはそこから読む() {
    let _lock = ClipLock::acquire();
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "hello 日本語");
    s.send(b"\x01"); // Ctrl+A
    s.send(b"\x03"); // Ctrl+C
    thread::sleep(Duration::from_millis(500));
    assert_eq!(clip_read(), "hello 日本語");
    // 別のアプリがクリップボードへ入れたものを貼り付ける (遅延なしの遅延レンダリング)
    let mut helper = spawn_clip_helper(&[
        "clip-delay",
        "--delay-render",
        "0",
        "--text",
        "FROM-OTHER-APP",
        "--lifetime",
        "10000",
    ]);
    s.send(b"\x1b[F"); // End
    s.send(b"\x16"); // Ctrl+V
    s.wait_for("貼り付けが見える", |t| t.contains("FROM-OTHER-APP"));
    let _ = helper.kill();
    let _ = helper.wait();
    s.send(CTRL_Q);
    let _ = s.exit_within(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&s.state);
}

#[cfg(all(windows, feature = "test-hooks"))]
#[test]
fn 取得が遅くても入力は止まらず_2_秒で内部レジスタに切り替わる() {
    let _lock = ClipLock::acquire();
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "REG");
    s.send(b"\x01\x03"); // Ctrl+A, Ctrl+C: 内部レジスタに入る
    thread::sleep(Duration::from_millis(500));
    s.send(b"\x1b[F");
    // 他のアプリが遅延レンダリングで所有し、evoeditor の取得への応答を 6 秒遅らせる。応えるのは evoeditor だけにする
    // (クリップボードの変化を見て直ちに読む常駐のアプリ (WSLg・リモートデスクトップの転送の msrdc など) に遅れて応えると、
    // その間そのアプリがクリップボードを開いたままにし、evoeditor は開けずに直ちに内部レジスタへ切り替わる。取得の遅れの
    // 経路を通らない)
    let pid = s.child.process_id().expect("pid").to_string();
    let mut helper = spawn_clip_helper(&[
        "clip-delay",
        "--delay-render",
        "6000",
        "--text",
        "SLOW",
        "--lifetime",
        "15000",
        "--for-pid",
        &pid,
    ]);
    let t = Instant::now();
    s.send(b"\x16"); // Ctrl+V
    // 待つ間も入力を受け付ける (メインスレッドを止めない)
    thread::sleep(Duration::from_millis(300));
    type_slowly(&s, "x");
    s.wait_for("待つ間の入力が見える", |t| t.contains("REGx"));
    assert!(
        t.elapsed() < Duration::from_millis(1800),
        "入力は取得を待たずに反映される"
    );
    // 2 秒で内部レジスタ (REG) に切り替わる
    s.wait_for("内部レジスタの貼り付け", |t| {
        t.contains("REGxREG")
    });
    assert!(
        t.elapsed() >= Duration::from_millis(1800),
        "切り替えは約 2 秒後"
    );
    let _ = helper.kill();
    let _ = helper.wait();
    s.send(CTRL_Q);
    let _ = s.exit_within(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&s.state);
}

#[cfg(all(windows, feature = "test-hooks"))]
#[test]
fn クリップボードを他のプロセスが握っていると内部レジスタに切り替える() {
    let _lock = ClipLock::acquire();
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "REG");
    s.send(b"\x01\x03");
    thread::sleep(Duration::from_millis(500));
    s.send(b"\x1b[F");
    // クリップボードを開いたまま 4 秒保持する (開く再試行が尽きて Unavailable)
    let mut helper = spawn_clip_helper(&["clip-delay", "--hold", "4000"]);
    s.send(b"\x16");
    s.wait_for("内部レジスタの貼り付け", |t| {
        t.contains("REGREG")
    });
    let _ = helper.kill();
    let _ = helper.wait();
    s.send(CTRL_Q);
    let _ = s.exit_within(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&s.state);
}

// 計測用ビルド (docs/09 §3.6): 隠しオプションで最初の Frame の直後に終了し、区間の記録を書く
#[cfg(feature = "bench-trace")]
#[test]
fn 計測用ビルドは最初の_frame_の直後に終了し_区間の記録を書く() {
    let dir = temp_dir("bench-trace");
    let trace = dir.join("trace.jsonl");
    let mut s = Session::start_with(
        &["--bench-exit-after-first-frame"],
        None,
        &[("EVE_TRACE_FILE", trace.to_str().unwrap())],
    );
    assert_eq!(s.wait_exit(), 0);
    let text = std::fs::read_to_string(&trace).expect("記録が書かれる");
    assert!(text.contains("\"name\":\"startup.first_frame\""), "{text}");
    assert!(text.contains("\"wall_end_unix_ns\":"), "{text}");
    assert!(!text.contains("無題"), "本文・パスを記録に入れない");
}

// 配布ビルドには隠しオプションが無く、未知のオプションとして終了コード 2 (xtask check-dist も確かめる)
#[cfg(not(feature = "bench-trace"))]
#[test]
fn 配布ビルドでは計測用の隠しオプションは未知のオプション() {
    let out = std::process::Command::new(exe())
        .arg("--bench-exit-after-first-frame")
        .output()
        .expect("起動");
    assert_eq!(out.status.code(), Some(2));
}

// 検索バー (docs/04 §8): `Ctrl+F` で検索バーが画面に出て、入力した語と一致数が見える。`Esc` で閉じて編集に戻る
// (端末の編集面の大きさと Frame の大きさが、バーの行数ぶん違うことを、描画が許す。以前は描画が止まって画面が固まった)
// verifies: AC-FR-603-1
#[test]
fn ctrl_f_で検索バーが出て_入力した語と一致数が見える() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "hello fox");
    s.send(b""); // Ctrl+F
    s.wait_for("検索バー", |t| t.contains("検索:"));
    s.send(b"fox");
    s.wait_for("入力した語と一致数", |t| {
        t.contains("検索: fox") && t.contains("1/1")
    });
    s.send(b""); // Esc
    s.wait_for("バーが閉じる", |t| !t.contains("検索:"));
    // 編集に戻っている
    type_slowly(&s, "!");
    s.wait_for("文字が入る", |t| t.contains("hello fox!"));
    s.send(CTRL_Q);
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// 置換欄つきの検索バー (`Ctrl+R`) も、画面に出る
#[test]
fn ctrl_r_で置換欄つきの検索バーが出る() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "hello fox");
    s.send(b""); // Ctrl+R
    s.wait_for("検索欄と置換欄", |t| {
        t.contains("検索:") && t.contains("置換:")
    });
    s.send(b"");
    s.wait_for("バーが閉じる", |t| !t.contains("置換:"));
    s.send(CTRL_Q);
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-FR-503-1
// verifies: AC-FR-504-1
#[test]
fn 起動直後の画面にステータスバーの項目とヒントバーのキーが出る() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    let t = s.screen();
    // ステータスバー: ファイル名・位置・文字コード・改行コード
    for want in ["無題-1", "行 1, 桁 1", "UTF-8", "LF"] {
        assert!(
            t.contains(want),
            "{want} が無い:
{t}"
        );
    }
    // ヒントバー: 終了・コマンド (パレット)・保存・検索のキー (FR-504)
    for want in ["^Q", "終了", "コマンド", "保存", "検索"] {
        assert!(
            t.contains(want),
            "{want} が無い:
{t}"
        );
    }
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-FR-512-2
#[test]
fn 連続してリサイズしても最後の大きさの画面は全再描画した画面と一致する() {
    let mut s = Session::start(&[]);
    s.wait_ready();
    type_slowly(&s, "hello resize");
    s.wait_for("入力が見える", |t| t.contains("hello resize"));
    for (cols, rows) in [(100, 30), (60, 12), (120, 40), (40, 10), (90, 25)] {
        s.resize(cols, rows);
        thread::sleep(Duration::from_millis(40));
    }
    thread::sleep(Duration::from_millis(800));
    let before = s.screen();
    assert!(before.contains("hello resize"), "{before}");
    // 手動の全画面の再描画 (Ctrl+K R) をしても、見え方は変わらない
    s.send(b"r");
    thread::sleep(Duration::from_millis(800));
    let after = s.screen();
    assert_eq!(before, after, "リサイズ後の画面が全再描画と違う");
    s.send(CTRL_Q);
    s.wait_for("確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-NFR-502-2
#[cfg(windows)]
#[test]
fn 同じフォルダとカレントに置いた偽の_dll_は読み込まれない() {
    // 実行ファイルが起動時に取り込む System32 の DLL (KnownDLLs でないもの) と同じ名前の偽の DLL を、
    // 実行ファイルと同じフォルダとカレントディレクトリに置いて起動する。読み込まれると DllMain が印のファイルを作る。
    let dir = std::env::temp_dir().join(format!(
        "eve-fakedll-{}-{}",
        std::process::id(),
        STATE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mark = dir.join("LOADED.txt");
    // std を使わない DLL (DllMain の定義が std の実行環境と衝突しないよう、入口を自分で指定する)
    let src = format!(
        r#"
        #![no_std]
        #[panic_handler]
        fn panic(_: &core::panic::PanicInfo) -> ! {{ loop {{}} }}
        #[link(name = "kernel32")]
        unsafe extern "system" {{
            fn CreateFileA(name: *const u8, access: u32, share: u32, sec: *mut u8, disp: u32, flags: u32, tmpl: *mut u8) -> isize;
            fn CloseHandle(h: isize) -> i32;
        }}
        #[unsafe(no_mangle)]
        pub extern "system" fn entry(_h: *mut u8, reason: u32, _r: *mut u8) -> i32 {{
            if reason == 1 {{
                unsafe {{
                    let h = CreateFileA(b"{}\0".as_ptr(), 0x4000_0000, 0, core::ptr::null_mut(), 2, 0x80, core::ptr::null_mut());
                    if h != -1 {{ CloseHandle(h); }}
                }}
            }}
            1
        }}
        // evoeditor が bcryptprimitives.dll から取り込む関数 (読み込まれても起動できるように)
        #[unsafe(no_mangle)]
        pub extern "system" fn ProcessPrng(_p: *mut u8, _n: usize) -> i32 {{ 1 }}
        "#,
        mark.display().to_string().replace(char::from(92), "/")
    );
    let rs = dir.join("fake.rs");
    std::fs::write(&rs, src).unwrap();
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let built = std::process::Command::new(rustc)
        .args([
            "--edition",
            "2024",
            "--crate-type",
            "cdylib",
            "-C",
            "panic=abort",
            "-C",
            "link-arg=/ENTRY:entry",
            "-o",
        ])
        .arg(dir.join("bcryptprimitives.dll"))
        .arg(&rs)
        .output()
        .expect("rustc を起動できる");
    assert!(
        built.status.success(),
        "偽の DLL を作れない: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    // 試験の exe を、偽の DLL と同じフォルダへ写して起動する (カレントも同じフォルダ)
    let exe_copy = dir.join("evoeditor.exe");
    std::fs::copy(BUILT, &exe_copy).unwrap();
    let out = std::process::Command::new(&exe_copy)
        .arg("--version")
        .current_dir(&dir)
        .output()
        .expect("起動できる");
    assert!(out.status.success(), "{:?}", out);
    assert!(
        !mark.exists(),
        "同じフォルダの偽の bcryptprimitives.dll が読み込まれた"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// verifies: AC-NFR-502-2
#[cfg(windows)]
#[test]
fn 到達できない_unc_パスを開いている間も_ui_は止まらず終了できる() {
    // 名前が引けない UNC パス (OS が応答を待つ)。読込はワーカーで行うので、画面は出て、キーも効く
    let mut s = Session::start(&[r"\\10.255.255.1\share\a.txt"]);
    s.wait_for("最初の画面", |t| t.contains("終了"));
    s.send(CTRL_Q);
    let t = Instant::now();
    let code = s.wait_exit();
    assert!(code == 0 || code == 1, "終了コード {code}\n{}", s.screen());
    assert!(t.elapsed() < WAIT, "Ctrl+Q の後も終了しない");
}

// ---- スワップ (swap-lite、FR-118 / NFR-307、docs/03 §10.2 / §10.3) ----

/// `swap/` の下の、書き終えた (manifest がある) スワップのディレクトリ。
fn swap_dirs(state: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(state.join("swap"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.join("manifest.toml").exists())
                .collect()
        })
        .unwrap_or_default()
}

/// スワップが書かれるまで待つ。最後の入力からの時間を返す。
fn wait_for_swap(s: &Session, since: Instant) -> Duration {
    let t = Instant::now();
    while t.elapsed() < WAIT {
        if !swap_dirs(&s.state).is_empty() {
            return since.elapsed();
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("スワップが書かれない。画面:\n{}", s.screen());
}

// FR-118 / NFR-307: 最後の入力から 2 秒後にスワップが書かれ、強制終了 (TerminateProcess) の後の起動で復旧が提案され、
// 適用した内容が強制終了の直前と一致する。無題の文書。
#[test]
fn 強制終了してもスワップから復旧できる_無題() {
    let mut s1 = Session::start_with(&[], None, &[("E2E_SWAP", "1")]);
    s1.wait_ready();
    type_slowly(&s1, "kill me");
    let last_input = Instant::now();
    s1.wait_for("入力が見える", |t| t.contains("kill me"));
    let took = wait_for_swap(&s1, last_input);
    assert!(
        took < Duration::from_secs(6),
        "最後の入力から約 2 秒で書かれる: {took:?}"
    );
    let state = s1.state.clone();
    // 強制終了 (TerminateProcess)。正常終了の後始末も、緊急退避も行われない
    s1.child.kill().expect("kill");
    let _ = s1.exit_within(Duration::from_secs(10));
    assert!(!swap_dirs(&state).is_empty(), "強制終了後もスワップが残る");

    let mut s2 = Session::start_with(&[], Some(state.clone()), &[("E2E_SWAP", "1")]);
    s2.wait_for("復旧の提案", |t| {
        t.contains("未保存の内容が見つかりました")
    });
    s2.answer(b"a"); // [A] 復旧内容を適用
    s2.wait_for("復旧した内容", |t| {
        t.contains("kill me") && t.contains("復旧内容を適用しました")
    });
    // 適用しても保存するまで dirty。破棄して終了すれば、古いスワップも自分のスワップも残らない
    s2.send(CTRL_Q);
    s2.wait_for("未保存の確認", |t| t.contains("[D]"));
    s2.send(b"d");
    assert_eq!(s2.wait_exit(), 0);
    assert!(
        swap_dirs(&state).is_empty(),
        "正常終了ではスワップを残さない: {:?}",
        swap_dirs(&state)
    );
    let _ = std::fs::remove_dir_all(&state);
}

// 開いているファイルのスワップ: 強制終了の後に同じファイルを開くと復旧が提案され、適用してもファイルは保存するまで変わらない。
#[test]
fn 強制終了してもスワップから復旧できる_ファイル() {
    let dir = temp_dir("swap-file");
    let file = dir.join("memo.txt");
    std::fs::write(&file, "original\n").unwrap();
    let mut s1 = Session::start_with(&[file.to_str().unwrap()], None, &[("E2E_SWAP", "1")]);
    s1.wait_for("開く", |t| t.contains("original"));
    type_slowly(&s1, "EDIT");
    let last_input = Instant::now();
    wait_for_swap(&s1, last_input);
    let state = s1.state.clone();
    s1.child.kill().expect("kill");
    let _ = s1.exit_within(Duration::from_secs(10));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "original\n",
        "保存していないのでファイルは変わらない"
    );

    let mut s2 = Session::start_with(
        &[file.to_str().unwrap()],
        Some(state.clone()),
        &[("E2E_SWAP", "1")],
    );
    s2.wait_for("復旧の提案", |t| {
        t.contains("未保存の内容が見つかりました")
    });
    s2.answer(b"a");
    s2.wait_for("復旧した内容", |t| t.contains("EDIToriginal"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "original\n",
        "適用しても保存するまでファイルは変わらない"
    );
    // 保存すると、スワップが片付く
    s2.send(CTRL_S);
    s2.wait_for("保存した", |t| t.contains("保存しました"));
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) && !swap_dirs(&state).is_empty() {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        swap_dirs(&state).is_empty(),
        "保存したのでスワップは要らない"
    );
    s2.send(CTRL_Q);
    assert_eq!(s2.wait_exit(), 0);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "EDIToriginal\n",
        "保存した内容"
    );
    let _ = std::fs::remove_dir_all(&state);
    let _ = std::fs::remove_dir_all(&dir);
}

// 置換途中の痕跡 (05 §4.6): 保存の途中 (置換の直前) で強制終了すると一時ファイルが残り、次の起動で提案が出る。
// 「別バッファで開く」は読み取り専用で開き、次の起動の「削除」で一時ファイルもフラグも無くなる。
// 実行: cargo test -p evoeditor --features test-hooks --test e2e
#[cfg(feature = "test-hooks")]
#[test]
fn 保存の途中の強制終了の後の起動で一時ファイルの提案が出て_開いて確認し_削除できる() {
    let dir = temp_dir("leftover");
    let file = dir.join("memo.txt");
    std::fs::write(&file, "original\n").unwrap();
    let mut s1 = Session::start_with(
        &[file.to_str().unwrap()],
        None,
        &[("EVE_TEST_HOOK", "kill_before_rename")],
    );
    s1.wait_for("開く", |t| t.contains("original"));
    type_slowly(&s1, "EDIT");
    s1.send(CTRL_S);
    assert!(
        s1.exit_within(Duration::from_secs(10)).is_some(),
        "置換の直前で強制終了する"
    );
    let state = s1.state.clone();
    let tmps = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(".memo.txt.eve-tmp-"))
            })
            .collect()
    };
    assert_eq!(tmps(&dir).len(), 1, "一時ファイルが残る");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "original\n");

    // 次の起動: 提案が出る。「別バッファで開く」で中身が見え、読み取り専用で、元のファイルは変わらない
    let mut s2 = Session::start_in(&[], Some(state.clone()));
    s2.wait_for("提案", |t| {
        t.contains("保存の途中の一時ファイルが残っています")
    });
    s2.answer(b"o");
    s2.wait_for("一時ファイルの内容", |t| {
        t.contains("EDIToriginal")
    });
    type_slowly(&s2, "zzz");
    thread::sleep(Duration::from_millis(300));
    assert!(
        !s2.screen().contains("zzz"),
        "読み取り専用なので編集できない"
    );
    s2.send(CTRL_Q);
    assert_eq!(s2.wait_exit(), 0);
    assert_eq!(tmps(&dir).len(), 1, "開くだけでは消さない");

    // その次の起動: 削除を選ぶと一時ファイルも保存中フラグも無くなる
    let mut s3 = Session::start_in(&[], Some(state.clone()));
    s3.wait_for("提案", |t| {
        t.contains("保存の途中の一時ファイルが残っています")
    });
    s3.answer(b"d");
    s3.wait_for("削除した", |t| t.contains("後始末として削除しました"));
    s3.send(CTRL_Q);
    assert_eq!(s3.wait_exit(), 0);
    assert!(tmps(&dir).is_empty(), "一時ファイルを消した");
    let inflight = state.join("recovery").join("inflight");
    let flags = std::fs::read_dir(&inflight)
        .map(|rd| {
            rd.flatten()
                .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
                .count()
        })
        .unwrap_or(0);
    assert_eq!(flags, 0, "保存中フラグも消える");
    let _ = std::fs::remove_dir_all(&state);
    let _ = std::fs::remove_dir_all(&dir);
}

// 正常終了ではスワップを残さない (破棄して終了)。
#[test]
fn 正常終了ではスワップを消す() {
    let mut s = Session::start_with(&[], None, &[("E2E_SWAP", "1")]);
    s.wait_ready();
    type_slowly(&s, "bye");
    let last_input = Instant::now();
    wait_for_swap(&s, last_input);
    s.send(CTRL_Q);
    s.wait_for("未保存の確認", |t| t.contains("[D]"));
    s.send(b"d");
    assert_eq!(s.wait_exit(), 0);
    let actual = swap_dirs(&s.state);
    assert!(actual.is_empty(), "{actual:?}");
    let _ = std::fs::remove_dir_all(&s.state);
}

// ---- UI の言語の選択 (07 §17.1: --locale > ui.locale > EVE_LANG > OS ロケール > ja) ----

/// ヒントバーの終了の項目が英語になる。
fn assert_english_ui(s: &Session) {
    s.wait_for("英語のヒントバー", |t| t.contains("Quit"));
    assert!(!s.screen().contains("終了"), "{}", s.screen());
}

// verifies: AC-NFR-603-3
#[test]
fn locale_オプションで画面が英語になる() {
    let mut s = Session::start(&["--locale", "en"]);
    s.wait_ready();
    assert_english_ui(&s);
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-NFR-603-3
#[test]
fn eve_lang_で画面が英語になり_locale_オプションが優先する() {
    let mut s = Session::start_with(&[], None, &[("EVE_LANG", "en_US")]);
    s.wait_ready();
    assert_english_ui(&s);
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);

    let mut s = Session::start_with(&["--locale=ja"], None, &[("EVE_LANG", "en")]);
    s.wait_ready();
    s.wait_for("日本語のヒントバー", |t| t.contains("終了"));
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
}

// verifies: AC-NFR-603-3
#[test]
fn 設定の_ui_locale_は環境変数より優先し_未知の言語は次の段へ進む() {
    let cfg = temp_dir("cfg-locale");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(cfg.join("config.toml"), "[ui]\nlocale = \"en\"\n").unwrap();
    let envs = [
        ("EVE_CONFIG_DIR", cfg.to_str().unwrap()),
        ("EVE_LANG", "ja"),
    ];
    let mut s = Session::start_with(&[], None, &envs);
    s.wait_ready();
    assert_english_ui(&s);
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let _ = std::fs::remove_dir_all(&s.state);

    // 未知の言語名の --locale は警告して (ログ)、次の段の ui.locale = "en" に進む
    let mut s = Session::start_with(&["--locale", "fr"], None, &envs);
    s.wait_ready();
    assert_english_ui(&s);
    s.send(CTRL_Q);
    assert_eq!(s.wait_exit(), 0);
    let log =
        std::fs::read_to_string(s.state.join("log").join("evoeditor.log")).unwrap_or_default();
    assert!(log.contains("--locale") && log.contains("\"fr\""), "{log}");
    let _ = std::fs::remove_dir_all(&s.state);
    let _ = std::fs::remove_dir_all(&cfg);
}

// ---- 起動前の文言の英日併記 (04 §14.4 / §15.2、OQ-67): 英語 (ASCII) の行を先に、日本語の行を 2 字下げで次に ----

/// 英語の行の次の行が、2 字下げの日本語の行になっている。
fn assert_bilingual(text: &str, en_prefix: &str, ja_part: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let i = lines
        .iter()
        .position(|l| l.starts_with(en_prefix))
        .unwrap_or_else(|| panic!("{en_prefix} が無い: {text}"));
    assert!(lines[i].is_ascii(), "{}", lines[i]);
    assert!(
        lines[i + 1].starts_with("  ") && lines[i + 1].contains(ja_part),
        "{text}"
    );
}

#[test]
fn help_は英語の行の次に日本語の行を出す() {
    let out = std::process::Command::new(exe())
        .arg("--help")
        .output()
        .expect("起動");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert_bilingual(&text, "Usage: evoeditor", "使い方:");
    assert!(
        text.contains("--locale") && text.contains("--readonly"),
        "{text}"
    );
}

#[test]
fn 使い方の誤りは英語の行の次に日本語の行を出す() {
    let out = std::process::Command::new(exe())
        .args(["--encoding", "latin1", "x.txt"])
        .output()
        .expect("起動");
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr);
    assert_bilingual(&text, "Unknown encoding: latin1", "latin1 は対応していない");
    let out = std::process::Command::new(exe())
        .arg("--nope")
        .output()
        .expect("起動");
    assert_bilingual(
        &String::from_utf8_lossy(&out.stderr),
        "Unknown option: --nope",
        "未知のオプション",
    );
}
