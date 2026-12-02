//! 実バイナリを `ConPTY` で駆動する計測 (docs/09-testing-quality.md §5.2、01 §3.0.1)。
//!
//! **計測用ビルド** (`--features bench-trace`) のとき、プロセス内の区間の記録 (`EVE_TRACE_FILE`、eve-tui の `trace`) を使って、
//! 仕様 (01 §3.0.1) の区間で測る。これが判定に使う値:
//! - **BM-101a / 102a**: `main` 入口 → 最初の Frame の `write` が戻るまで (起動 (a) プロセス内)。ファイル指定なし / 1 MB のファイル。
//! - **BM-101b / 102b**: 計測ハーネスが spawn した時刻 → 同じ終点 (起動 (b) spawn から。壁時計で比べる)。
//! - **BM-101a-locale** (参考、v0.4 の M26): BM-101a と同じ区間を、設定ディレクトリに全訳のユーザーの言語ファイル
//!   (`locales/ja.toml` に同梱の `ja` の写し) を置いて測る (`--only 101l`)。BM-101a との差が言語ファイルの読込・検査・重ね合わせの
//!   増分 (目安は 07 §17.4。判定の条件にしない、09 §5.2)。同じ回に BM-101a と交互に測り、差の中央値も出す。
//! - **BM-101a-lang / BM-102a-lang** (v0.5 の M33 の段 2): BM-101a / 102a と同じ区間を、`languages/` に 20 ファイルと、条件付き
//!   セクションと `[[language]]` のある `config.toml` を置いた設定ディレクトリで測る (`--only 101g,102g`。07 §12.6.1 の「計測」)。
//!   同じ回に設定ディレクトリの無い起動と交互に測り、差の中央値も出す。
//! - **BM-103b**: 入力スレッドが入力を読み終えた時刻 → 描画の `write` が戻るまで (判定区間 (b))。打鍵間隔 30 ms。
//! - **BM-107**: 100 MB の文書の保存中のカーソル移動の同じ区間 (01 NFR-107 AC-1。NFR-103 の値を維持するか)。
//! - **BM-103b-search-1m**: 1 MB の文書の検索欄への入力 (一致を強調し直す) の同じ区間 (`--only 103s`)。正規表現のモードは
//!   **BM-103b-search-1m-regex** (`--only 103r`)。
//! - **BM-103b-search-multiline-1m** / **BM-103b-search-multiline** (v0.4 の M24): 行をまたぐ正規表現の検索欄への入力の
//!   同じ区間。1 MB の文書 (可視範囲の同期検索、`--only 103m`) と、100 MB の全件の走査中 (`--only 404m`)。
//! - **BM-103b-bracket** (v0.5 の M32 の段 4): 10 MB の文書の末尾の、対応する `(` の無い `)` の直前への入力の同じ区間
//!   (`--only 103bk`。打鍵ごとに対応括弧の強調が前へ 1 MiB を探す。01 FR-308 AC-2、03 §5.7 の BRK-4)。日本語の本文 (`、` `。`
//!   `　` が全角の括弧と同じ先頭 2 バイト) の末尾の `」` の直前は **BM-103b-bracket-ja** (`--only 103bkj`)。
//! - **BM-108**: 100 MB の文書の中ほどにだけある語を検索欄に打って `Enter` し、読取完了 → 一致の行が編集面に出た最初の
//!   Frame の `write` まで (`--only 108`。区間の記録 `search.first_match`)。
//! - **BM-104v-100m / BM-104v-100m-sjis**: 100 MB (UTF-8 / `Shift_JIS`) をパスを入力するプロンプト (`file.open`) で開き、`Enter` の読取完了 → 文書の先頭部分を
//!   含む最初の Frame の `write` まで (`--only 104v`。区間の記録 `open.content`。先行表示の先頭だった回は印 `open.partial`
//!   が付くので、その割合も出す。01 FR-122 AC-2、03 §9.2.1)。
//! - **BM-120-100m** (参考): 100 MB の UTF-8 を `cmd /d /c <書き手> | evoeditor -` のパイプで渡して起動し、`main` 入口 →
//!   読み終えた文書の最初の Frame の `write` まで (`--only 120`。区間の記録 `startup.first_loaded`。03 §9.2.2、09 §5.2)。
//!   書き手はこの計測の実行ファイル自身 (`--pipe-writer <file>`)。比べる相手として、同じファイルを BM-104-100m と同じ手順
//!   (読込ジョブで開く → 完了、プロセス内) と、起動時のパスで開く起動 (同じ区間) を、回ごとに交互に測る。
//!
//! - **BM-125-{many,few} / BM-103b-finder-{many,few}** (v0.5 の M31): ワークスペースの木 (`--workspace-tree`) を `DIR` で開いた
//!   ファインダの入力欄に 30 ms ごとに打鍵し、打鍵の読取完了 → その入力で絞り込んだ件数を描いた Frame の `write` (`--only 125`。
//!   区間の記録 `search.first_match` の一覧の版) と、同じ打鍵の `input.to_flush` (01 FR-125 AC-2、09 §5.2)。
//! - **BM-103b-search-ws / BM-405-<名前>-{first,done}** (v0.5 の M31 の段 7): 同じ木の横断検索 (`Ctrl+K F`)。BM-103b-search-ws は
//!   一致しない語に `k` と `BackSpace` を 30 ms ごとに打つ `input.to_flush` (`--only 103ws`)。BM-405 は場面 (`literal`・`regex`・
//!   `many`・`sjis`) ごとに、最後の 1 文字の打鍵の読取完了 → 最初の一致の行 / 完了の件数の欄を描いた Frame の `write` を 5 回
//!   (`--only 405`。区間の記録 `search.first_match` の一覧の版。印は計測しないプロセスで先に読む)。参考値 (01 FR-405 AC-3)。
//!
//! - **BM-204w** (v0.5 の M33 の段 8): BM-204 と同じ測り方 (最初の Frame の 10 秒後から 60 秒間の CPU 使用率) を、別々の
//!   ディレクトリの 10 個のファイルを開いて監視している状態で (`--only 204w`。01 FR-117 AC-10、NFR-204 AC-1)。
//! - **BM-117w** (参考、v0.5 の M33 の段 8): 10 個のファイルを開き、表示していない文書のファイルを外部で書いてから、その文書の
//!   外部変更の知らせ (印と同じ照合の結果のメッセージ行) が画面に出るまで (`--only 117w`。端末込み、30 回)。`--workspace-tree`
//!   を付けると、同じことを横断検索を走らせている間にも測る (**BM-117w-search**。知らせの出た Frame にまだ検索中の表示がある回
//!   だけ数える)。BM-204w の行には参考の起床の回数も付く (Windows は `Thread` の文脈切替の差、Linux は `strace -c` があるときだけ。
//!   無ければ「未測定」)。
//!
//! どのビルドでも測る、端末込みの参考値 (`ConPTY` を挟むので実際の Windows Terminal より遅めに出る。判定には使わない):
//! - **BM-101c / 102c**: spawn → 最初の画面 (ステータスバーの `無題-1` / ファイルの先頭) が端末に届くまで。
//! - **BM-103c**: キー入力 (`a`) を送ってから、画面にその文字が現れるまで。
//!
//! **判定は基準機で行う** (開発機の値は目安)。
//!
//! ```text
//! cargo bench -p evoeditor --features bench-trace --bench bm_pty   # 計測用ビルド (判定に使う区間も測る)
//! cargo bench -p evoeditor --bench bm_pty                          # 端末込みの参考値だけ
//! cargo bench -p evoeditor --bench bm_pty -- --runs 50             # 回数を減らす (記録には使わない)
//! cargo bench -p evoeditor --bench bm_pty -- --json                # 1 行ずつの JSON
//! cargo bench -p evoeditor --bench bm_pty -- --only 103,107        # 一部だけ (101 102 103 107)
//! cargo bench -p evoeditor --features bench-trace --bench bm_pty -- --only 103bk,103bkj  # BM-103b-bracket(-ja)
//! cargo bench -p evoeditor --features bench-trace --bench bm_pty -- --only 125 --workspace-tree <木>  # BM-125 / BM-103b-finder
//! cargo bench -p evoeditor --features bench-trace --bench bm_pty -- --only 103ws,405 --workspace-tree <木>  # BM-103b-search-ws / BM-405 (数十分)
//! ```

#![cfg_attr(not(windows), allow(dead_code, unused_imports))]
#![allow(clippy::print_stdout, clippy::print_stderr)]
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "計測用の数値変換。値は十分に小さい"
)]
// 計測の駆動側の読み取りスレッド (製品のスレッドではない。R11 の対象外)
#![allow(clippy::disallowed_methods)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use portable_pty::{Child, MasterPty, PtySize};

#[path = "../tests/common/pty.rs"]
mod pty;

const EXE: &str = env!("CARGO_BIN_EXE_evoeditor");
const COLS: u16 = 120;
const ROWS: u16 = 40;
const WAIT: Duration = Duration::from_secs(30);

struct Term {
    child: Box<dyn Child + Send + Sync>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    parser: Arc<Mutex<vt100::Parser>>,
    /// 先頭行に現れた `a` の数。
    a_count: Arc<AtomicUsize>,
    /// 画面にステータスバーが出た。
    ready: Arc<AtomicBool>,
    /// 本文の目印が画面に出た。
    marker: Arc<AtomicBool>,
    saving: Arc<AtomicBool>,
    /// ステータスバーに読込中の表示が出ている。
    loading: Arc<AtomicBool>,
    _master: Box<dyn MasterPty + Send>,
    state: PathBuf,
    /// spawn の直前の壁時計 (UNIX 紀元からの ns)。起動 (b) の始点。
    spawn_unix_ns: u128,
}

impl Term {
    /// spawn の直前の時刻を返す。`trace` があれば、区間の記録をそのファイルに出させる (計測用ビルドのとき)。
    fn start(args: &[&str], marker: &'static str, trace: Option<&Path>) -> (Term, Instant) {
        Term::start_env(args, marker, trace, &[])
    }

    /// `start` に、子プロセスの環境変数 `env` を足したもの。
    fn start_env(
        args: &[&str],
        marker: &'static str,
        trace: Option<&Path>,
        env: &[(&str, &str)],
    ) -> (Term, Instant) {
        Term::start_exe(EXE, args, marker, trace, env)
    }

    /// `start_env` の、起こす実行ファイル `exe` を選べるもの (BM-120 は `cmd.exe` にパイプを組ませる)。
    fn start_exe(
        exe: &str,
        args: &[&str],
        marker: &'static str,
        trace: Option<&Path>,
        env: &[(&str, &str)],
    ) -> (Term, Instant) {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let state = std::env::temp_dir().join(format!(
            "evo-bench-state-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let mut cmd = pty::command(exe, args, &state);
        // 設定ディレクトリは無い (設定ファイルなし)
        cmd.env("EVE_CONFIG_DIR", state.join("no-config"));
        if let Some(t) = trace {
            cmd.env("EVE_TRACE_FILE", t);
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let parser = pty::parser(COLS, ROWS);
        let a_count = Arc::new(AtomicUsize::new(0));
        let ready = Arc::new(AtomicBool::new(false));
        let marker_flag = Arc::new(AtomicBool::new(false));
        let saving = Arc::new(AtomicBool::new(false));
        let loading = Arc::new(AtomicBool::new(false));
        let on_chunk = {
            let (parser, a_count, ready, marker_flag, saving, loading) = (
                parser.clone(),
                a_count.clone(),
                ready.clone(),
                marker_flag.clone(),
                saving.clone(),
                loading.clone(),
            );
            move |chunk: &[u8]| {
                let mut p = parser.lock().unwrap();
                p.process(chunk);
                let s = p.screen();
                let all = s.contents();
                a_count.store(all.matches('a').count(), Ordering::Release);
                if all.contains("無題-1") || all.contains(".txt") {
                    ready.store(true, Ordering::Release);
                }
                if !marker.is_empty() && all.contains(marker) {
                    marker_flag.store(true, Ordering::Release);
                }
                saving.store(all.contains("[+]"), Ordering::Release);
                // 先行表示の間は `[先頭のみ 45%]` (04 §8.7 の status.partial)
                loading.store(
                    all.contains("読込中") || all.contains("先頭のみ"),
                    Ordering::Release,
                );
            }
        };
        let pty = pty::spawn(cmd, COLS, ROWS, 16384, on_chunk);
        let spawn_unix_ns = pty
            .spawned_wall
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        (
            Term {
                child: pty.child,
                writer: pty.writer,
                parser,
                a_count,
                ready,
                marker: marker_flag,
                saving,
                loading,
                _master: pty.master,
                state,
                spawn_unix_ns,
            },
            pty.spawned_at,
        )
    }

    fn send(&mut self, b: &[u8]) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(b).expect("入力を書けません");
        w.flush().expect("flush");
    }

    fn wait(&self, what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(
                t.elapsed() < WAIT,
                "待っても {what} にならない。画面:\n{}",
                self.parser.lock().unwrap().screen().contents()
            );
            std::hint::spin_loop();
        }
    }

    /// 端末の大きさを変える (`ConPTY` へ。画面の解釈 (vt100) の大きさは変えない。計測は記録で行う)。
    fn resize(&mut self, cols: u16, rows: u16) {
        self._master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("リサイズ");
    }

    /// 終了を待つ。終了コード (待ちきれなければ `None`)。
    /// 終了コードは、プロセスの後始末より先に取れる。後始末の間はシステムの `CreateProcess` が止まることがあり
    /// (exe が exFAT の上にあると約 225 ms)、続けて起動すると BM-101b に入る。プロセスのハンドルが signaled に
    /// なる (後始末が終わる) まで待ってから戻る (portable-pty の `wait` は終了コードが取れるとすぐ戻るので使わない)
    fn wait_exit(&mut self, limit: Duration) -> Option<u32> {
        let t = Instant::now();
        while t.elapsed() < limit {
            if let Ok(Some(st)) = self.child.try_wait() {
                self.wait_gone(limit.saturating_sub(t.elapsed()));
                return Some(st.exit_code());
            }
            thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// 終了した (または kill した) 子のプロセスが消える (ハンドルが signaled になる) まで最大 `limit` 待つ。
    fn wait_gone(&self, limit: Duration) {
        #[cfg(windows)]
        if let Some(h) = self.child.as_raw_handle() {
            // SAFETY: `child` が持つ、生きているプロセスのハンドル
            #[allow(unsafe_code)]
            unsafe {
                windows_sys::Win32::System::Threading::WaitForSingleObject(
                    h,
                    u32::try_from(limit.as_millis()).unwrap_or(u32::MAX),
                )
            };
        }
        #[cfg(not(windows))]
        let _ = limit;
    }

    /// `a` を 1 つ送り、画面に現れるまでの時間。
    fn key_latency(&mut self) -> Duration {
        let want = self.a_count.load(Ordering::Acquire) + 1;
        let t = Instant::now();
        self.send(b"a");
        self.wait("入力の表示", || {
            self.a_count.load(Ordering::Acquire) >= want
        });
        t.elapsed()
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        let _ = self.child.kill();
        // 次の起動が、この子の後始末と重ならないようにする (`wait_exit` の説明)
        self.wait_gone(WAIT);
        let _ = std::fs::remove_dir_all(&self.state);
    }
}

/// 区間の記録 (eve-tui の `trace`) の 1 行。
struct Span {
    name: String,
    start_ns: u64,
    end_ns: u64,
    vk: Option<u64>,
    wall_end_unix_ns: Option<u128>,
    /// 区間の内訳の時刻 (`input.to_flush` のとき)。
    sent_ns: Option<u64>,
    render_ns: Option<u64>,
    emit_ns: Option<u64>,
}

/// `"key":123` の数を取り出す (記録は形が決まっているので、簡単な走査で足りる)。
fn number_after(line: &str, key: &str) -> Option<u128> {
    let pat = format!("\"{key}\":");
    let i = line.find(&pat)? + pat.len();
    let digits: String = line[i..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn read_spans(path: &Path) -> Vec<Span> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| {
            let name = l.split("\"name\":\"").nth(1)?.split('"').next()?.to_owned();
            Some(Span {
                name,
                start_ns: number_after(l, "start_ns")? as u64,
                end_ns: number_after(l, "end_ns")? as u64,
                vk: number_after(l, "vk").map(|v| v as u64),
                wall_end_unix_ns: number_after(l, "wall_end_unix_ns"),
                sent_ns: number_after(l, "sent_ns").map(|v| v as u64),
                render_ns: number_after(l, "render_ns").map(|v| v as u64),
                emit_ns: number_after(l, "emit_ns").map(|v| v as u64),
            })
        })
        .collect()
}

fn ns_dur(ns: u64) -> Duration {
    Duration::from_nanos(ns)
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    sorted[((sorted.len() as f64 - 1.0) * p).round() as usize]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn report(id: &str, label: &str, v: Vec<Duration>, json: bool, quick: bool) {
    report_with(id, label, v, json, quick, "", "");
}

/// `report` に、JSON の行へ足す項目 (`extra_json`。`,"k":v` の形) と文の行へ足す説明 (`extra_text`) を添えたもの。
fn report_with(
    id: &str,
    label: &str,
    mut v: Vec<Duration>,
    json: bool,
    quick: bool,
    extra_json: &str,
    extra_text: &str,
) {
    v.sort();
    let (p50, p99, p999, max) = (
        percentile(&v, 0.5),
        percentile(&v, 0.99),
        percentile(&v, 0.999),
        v[v.len() - 1],
    );
    if json {
        println!(
            "{{\"id\":\"{id}\",\"n\":{},\"p50_ms\":{:.2},\"p99_ms\":{:.2},\"p999_ms\":{:.2},\"max_ms\":{:.2},\"quick\":{quick}{extra_json}}}",
            v.len(),
            ms(p50),
            ms(p99),
            ms(p999),
            ms(max)
        );
    } else {
        println!(
            "{id} {label}: n={} p50 {:.2} ms / p99 {:.2} ms / p99.9 {:.2} ms / max {:.2} ms{extra_text}",
            v.len(),
            ms(p50),
            ms(p99),
            ms(p999),
            ms(max)
        );
    }
}

/// 1 MB の UTF-8 (日本語混在) のファイル。
fn make_one_mb(dir: &Path) -> PathBuf {
    let path = dir.join("one_mb.txt");
    if !path.exists() {
        let mut body = String::new();
        let mut i = 0u64;
        while body.len() < 1024 * 1024 {
            body.push_str(&format!(
                "{i:08} the quick brown fox 日本語の行です 0123456789\n"
            ));
            i += 1;
        }
        std::fs::write(&path, &body).expect("1 MB のファイル");
    }
    path
}

/// 計測用ビルドか (隠しオプションを受け付け、区間の記録が書かれる)。
fn is_traced_build(dir: &Path) -> bool {
    let trace = dir.join("probe.jsonl");
    let (mut t, _) = Term::start(&["--bench-exit-after-first-frame"], "", Some(&trace));
    let code = t.wait_exit(Duration::from_secs(10));
    let ok = code == Some(0)
        && read_spans(&trace)
            .iter()
            .any(|s| s.name == "startup.first_frame");
    let _ = std::fs::remove_file(&trace);
    ok
}

/// 起動を `runs` 回測る。(a) `main` 入口 → 最初の Frame、(b) spawn → 同じ終点 (壁時計)。
/// ファイル指定のときは本文が見える最初の Frame まで (画面に目印が出てから `Ctrl+Q` で終了させ、記録を書き出させる)。
fn startup(
    dir: &Path,
    file: Option<&Path>,
    runs: usize,
    warmup: usize,
) -> (Vec<Duration>, Vec<Duration>) {
    startup_env(dir, file, runs, warmup, &[])
}

/// 起動 (a) の区間を、全訳のユーザーの言語ファイルを置いた設定ディレクトリ (`with_locale`) と置かない起動とで、回ごとに
/// 交互に測る (BM-101a-locale。参考)。戻り値は (言語ファイルあり, なし)。
fn startup_locale_pair(dir: &Path, runs: usize, warmup: usize) -> (Vec<Duration>, Vec<Duration>) {
    let conf = dir.join("locale-config");
    std::fs::create_dir_all(conf.join("locales")).expect("設定ディレクトリ");
    std::fs::write(
        conf.join("locales").join("ja.toml"),
        include_str!("../../../locales/ja.toml"),
    )
    .expect("言語ファイル");
    let conf = conf.to_str().unwrap().to_owned();
    let env = [("EVE_CONFIG_DIR", conf.as_str()), ("EVE_LANG", "ja")];
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for i in 0..runs + warmup {
        let (a, _) = startup_env(dir, None, 1, 0, &env);
        let (b, _) = startup_env(dir, None, 1, 0, &[("EVE_LANG", "ja")]);
        if i >= warmup {
            with.extend(a);
            without.extend(b);
        }
    }
    (with, without)
}

/// 言語定義の設定ディレクトリ (BM-101a-lang / 102a-lang): 条件付きセクションと `[[language]]` のある `config.toml` と、
/// `languages/` に 20 ファイル (各 3 言語)。
fn language_config(dir: &Path) -> String {
    let conf = dir.join("lang-config");
    let langs = conf.join("languages");
    std::fs::create_dir_all(&langs).expect("設定ディレクトリ");
    std::fs::write(
        conf.join("config.toml"),
        "[editor]\ntab_width = 4\n[os.windows.file]\ndefault_line_ending = \"crlf\"\n[os.linux.view]\nambiguous_width = 2\n\
         [env.ssh.clipboard]\nosc52 = \"always\"\n[[language]]\nname = \"rust\"\nindent = { width = 4 }\n",
    )
    .expect("config.toml");
    for i in 0..20 {
        let mut text = String::new();
        for j in 0..3 {
            text.push_str(&format!(
                "[[language]]\nname = \"lang{i}x{j}\"\ndisplay_name = \"Lang {i}-{j}\"\nfile_types = [\"l{i}x{j}\", \"m{i}x{j}\"]\n\
                 file_globs = [\"*.g{i}x{j}\"]\nfirst_line = '^#!.*\\bl{i}x{j}\\b'\nindent = {{ unit = \"space\", width = 2 }}\ncomment = {{ line = \"#\" }}\n"
            ));
        }
        std::fs::write(langs.join(format!("l{i:02}.toml")), text).expect("言語定義");
    }
    conf.to_str().unwrap().to_owned()
}

/// 起動 (a) の区間を、言語定義の設定ディレクトリと設定ディレクトリの無い起動とで、回ごとに交互に測る (BM-101a-lang /
/// 102a-lang)。戻り値は (言語定義あり, なし)。
fn startup_lang_pair(
    dir: &Path,
    file: Option<&Path>,
    runs: usize,
    warmup: usize,
) -> (Vec<Duration>, Vec<Duration>) {
    let conf = language_config(dir);
    let env = [("EVE_CONFIG_DIR", conf.as_str())];
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for i in 0..runs + warmup {
        let (a, _) = startup_env(dir, file, 1, 0, &env);
        let (b, _) = startup_env(dir, file, 1, 0, &[]);
        if i >= warmup {
            with.extend(a);
            without.extend(b);
        }
    }
    (with, without)
}

/// 交互に測った組の報告 (差の中央値を足す)。
fn report_pair(
    id: &str,
    pair_id: &str,
    label: &str,
    with: Vec<Duration>,
    without: &[Duration],
    json: bool,
    quick: bool,
) {
    let mut diff: Vec<f64> = with
        .iter()
        .zip(without)
        .map(|(a, b)| a.as_secs_f64() * 1e3 - b.as_secs_f64() * 1e3)
        .collect();
    diff.sort_by(f64::total_cmp);
    let mut base = without.to_vec();
    base.sort();
    let extra_json = format!(
        ",\"pair_id\":\"{pair_id}\",\"pair_p50_ms\":{:.2},\"diff_p50_ms\":{:.2}",
        ms(percentile(&base, 0.5)),
        diff[diff.len() / 2]
    );
    let extra_text = format!(
        "  同じ回の {pair_id} (設定ディレクトリなし) の p50 {:.2} ms、増分の中央値 {:.2} ms",
        ms(percentile(&base, 0.5)),
        diff[diff.len() / 2]
    );
    report_with(id, label, with, json, quick, &extra_json, &extra_text);
}

/// `startup` に、子プロセスの環境変数 `env` を足したもの。
fn startup_env(
    dir: &Path,
    file: Option<&Path>,
    runs: usize,
    warmup: usize,
    env: &[(&str, &str)],
) -> (Vec<Duration>, Vec<Duration>) {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for i in 0..runs + warmup {
        let trace = dir.join(format!("startup-{i}.jsonl"));
        let (mut t, name) = match file {
            None => (
                Term::start_env(&["--bench-exit-after-first-frame"], "", Some(&trace), env).0,
                "startup.first_frame",
            ),
            Some(f) => {
                let t = Term::start_env(&[f.to_str().unwrap()], "00000000", Some(&trace), env).0;
                t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
                let mut t = t;
                t.send(b"\x11"); // Ctrl+Q (未編集なので確認なしで終わる)
                (t, "startup.first_content")
            }
        };
        let code = t.wait_exit(WAIT);
        assert_eq!(code, Some(0), "正常に終了しません");
        let spans = read_spans(&trace);
        let hit = spans
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name} の記録がありません"));
        if i >= warmup {
            a.push(ns_dur(hit.end_ns - hit.start_ns));
            let end = hit.wall_end_unix_ns.expect("壁時計");
            b.push(Duration::from_nanos((end - t.spawn_unix_ns) as u64));
        }
        let _ = std::fs::remove_file(&trace);
    }
    (a, b)
}

/// キー入力の判定区間 (入力の読取完了 → 描画の `write`) の記録。1 MB の文書の中央で、打鍵間隔 30 ms で `a` を送る。
fn key_latency_trace(dir: &Path, file: &Path, runs: usize, warmup: usize) -> Vec<Span> {
    const VK_A: u64 = 0x41;
    let trace = dir.join("keys.jsonl");
    let (mut t, _) = Term::start(&[file.to_str().unwrap()], "00000000", Some(&trace));
    t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
    // 文書の中央 (行へ移動: Ctrl+G → 行番号 → Enter)
    t.send(b"\x07");
    thread::sleep(Duration::from_millis(100));
    t.send(b"9000\r");
    thread::sleep(Duration::from_millis(300));
    let n = runs + warmup;
    for _ in 0..n {
        t.send(b"a");
        thread::sleep(Duration::from_millis(30));
    }
    // 未保存の確認で破棄 (d) して終了し、記録を書き出させる
    t.send(b"\x11");
    thread::sleep(Duration::from_millis(200));
    t.send(b"d");
    let code = t.wait_exit(WAIT);
    assert_eq!(code, Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk == Some(VK_A))
        .collect();
    let _ = std::fs::remove_file(&trace);
    spans.into_iter().skip(warmup).collect()
}

/// 内訳 4 区間: 読取完了 → 受信口へ送り終え / → 描画の呼出し (core の処理と Frame 生成) / → 出力の文字列 / → `write` が戻る。
fn breakdown(spans: &[Span]) -> [Vec<Duration>; 4] {
    let mut out: [Vec<Duration>; 4] = Default::default();
    for s in spans {
        let (Some(sent), Some(render), Some(emit)) = (s.sent_ns, s.render_ns, s.emit_ns) else {
            continue;
        };
        // 内訳の時刻が欠けている (別の描画に使われた) 記録は飛ばす
        if !(s.start_ns <= sent && sent <= render && render <= emit && emit <= s.end_ns) {
            continue;
        }
        out[0].push(ns_dur(sent - s.start_ns));
        out[1].push(ns_dur(render - sent));
        out[2].push(ns_dur(emit - render));
        out[3].push(ns_dur(s.end_ns - emit));
    }
    out
}

/// 大きい UTF-8 のファイル (`mb` MB 以上。日本語混在、改行つき)。同じ名前で作り直さない。
fn make_big(dir: &Path, name: &str, mb: usize) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        let line = "0123456789 the quick brown fox 日本語の行です。0123456789\n";
        let big = line.repeat(mb * 1024 * 1024 / line.len());
        std::fs::write(&path, &big).expect("大きいファイル");
    }
    path
}

/// 保存中のカーソル移動の判定区間 (入力の読取完了 → 描画の `write`)。`mb` MB の文書を開いて 1 文字入れ、`Ctrl+S` の実行中にカーソルを動かす。
/// 100 MB は NFR-107 (保存中も NFR-103 を維持)、16 MiB 以下は保存前の照合 (内容ハッシュの読み直し) 中の入力 (FR-117 AC-2)。
fn save_window(dir: &Path, mb: usize, id: &str, traced: bool, json: bool, quick: bool) {
    let path = make_big(dir, &format!("big_{mb}mb.txt"), mb);
    let trace = dir.join(format!("save-{mb}.jsonl"));
    let (mut t, t0) = Term::start(
        &[path.to_str().unwrap()],
        "quick brown",
        traced.then_some(trace.as_path()),
    );
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(if mb >= 50 { 4000 } else { 1000 }));
    println!(
        "({mb} MB を開くまで約 {:.1} s)",
        t0.elapsed().as_secs_f64() - if mb >= 50 { 4.0 } else { 1.0 }
    );
    let mut v = Vec::new();
    let mut save_ms = Vec::new();
    for _ in 0..(if mb >= 50 { 5 } else { 40 }) {
        t.send(b"a"); // 変更して dirty にする
        thread::sleep(Duration::from_millis(100));
        let s0 = Instant::now();
        t.send(b"\x13"); // Ctrl+S
        // 保存が終わる (変更マークが消える) まで、カーソル移動 (文書を変えない) の反映を測る
        while t.saving.load(Ordering::Acquire) && s0.elapsed() < Duration::from_secs(60) {
            v.push(t.move_latency());
            thread::sleep(Duration::from_millis(5));
        }
        save_ms.push(s0.elapsed());
    }
    println!("{id} 保存ジョブ ({mb} MB) の完了まで (参考値): {save_ms:?}");
    if v.is_empty() {
        println!("{id}: 保存の間に計測できた入力がありません (保存が速すぎる)");
    } else {
        let cid = format!("{id}c");
        let cid = if traced { cid.as_str() } else { id };
        report(
            cid,
            "保存中のカーソル移動 → 画面 (端末込み)",
            v,
            json,
            quick,
        );
    }
    if traced {
        // 判定に使う値: 保存中に送ったカーソル移動 (→) の、入力の読取完了 → 描画の write
        const VK_RIGHT: u64 = 0x27;
        t.send(b"\x11"); // Ctrl+Q (保存は終わっている)
        assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
        let spans: Vec<Duration> = read_spans(&trace)
            .into_iter()
            .filter(|s| s.name == "input.to_flush" && s.vk == Some(VK_RIGHT))
            .map(|s| ns_dur(s.end_ns - s.start_ns))
            .collect();
        if spans.is_empty() {
            println!("{id}: 記録された区間がありません");
        } else {
            report(
                id,
                "保存中のカーソル移動 (入力の読取完了 → 描画の write)",
                spans,
                json,
                quick,
            );
        }
    }
}

/// `mb` MB の文書を開いて全選択し、`Ctrl+C` の間と後にカーソルを左右に動かす。キー入力の判定区間 (入力の読取完了 → 描画の `write`)。
/// 60 MB は文字列化とシステムのクリップボードへの書込を含む。100 MB は上限 (64 MiB) を超えるので内部レジスタだけ (FR-205 AC-4)。
fn clip_window(dir: &Path, mb: usize, id: &str, json: bool, quick: bool) {
    const VK_LEFT: u64 = 0x25;
    const VK_RIGHT: u64 = 0x27;
    let path = make_big(dir, &format!("big_{mb}mb.txt"), mb);
    let trace = dir.join(format!("clip-{mb}.jsonl"));
    let (mut t, _) = Term::start(&[path.to_str().unwrap()], "quick brown", Some(&trace));
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(if mb >= 50 { 4000 } else { 1000 }));
    let rounds = if quick { 3 } else { 10 };
    let mut keys = 0;
    for _ in 0..rounds {
        t.send(b"\x01"); // Ctrl+A
        thread::sleep(Duration::from_millis(100));
        t.send(b"\x03"); // Ctrl+C
        // コピーの間 (文字列化・書込) に、30 ms ごとに左右へ動かす
        for i in 0..60 {
            t.send(if i % 2 == 0 { b"\x1b[C" } else { b"\x1b[D" });
            keys += 1;
            thread::sleep(Duration::from_millis(30));
        }
    }
    let _ = keys;
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Duration> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && matches!(s.vk, Some(VK_LEFT | VK_RIGHT)))
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect();
    let _ = std::fs::remove_file(&trace);
    report(
        id,
        &format!("{mb} MB の全選択のコピー中のキー入力 (入力の読取完了 → 描画の write)"),
        spans,
        json,
        quick,
    );
}

/// スワップの書出し中のキー入力 (NFR-307: 書出しは UI を止めない)。`mb` MB (64 MiB 以下) の文書を開いて 1 文字入れ (dirty)、
/// 続けて 30 ms ごとにカーソルを左右へ動かす。最後の入力から約 2 秒後に全文のスワップが書かれ、その間のキー入力を測る
/// (入力の読取完了 → 描画の `write`)。書き終えたらまた 1 文字入れ、最短 10 秒の間隔で次の書出しを起こす。
fn swap_window(dir: &Path, mb: usize, id: &str, json: bool, quick: bool) {
    const VK_LEFT: u64 = 0x25;
    const VK_RIGHT: u64 = 0x27;
    let path = make_big(dir, &format!("big_{mb}mb.txt"), mb);
    let trace = dir.join(format!("swap-{mb}.jsonl"));
    let (mut t, _) = Term::start(&[path.to_str().unwrap()], "quick brown", Some(&trace));
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(4000));
    let rounds = if quick { 2 } else { 5 };
    for _ in 0..rounds {
        t.send(b"a"); // 変更して dirty にする (最後の入力から 2 秒後にスワップを書く)
        // 書出しの前後を含めて 12 秒、30 ms ごとに左右へ動かす (前の書出しから 10 秒以上空く)
        for i in 0..400 {
            t.send(if i % 2 == 0 { b"\x1b[C" } else { b"\x1b[D" });
            thread::sleep(Duration::from_millis(30));
        }
    }
    t.send(b"\x11"); // Ctrl+Q (未保存の確認が出る)
    thread::sleep(Duration::from_millis(300));
    t.send(b"d"); // 破棄して終了
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Duration> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && matches!(s.vk, Some(VK_LEFT | VK_RIGHT)))
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect();
    let _ = std::fs::remove_file(&trace);
    report(
        id,
        &format!("{mb} MB の文書のスワップ書出し中のキー入力 (入力の読取完了 → 描画の write)"),
        spans,
        json,
        quick,
    );
}

/// パスを入力して開くプロンプト (`file.open`) を出す。v0.5 の M31 の段 6 で `Ctrl+O` はファインダに移ったので、パレットから
/// 実行する (`Ctrl+P` → `file.open` → `Enter`)。区間は後の `Enter` (パスの確定) から測るので、出し方は区間に入らない。
fn open_prompt(t: &mut Term) {
    t.send(b"\x10"); // Ctrl+P
    thread::sleep(Duration::from_millis(80));
    t.send(b"file.open");
    thread::sleep(Duration::from_millis(60));
    t.send(b"\r");
    thread::sleep(Duration::from_millis(80));
}
/// 「開く → 進捗」(01 §3.0.1): パスを入力して開くプロンプト (`file.open`) → パス → `Enter` の、`Enter` の読取完了 → 進捗を含む最初の Frame の `write`。
/// 2 つのファイルを交互に開く (同じファイルの再読込と区別するため)。
fn open_progress(dir: &Path, a: &Path, b: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    const VK_ENTER: u64 = 0x0D;
    let trace = dir.join("open.jsonl");
    let (mut t, _) = Term::start(&[], "", Some(&trace));
    t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
    for i in 0..runs + warmup {
        let p = if i % 2 == 0 { a } else { b };
        open_prompt(&mut t);
        t.send(p.to_str().unwrap().as_bytes());
        thread::sleep(Duration::from_millis(60));
        t.send(b"\r");
        // 読込が始まって終わるまで待つ (小さいファイルは見逃すので、待ちは上限つき)
        let w = Instant::now();
        while !t.loading.load(Ordering::Acquire) && w.elapsed() < Duration::from_millis(400) {
            thread::sleep(Duration::from_millis(2));
        }
        let w = Instant::now();
        while t.loading.load(Ordering::Acquire) && w.elapsed() < WAIT {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(150));
        // 開いている文書を開き直すと切り替えになり読み込まない (複数の文書、v0.2)。毎回閉じて次を読み込ませる
        t.send(b"\x17"); // Ctrl+W
        thread::sleep(Duration::from_millis(150));
    }
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "open.progress" && s.vk == Some(VK_ENTER))
        .collect();
    let _ = std::fs::remove_file(&trace);
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// `make_big` と同じ行を `Shift_JIS` で書いた `mb` MB 以上のファイル (BM-104v-100m-sjis)。同じ名前で作り直さない。
fn make_big_sjis(dir: &Path, name: &str, mb: usize) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        let line = "0123456789 the quick brown fox 日本語の行です。0123456789\n";
        let (enc, _, unmappable) = encoding_rs::SHIFT_JIS.encode(line);
        assert!(!unmappable, "Shift_JIS で書けない文字");
        let big = enc.repeat(mb * 1024 * 1024 / enc.len() + 1);
        std::fs::write(&path, &big).expect("大きいファイル");
    }
    path
}

/// 1 回の「開く → 先頭の表示」(BM-104v) の結果: 区間と、先行表示の先頭だったか (`open.partial` の印)。
struct HeadRun {
    dur: Duration,
    partial: bool,
}

/// BM-104v (01 FR-122 AC-2、09 §5.2、03 §9.2.1 の「計測」): パスを入力して開くプロンプト → パス → `Enter` の、`Enter` の読取完了 → 文書の先頭部分を
/// 含む最初の Frame の `write` (先行表示の先頭。先に読み終えたら全文の最初の Frame)。区間の記録 `open.content` で測り、
/// 同じ区間に印 `open.partial` があれば先行表示の回と数える。2 つのファイルを交互に開き、読み終えるまで待ってから閉じる
/// (BM-104p と同じ。開いている文書を開き直すと切り替えになり読み込まない)。
fn open_head(dir: &Path, a: &Path, b: &Path, runs: usize, warmup: usize) -> Vec<HeadRun> {
    const VK_ENTER: u64 = 0x0D;
    let trace = dir.join("open-head.jsonl");
    let (mut t, _) = Term::start(&[], "", Some(&trace));
    t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
    for i in 0..runs + warmup {
        let p = if i % 2 == 0 { a } else { b };
        open_prompt(&mut t);
        t.send(p.to_str().unwrap().as_bytes());
        thread::sleep(Duration::from_millis(60));
        t.send(b"\r");
        // 読込が始まって (進捗か先頭のみの表示) 終わるまで待つ
        let w = Instant::now();
        while !t.loading.load(Ordering::Acquire) && w.elapsed() < Duration::from_millis(400) {
            thread::sleep(Duration::from_millis(2));
        }
        let w = Instant::now();
        while t.loading.load(Ordering::Acquire) && w.elapsed() < WAIT {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(150));
        t.send(b"\x17"); // Ctrl+W
        thread::sleep(Duration::from_millis(150));
    }
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans = read_spans(&trace);
    let _ = std::fs::remove_file(&trace);
    let partial_starts: Vec<u64> = spans
        .iter()
        .filter(|s| s.name == "open.partial" && s.vk == Some(VK_ENTER))
        .map(|s| s.start_ns)
        .collect();
    let heads: Vec<&Span> = spans
        .iter()
        .filter(|s| s.name == "open.content" && s.vk == Some(VK_ENTER))
        .collect();
    assert_eq!(
        heads.len(),
        runs + warmup,
        "open.content の数が開いた回数と違います"
    );
    heads
        .into_iter()
        .skip(warmup)
        .map(|s| HeadRun {
            dur: ns_dur(s.end_ns - s.start_ns),
            partial: partial_starts.contains(&s.start_ns),
        })
        .collect()
}

/// BM-104v の結果を出す (区間の統計に、先行表示だった回の数と回ごとの値を添える)。
fn report_head(id: &str, label: &str, v: &[HeadRun], json: bool, quick: bool) {
    let partial = v.iter().filter(|r| r.partial).count();
    let samples: Vec<String> = v.iter().map(|r| format!("{:.2}", ms(r.dur))).collect();
    let flags: Vec<&str> = v
        .iter()
        .map(|r| if r.partial { "1" } else { "0" })
        .collect();
    report_with(
        id,
        label,
        v.iter().map(|r| r.dur).collect(),
        json,
        quick,
        &format!(
            ",\"partial_runs\":{partial},\"samples_ms\":[{}],\"samples_partial\":[{}]",
            samples.join(","),
            flags.join(",")
        ),
        &format!(
            " (先行表示 {partial} / {} 回。回ごと: {})",
            v.len(),
            v.iter()
                .map(|r| format!("{:.0}{}", ms(r.dur), if r.partial { "p" } else { "" }))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    );
}

/// 平均の行長が約 80 バイトの UTF-8 (ASCII と日本語の行が 1:2。`eve-platform` の `bm_104_202` の BM-104-100m と同じ行の並び)
/// を `mb` MB 以上。BM-120-100m の入力 (09 §5.2)。同じ名前で作り直さない。
fn make_corpus_80(dir: &Path, name: &str, mb: usize) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        let bytes = mb * 1024 * 1024;
        let mut out = String::with_capacity(bytes + 128);
        let mut i = 0u64;
        while out.len() < bytes {
            if i.is_multiple_of(3) {
                out.push_str(&format!(
                    "{i:08} 日本語の行です。テキストエディタの試験データ。0123456789\n"
                ));
            } else {
                out.push_str(&format!(
                    "{i:08} the quick brown fox jumps over the lazy dog 0123456789 abcdef\n"
                ));
            }
            i += 1;
        }
        std::fs::write(&path, &out).expect("BM-120 の入力");
    }
    path
}

/// BM-120 のパイプの書き手 (`cmd` のパイプの左側として、この計測の実行ファイル自身を `--pipe-writer <file>` で起こす)。
/// ファイルを 1 MiB ずつ標準出力 (パイプ) へ書き、書き終えたら終わる (パイプが閉じて、読み手は EOF になる)。読み手が先に
/// 閉じた (書込の失敗) ときも黙って終わる (書き手が止まり続けない)。
fn pipe_writer(path: &Path) {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return;
    };
    let mut out = std::io::stdout().lock();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if out.write_all(&buf[..n]).is_err() {
            return;
        }
    }
    let _ = out.flush();
}

/// `cmd /c` の行に置くパスを `\` 区切りにそろえる。cargo 1.100 は計測の実行ファイルを
/// `target\release\build\evoeditor/<hash>\out\…` のように `/` 混じりのパスに置き、`cmd` は `/` 以降をスイッチと読む
/// (`'C:' は、内部コマンドまたは外部コマンド…` で止まる)。
#[cfg(windows)]
fn cmd_path(p: &str) -> String {
    p.replace('/', "\\")
}

/// `cmd /c` の行にそのまま置けるパスか (空白・引用符・`/`・`cmd` の特殊文字を含まない。含むと引数の区切りやスイッチが変わる)。
/// `/` は `cmd_path` で `\` にそろえてから確かめる (残っていれば黙って壊れるので拒む)。
#[cfg(windows)]
fn cmd_safe(p: &str) -> bool {
    !p.is_empty() && !p.chars().any(|c| " \t\"&|<>^%()!/".contains(c))
}

/// 起動 (`main` 入口) → 読み終えた文書の最初の Frame の `write` (区間の記録 `startup.first_loaded`)。
/// 子 (`cmd` または `evoeditor`) を起こし、文書の先頭の目印が出て読込の表示が消えたら終了させて、記録を読む。
/// `dirty`: 読み終えた文書が変更あり (標準入力の文書。03 §9.2.2 の「変更あり」) で、終了で未保存の確認が出る。
#[cfg(windows)]
fn startup_loaded(t: Term, trace: &Path, dirty: bool) -> Duration {
    t.wait("読み終えた文書", || {
        t.marker.load(Ordering::Acquire) && !t.loading.load(Ordering::Acquire)
    });
    let mut t = t;
    t.send(b"\x11"); // Ctrl+Q
    if dirty {
        // 未保存の確認 (FR-107) で破棄 (d) する
        t.wait("未保存の確認", || {
            t.parser
                .lock()
                .unwrap()
                .screen()
                .contents()
                .contains("破棄")
        });
        t.send(b"d");
    }
    let code = t.wait_exit(WAIT);
    assert_eq!(code, Some(0), "正常に終了しません");
    let spans = read_spans(trace);
    let _ = std::fs::remove_file(trace);
    let hit = spans
        .iter()
        .find(|s| s.name == "startup.first_loaded")
        .expect("startup.first_loaded の記録がありません");
    ns_dur(hit.end_ns - hit.start_ns)
}

/// BM-104-100m と同じ手順 (`eve-platform` の `bm_104_202`: 実ファイルを core の読込ジョブ `run_job` で開く → 完了。
/// 時計は止めたまま (先行表示を出さない)) で、`path` を 1 回開く時間。BM-120 の比べる相手を同じ回の中で測るために置く。
#[cfg(windows)]
fn open_job(path: &Path) -> Duration {
    use eve_core::{
        CancelToken, Clock, FsPath, JobKind, JobPorts, JobRequest, JobResult, OpenOptions, Tick,
        run_job,
    };
    use eve_platform::dirs::{Dirs, WinPaths};
    use eve_platform::fs::WinFs;
    use eve_platform::path::PathCtx;
    use eve_view::{JobId, Revision};

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> Tick {
            Tick(0)
        }
    }
    let ports = JobPorts {
        stdin: None,
        fs: Arc::new(WinFs::default()),
        clock: Arc::new(FixedClock),
        paths: Arc::new(WinPaths::new(
            Dirs::resolve(&|_| None),
            PathCtx {
                cwd: "C:\\".to_owned(),
                home: None,
            },
        )),
    };
    let req = JobRequest {
        id: JobId(1),
        doc: None,
        base: Revision(0),
        kind: JobKind::Open {
            path: FsPath::new(path.to_path_buf()),
            opts: OpenOptions::default(),
            known_ids: Vec::new(),
        },
    };
    let mut out = Vec::new();
    let t = Instant::now();
    assert!(run_job(req, &ports, &CancelToken::new(), &mut |r| out.push(r)).is_done());
    let d = t.elapsed();
    let body = out.pop().expect("結果がある").body;
    assert!(
        matches!(body, JobResult::Complete { .. }),
        "BM-104-100m の手順で開けませんでした"
    );
    drop(body);
    d
}

/// BM-120 の回ごとの値: 標準入力の起動・BM-104-100m の手順・起動時のパスで開く起動。
#[cfg(windows)]
struct StdinRounds {
    stdin: Vec<Duration>,
    open: Vec<Duration>,
    file: Vec<Duration>,
}

/// BM-120-100m (09 §5.2、03 §9.2.2): 1 回ごとに次の 3 つを続けて測る (この機械は速さの状態が時間で変わるので、比は
/// 同じ回の組から出す)。ウォームアップの `warmup` 回は捨てる (ファイルを OS のキャッシュに載せる)。
/// 1. 標準入力: `cmd /d /c <この実行ファイル> --pipe-writer <file> | evoeditor -` (パイプの書き手は計測の側が用意する)。
/// 2. BM-104-100m の手順 (`open_job`)。
/// 3. 起動時のパス: `evoeditor <file>` (1 と同じ区間。差がパイプの経路の分)。
#[cfg(windows)]
fn stdin_rounds(dir: &Path, file: &Path, runs: usize, warmup: usize) -> StdinRounds {
    let me = std::env::current_exe().expect("計測の実行ファイル");
    let me = cmd_path(me.to_str().expect("計測の実行ファイルのパス"));
    let file_s = cmd_path(file.to_str().expect("入力のパス"));
    let exe = cmd_path(EXE);
    let (me, file_s, exe) = (me.as_str(), file_s.as_str(), exe.as_str());
    for p in [me, file_s, exe] {
        assert!(
            cmd_safe(p),
            "cmd の行に置けないパスです (空白・引用符・特殊文字を含まない場所で測ってください): {p}"
        );
    }
    let mut r = StdinRounds {
        stdin: Vec::new(),
        open: Vec::new(),
        file: Vec::new(),
    };
    for i in 0..runs + warmup {
        let trace = dir.join(format!("stdin-{i}.jsonl"));
        let (t, _) = Term::start_exe(
            "cmd.exe",
            &["/d", "/c", me, "--pipe-writer", file_s, "|", exe, "-"],
            "00000000",
            Some(&trace),
            &[],
        );
        let s = startup_loaded(t, &trace, true);
        let o = open_job(file);
        let trace = dir.join(format!("file-{i}.jsonl"));
        let (t, _) = Term::start(&[file_s], "00000000", Some(&trace));
        let f = startup_loaded(t, &trace, false);
        if i >= warmup {
            r.stdin.push(s);
            r.open.push(o);
            r.file.push(f);
        }
    }
    r
}

/// 中央値 (`percentile` の 0.5)。
#[cfg(windows)]
fn median(v: &[Duration]) -> Duration {
    let mut v = v.to_vec();
    v.sort();
    percentile(&v, 0.5)
}

/// 組ごとの比 `a[i] / b[i]` の中央値。
#[cfg(windows)]
fn pair_ratio(a: &[Duration], b: &[Duration]) -> f64 {
    let mut r: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(x, y)| x.as_secs_f64() / y.as_secs_f64())
        .collect();
    r.sort_by(f64::total_cmp);
    r[((r.len() as f64 - 1.0) * 0.5).round() as usize]
}

/// BM-120-100m の結果を出す (区間の統計に、比べる相手の p50 と回ごとの値、組ごとの比の中央値を添える)。
#[cfg(windows)]
fn report_stdin(r: &StdinRounds, json: bool, quick: bool) {
    let list = |v: &[Duration]| {
        v.iter()
            .map(|d| format!("{:.2}", ms(*d)))
            .collect::<Vec<_>>()
            .join(",")
    };
    let (open_p50, file_p50) = (ms(median(&r.open)), ms(median(&r.file)));
    let (ratio, ratio_file) = (pair_ratio(&r.stdin, &r.open), pair_ratio(&r.stdin, &r.file));
    report_with(
        "BM-120-100m",
        "標準入力の起動 (cmd | evoeditor -、UTF-8 100 MB。main 入口 → 読み終えた文書の最初の Frame の write。30 回)",
        r.stdin.clone(),
        json,
        quick,
        &format!(
            ",\"samples_ms\":[{}],\"pair_id\":\"BM-104-100m\",\"pair_p50_ms\":{open_p50:.2},\"pair_samples_ms\":[{}],\"ratio_bm104\":{ratio:.3},\"file_p50_ms\":{file_p50:.2},\"file_samples_ms\":[{}],\"ratio_file\":{ratio_file:.3}",
            list(&r.stdin),
            list(&r.open),
            list(&r.file)
        ),
        &format!(
            " (同じ回の BM-104-100m の手順 p50 {open_p50:.2} ms、比 {ratio:.2} / 起動時のパス p50 {file_p50:.2} ms、比 {ratio_file:.2}。比は組ごとの比の中央値)"
        ),
    );
}

/// 「リサイズ → 再描画」(01 §3.0.1): ウィンドウの大きさを 50 ms ごとに変え、最後のリサイズイベントの読取完了 → 新しい大きさの Frame の `write`。
fn resize_redraw(dir: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    let trace = dir.join("resize.jsonl");
    let (mut t, _) = Term::start(&[], "", Some(&trace));
    t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
    for i in 0..runs + warmup {
        let (cols, rows) = if i % 2 == 0 { (100, 30) } else { (120, 40) };
        t.resize(cols, rows);
        thread::sleep(Duration::from_millis(50));
    }
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "resize.to_flush")
        .collect();
    let _ = std::fs::remove_file(&trace);
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// アイドル時のメモリ (最初の Frame の 10 秒後の Private Bytes) と CPU (その後 `cpu_secs` 秒間の使用率)。PowerShell で読む。
fn idle_stats(dir: &Path, cpu_secs: u64) -> (u64, f64) {
    let (t, _) = Term::start(&[], "", None);
    t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
    thread::sleep(Duration::from_secs(10));
    let pid = t.child.process_id().expect("pid");
    let (mem, cpu0) = proc_stat(pid);
    thread::sleep(Duration::from_secs(cpu_secs));
    let (_, cpu1) = proc_stat(pid);
    let _ = dir;
    (mem, (cpu1 - cpu0) / cpu_secs as f64 * 100.0)
}

/// 監視するディレクトリ `n` 個に 1 つずつファイルを置き、そのパスを返す (`<dir>/<tag>/d<i>/<tag><i>.txt`)。
fn watch_files(dir: &Path, tag: &str, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let d = dir.join(tag).join(format!("d{i}"));
            std::fs::create_dir_all(&d).expect("ディレクトリ");
            let f = d.join(format!("{tag}{i}.txt"));
            std::fs::write(&f, format!("{tag} {i}\n")).expect("書く");
            f
        })
        .collect()
}

/// BM-204w の参考の記録: 計測の間の、対象のプロセスの起床の回数 (1 秒あたり)。
enum Wakeups {
    /// 1 秒あたりの回数。
    PerSec(f64),
    /// 測れなかった (理由)。失敗にしない。
    Unmeasured(String),
}

impl Wakeups {
    /// JSON の行へ足す項目 (`,"k":v` の形)。
    fn json(&self) -> String {
        match self {
            Wakeups::PerSec(v) => format!(",\"wakeups_per_s\":{v:.2}"),
            Wakeups::Unmeasured(why) => {
                format!(",\"wakeups\":\"未測定\",\"wakeups_why\":{why:?}")
            }
        }
    }

    /// 文の行へ足す説明。
    fn text(&self) -> String {
        match self {
            Wakeups::PerSec(v) => format!("、起床 (参考) {v:.2} 回/秒"),
            Wakeups::Unmeasured(why) => format!("、起床 (参考) 未測定 ({why})"),
        }
    }
}

/// Windows: 対象のプロセスのスレッドの文脈切替の累積 (`Win32_PerfRawData_PerfProc_Thread` の `ContextSwitchesPersec` の生の値の
/// 合計。S-24 の測り方)。PowerShell で読む (既存の `proc_stat` と同じ手段。新しい依存は足さない)。
#[cfg(windows)]
fn context_switches(pid: u32) -> Result<u64, String> {
    let script = format!(
        "$s = (Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter 'IDProcess={pid}' | Measure-Object ContextSwitchesPersec -Sum).Sum; if ($null -eq $s) {{ 'none' }} else {{ [uint64]$s }}"
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| format!("powershell を起こせない: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .parse()
        .map_err(|_| format!("文脈切替の数を読めない: {:?}", text.trim()))
}

/// 起床の回数の計測 (CPU 時間の読みの間に挟む)。Windows は文脈切替の累積の差。
#[cfg(windows)]
struct WakeProbe(Result<(u64, Instant), String>);

#[cfg(windows)]
impl WakeProbe {
    fn start(pid: u32, _secs: u64) -> WakeProbe {
        WakeProbe(context_switches(pid).map(|c| (c, Instant::now())))
    }

    fn finish(self, pid: u32) -> Wakeups {
        match self.0 {
            Err(why) => Wakeups::Unmeasured(why),
            Ok((c0, t0)) => match context_switches(pid) {
                Ok(c1) if c1 >= c0 => {
                    Wakeups::PerSec((c1 - c0) as f64 / t0.elapsed().as_secs_f64())
                }
                Ok(_) => Wakeups::Unmeasured("スレッドの終了で累積が減った".to_owned()),
                Err(why) => Wakeups::Unmeasured(why),
            },
        }
    }
}

/// Linux など: `strace -c -f -p <pid>` を計測の間だけ付けて、起床に当たる呼び出し (futex・epoll・poll・select・nanosleep) の
/// 回数を数える。`strace` が無い・付けられないときは「未測定」。
#[cfg(not(windows))]
struct WakeProbe(Result<(std::process::Child, u64), String>);

#[cfg(not(windows))]
impl WakeProbe {
    fn start(pid: u32, secs: u64) -> WakeProbe {
        let spawned = std::process::Command::new("strace")
            .args(["-c", "-f", "-p", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map(|c| (c, secs))
            .map_err(|e| format!("strace を起こせない: {e}"));
        WakeProbe(spawned)
    }

    fn finish(self, _pid: u32) -> Wakeups {
        use std::io::Read;
        const WAKE: [&str; 10] = [
            "futex",
            "epoll_wait",
            "epoll_pwait",
            "epoll_pwait2",
            "poll",
            "ppoll",
            "select",
            "pselect6",
            "nanosleep",
            "clock_nanosleep",
        ];
        let (mut child, secs) = match self.0 {
            Ok(v) => v,
            Err(why) => return Wakeups::Unmeasured(why),
        };
        // SIGINT で strace に集計を出させる (`kill` コマンド経由。unsafe を使わない)
        let _ = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status();
        let mut text = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut text);
        }
        let _ = child.wait();
        if !text.contains("syscall") {
            return Wakeups::Unmeasured(format!(
                "strace の集計が無い: {}",
                text.lines().next().unwrap_or("")
            ));
        }
        // 列: % time, seconds, usecs/call, calls, [errors,] syscall
        let calls: u64 = text
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                let name = f.last()?;
                if !WAKE.contains(name) {
                    return None;
                }
                f.get(3)?.parse::<u64>().ok()
            })
            .sum();
        Wakeups::PerSec(calls as f64 / secs as f64)
    }
}

/// BM-204w: 別々のディレクトリの 10 個のファイルを開いて (監視は 10 個の親ディレクトリ、05 §12.2)、最初の Frame の 10 秒後から
/// `cpu_secs` 秒間の CPU 使用率 (%) と、同じ間の起床の回数 (参考)。
fn idle_watch_cpu(dir: &Path, cpu_secs: u64) -> (f64, Wakeups) {
    let files = watch_files(dir, "w204", 10);
    let args: Vec<&str> = files.iter().map(|f| f.to_str().expect("パス")).collect();
    let (t, _) = Term::start(&args, "", None);
    t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
    thread::sleep(Duration::from_secs(10));
    let pid = t.child.process_id().expect("pid");
    let (_, cpu0) = proc_stat(pid);
    let probe = WakeProbe::start(pid, cpu_secs);
    thread::sleep(Duration::from_secs(cpu_secs));
    let wakeups = probe.finish(pid);
    let (_, cpu1) = proc_stat(pid);
    ((cpu1 - cpu0) / cpu_secs as f64 * 100.0, wakeups)
}

/// BM-117w (参考): 10 個のファイルを開き (表示は最初の 1 つ)、表示していない文書のファイルを外部で書いてから、その文書の
/// 外部変更の知らせ (`info.external.changed`。バッファ一覧の印と同じ照合の結果で出る) が画面に出るまで (端末込み)。待ち合わせの
/// 100 ms を含む。回ごとに、前の知らせを打鍵で消してから書く。
fn watch_notice_latency(dir: &Path, n: usize) -> Vec<Duration> {
    let files = watch_files(dir, "w117", 10);
    let args: Vec<&str> = files.iter().map(|f| f.to_str().expect("パス")).collect();
    let screen = |t: &Term| t.parser.lock().unwrap().screen().contents();
    let mut out = Vec::with_capacity(n);
    // 印の付いた文書は 2 度目の変更で知らせない (WATCH-7) ので、表示していない 9 個を 1 度ずつ書いたら起動し直す
    let per = files.len() - 1;
    let mut term: Option<Term> = None;
    for r in 0..n {
        if r % per == 0 {
            drop(term.take());
            let (t, _) = Term::start(&args, "", None);
            t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
            // 監視の登録 (io の作業) が済むまで待つ
            thread::sleep(Duration::from_secs(2));
            term = Some(t);
        }
        let t = term.as_mut().expect("端末");
        let k = 1 + r % per;
        // 前の知らせ (情報) を次の打鍵で消す (→ は本文を変えない)
        t.send(b"\x1b[C");
        t.wait("知らせが消える", || {
            !screen(t).contains("外部で変更されました")
        });
        thread::sleep(Duration::from_millis(200));
        let want = format!("w117{k}.txt が外部で変更されました");
        let start = Instant::now();
        std::fs::write(&files[k], format!("w117 {k} run {r}\n")).expect("書く");
        t.wait("外部変更の知らせ", || screen(t).contains(&want));
        out.push(start.elapsed());
    }
    out
}

/// BM-117w-search (参考): BM-117w と同じ測り方を、10 万ファイルの木 `tree` で横断検索を走らせている間にする。回ごとに、
/// 一致しない語で横断検索を始め (検索中の表示が出るまで待つ)、外部で書き、知らせが画面に出た同じ Frame にまだ検索中の表示が
/// あることを確かめる。検索が先に終わっていた回は数えない (数えなかった回数も返す。多すぎれば失敗)。
fn watch_notice_latency_search(dir: &Path, tree: &Path, n: usize) -> (Vec<Duration>, usize) {
    let files = watch_files(dir, "w117s", 10);
    let tree_s = tree.to_str().expect("木のパス");
    let mut args: Vec<&str> = vec!["--workspace", tree_s];
    args.extend(files.iter().map(|f| f.to_str().expect("パス")));
    let screen = |t: &Term| t.parser.lock().unwrap().screen().contents();
    let mut out = Vec::with_capacity(n);
    let mut skipped = 0usize;
    // 印の付いた文書は 2 度目の変更で知らせない (WATCH-7) ので、表示していない 9 個を 1 度ずつ書いたら起動し直す
    let per = files.len() - 1;
    let mut term: Option<Term> = None;
    let mut used = per;
    while out.len() < n {
        assert!(
            skipped <= n * 2,
            "検索が先に終わる回が多すぎる ({skipped} 回)。木が小さい"
        );
        if used == per {
            drop(term.take());
            let (t, _) = Term::start(&args, "", None);
            t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
            // 監視の登録 (io の作業) が済むまで待つ
            thread::sleep(Duration::from_secs(2));
            term = Some(t);
            used = 0;
        }
        let t = term.as_mut().expect("端末");
        // 横断検索を開き、一致しない語を入れる (全件の走査が走り続ける)
        t.send(b"\x0b");
        thread::sleep(Duration::from_millis(150));
        t.send(b"f");
        t.wait("横断検索のオーバーレイ", || {
            screen(t).contains("ワークスペースを検索 [Aa")
        });
        t.send(b"zqxj");
        let started = Instant::now();
        let mut running = false;
        while started.elapsed() < Duration::from_secs(10) {
            if screen(t).contains("検索中") {
                running = true;
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        if running {
            let k = 1 + used;
            used += 1;
            let want = format!("w117s{k}.txt が外部で変更されました");
            let start = Instant::now();
            std::fs::write(&files[k], format!("w117s {k} run {}\n", out.len())).expect("書く");
            let snap = loop {
                let s = screen(t);
                if s.contains(&want) {
                    break s;
                }
                assert!(
                    start.elapsed() < WAIT,
                    "待っても外部変更の知らせにならない。画面:\n{s}"
                );
                thread::sleep(Duration::from_millis(1));
            };
            let d = start.elapsed();
            // 知らせの出た Frame にまだ検索中の表示がある = 検索を走らせている間に届いた知らせ
            if snap.contains("検索中") {
                out.push(d);
            } else {
                skipped += 1;
            }
        } else {
            // 書く前に検索が終わっていた (書かないので文書の印は使わない)
            skipped += 1;
        }
        // 検索を取り消して閉じる (次の回は開き直す)
        t.send(b"\x1b");
        thread::sleep(Duration::from_millis(300));
    }
    (out, skipped)
}

/// (Private Bytes, 累積の CPU 時間 (秒))。
fn proc_stat(pid: u32) -> (u64, f64) {
    let script = format!(
        "$p = Get-Process -Id {pid}; \"$($p.PrivateMemorySize64) $($p.TotalProcessorTime.TotalSeconds)\""
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut it = text.split_whitespace();
    let mem = it.next().and_then(|v| v.parse().ok()).expect("メモリ");
    let cpu = it.next().and_then(|v| v.parse().ok()).expect("CPU");
    (mem, cpu)
}

/// 100 MB の文書の検索バーで文字を打ち続け (1 文字ごとに全件の検索が走る)、その間のキー入力の判定区間 (FR-404 AC-1)。
/// BM-103b-search-1m: 1 MB の文書で検索バーを開き、検索欄に `o` と `BackSpace` を交互に 30 ms ごとに打つ。`o` のたびに
/// 一致 (画面の中に多数) を強調し直す。測るのは `o` の打鍵 (入力の読取完了 → 描画の write)。NFR-103 の条件から外した
/// 「検索一致のハイライト有効」の代わりに、検索欄への入力の遅延を別に測る (docs/review/v0.3-findings.md の §3.3 の 1、2026-11-05 PO)。
/// `regex` なら正規表現のモード (`Ctrl+K X`) で同じことをする (BM-103b-search-1m-regex。照合器のコンパイルを含む経路)。
fn search_typing_1m(
    dir: &Path,
    file: &Path,
    runs: usize,
    warmup: usize,
    regex: bool,
) -> Vec<Duration> {
    const VK_O: u64 = 0x4F;
    let trace = dir.join(if regex {
        "search1m-re.jsonl"
    } else {
        "search1m.jsonl"
    });
    let (mut t, _) = Term::start(&[file.to_str().unwrap()], "00000000", Some(&trace));
    t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
    t.send(b"\x06"); // Ctrl+F
    thread::sleep(Duration::from_millis(300));
    if regex {
        t.send(b"\x0bx"); // Ctrl+K X (search.toggle_regex)
        thread::sleep(Duration::from_millis(300));
    }
    for _ in 0..runs + warmup {
        t.send(b"o");
        thread::sleep(Duration::from_millis(30));
        t.send(b"\x7f"); // BackSpace
        thread::sleep(Duration::from_millis(30));
    }
    t.send(b"\x1b"); // 検索バーを閉じる
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk == Some(VK_O))
        .collect();
    let _ = std::fs::remove_file(&trace);
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// BM-103b-search-multiline-1m (v0.4 の M24、09 §5.2): `BM-103b-search-1m-regex` と同じ文書と打鍵の間隔で、正規表現のモードの
/// 検索欄に行をまたぐパターン `9\n` を入れた後、`0` と `BackSpace` を交互に打つ。`9\n0` と `9\n` は文書の行の境目ごとに一致し
/// (画面の中に多数)、可視範囲の強調を k 行前からの同期検索で作り直す (03 §12.3.1 の「可視範囲の強調」)。測るのは `0` の打鍵。
fn search_typing_multiline_1m(
    dir: &Path,
    file: &Path,
    runs: usize,
    warmup: usize,
) -> Vec<Duration> {
    const VK_0: u64 = 0x30;
    let trace = dir.join("search1m-ml.jsonl");
    let (mut t, _) = Term::start(&[file.to_str().unwrap()], "00000000", Some(&trace));
    t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
    t.send(b"\x06"); // Ctrl+F
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x0bx"); // Ctrl+K X (search.toggle_regex)
    thread::sleep(Duration::from_millis(300));
    t.send(b"9\\n");
    thread::sleep(Duration::from_millis(300));
    for _ in 0..runs + warmup {
        t.send(b"0");
        thread::sleep(Duration::from_millis(30));
        t.send(b"\x7f"); // BackSpace
        thread::sleep(Duration::from_millis(30));
    }
    t.send(b"\x1b"); // 検索バーを閉じる
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    // `9` (0x39) は前置きなので数えない
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk == Some(VK_0))
        .collect();
    let _ = std::fs::remove_file(&trace);
    assert!(
        spans.len() >= runs + warmup,
        "`0` の打鍵の記録が足りません ({} 件)",
        spans.len()
    );
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// BM-103b-bracket の文書 (v0.5 の M32 の段 4、09 §5.2): BM-103 のコーパス (`make_one_mb` と同じ行) を 10 MB まで繰り返し、
/// 最後の行に対応する `(` の無い `)` だけを置く (本文に括弧は無いので、`)` から前へ探す走査は 1 MiB の上限まで読む)。
/// `ja` なら、本文を `、` `。` `　` の多い日本語の行にし、最後に `」` を置く (`BM-103b-bracket-ja`。`」` の前へ探す走査は、
/// 先頭 2 バイトが同じ (E3 80) `、` `。` `　` の全部で 3 バイト目を見る)。
fn make_bracket_10m(dir: &Path, ja: bool) -> PathBuf {
    let path = dir.join(if ja {
        "bracket_10m_ja.txt"
    } else {
        "bracket_10m.txt"
    });
    if !path.exists() {
        let mut body = String::with_capacity(10 * 1024 * 1024 + 64);
        let mut i = 0u64;
        while body.len() < 10 * 1024 * 1024 {
            if ja {
                body.push_str(&format!(
                    "{i:08} 日本語の行です、全角の空白　を含み、句点で終わります。テキストエディタの試験。\n"
                ));
            } else {
                body.push_str(&format!(
                    "{i:08} the quick brown fox 日本語の行です 0123456789\n"
                ));
            }
            i += 1;
        }
        body.push(if ja { '」' } else { ')' });
        std::fs::write(&path, &body).expect("BM-103b-bracket の文書");
    }
    path
}

/// BM-103b-bracket (v0.5 の M32 の段 4、01 FR-308 AC-2): 10 MB の文書の末尾の `)` (`ja` なら `」`) の直前 (`Ctrl+End` →
/// `←`) に 30 ms ごとに `a` を打つ。カーソルの直後は閉じ括弧のままなので、打鍵ごとに対応括弧の強調が前へ 1 MiB を探す
/// (03 §5.7 の BRK-4 / BRK-5)。
fn bracket_typing(dir: &Path, runs: usize, warmup: usize, ja: bool) -> Vec<Duration> {
    const VK_A: u64 = 0x41;
    let file = make_bracket_10m(dir, ja);
    let trace = dir.join(if ja {
        "bracket-ja.jsonl"
    } else {
        "bracket.jsonl"
    });
    let (mut t, _) = Term::start(&[file.to_str().unwrap()], "00000000", Some(&trace));
    t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
    // 読込を終えてから (先行表示の間は編集できない)、文書の末尾 (Ctrl+End) から 1 つ左 (`)` の直前) へ
    thread::sleep(Duration::from_millis(1500));
    t.send(b"\x1b[1;5F");
    thread::sleep(Duration::from_millis(200));
    t.send(b"\x1b[D");
    thread::sleep(Duration::from_millis(300));
    for _ in 0..runs + warmup {
        t.send(b"a");
        thread::sleep(Duration::from_millis(30));
    }
    // 未保存の確認で破棄 (d) して終了し、記録を書き出させる
    t.send(b"\x11");
    thread::sleep(Duration::from_millis(200));
    t.send(b"d");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk == Some(VK_A))
        .collect();
    let _ = std::fs::remove_file(&trace);
    assert!(
        spans.len() >= runs + warmup,
        "`a` の打鍵の記録が足りません ({} 件)",
        spans.len()
    );
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// BM-108 の語。100 MB の文書の中ほどの 1 行にだけある (`k` `s` を含めない: 含むと行ごとに畳み込む経路になる、03 §12.4)。
const FIRST_MATCH_WORD: &str = "zebra";

/// 100 MB の文書の中ほどの 1 行にだけ `FIRST_MATCH_WORD` がある文書。
fn make_big_mid_word(dir: &Path) -> PathBuf {
    let path = dir.join("big_100mb_mid.txt");
    if !path.exists() {
        let line = "0123456789 the quick brown fox 日本語の行です。0123456789\n";
        let half = line.repeat(50 * 1024 * 1024 / line.len());
        let body = format!("{half}0123456789 the {FIRST_MATCH_WORD} line\n{half}");
        std::fs::write(&path, body).expect("大きいファイル");
    }
    path
}

/// BM-108 (01 NFR-108、09 §5.2): 100 MB を開き、先頭から検索バーで `FIRST_MATCH_WORD` と `Enter` を一度に送る。同期の検索の
/// 範囲 (1 MiB) より遠いので、単発の検索ジョブが一致を見つけて一致へ移る。`Esc` → `Ctrl+Home` で先頭に戻して繰り返す。
/// 区間は `search.first_match` (読取完了 → 一致の行が編集面に出た Frame の `write`)。
fn first_match_100m(dir: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    let path = make_big_mid_word(dir);
    let trace = dir.join("first-match.jsonl");
    let (mut t, _) = Term::start_env(
        &[path.to_str().unwrap()],
        "quick brown",
        Some(&trace),
        &[("EVE_TRACE_MATCH", FIRST_MATCH_WORD)],
    );
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(4000));
    for _ in 0..runs + warmup {
        t.send(b"\x06"); // Ctrl+F
        thread::sleep(Duration::from_millis(300));
        t.send(format!("{FIRST_MATCH_WORD}\r").as_bytes());
        thread::sleep(Duration::from_millis(700));
        t.send(b"\x1b"); // 検索バーを閉じる
        thread::sleep(Duration::from_millis(200));
        t.send(b"\x1b[1;5H"); // Ctrl+Home
        thread::sleep(Duration::from_millis(300));
    }
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    // 検索語・Enter の読取から始まる区間だけを採る (Esc / Ctrl+Home の読取の後の Frame にも語が出ていることがある)
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| {
            s.name == "search.first_match"
                && s.vk
                    .is_some_and(|v| v == 0x0D || (0x41..=0x5A).contains(&v))
        })
        .collect();
    let _ = std::fs::remove_file(&trace);
    assert!(
        spans.len() >= runs + warmup,
        "search.first_match が足りません ({} 件)",
        spans.len()
    );
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

fn search_load(dir: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    let path = make_big(dir, "big_100mb.txt", 100);
    let trace = dir.join("search.jsonl");
    let (mut t, _) = Term::start(&[path.to_str().unwrap()], "quick brown", Some(&trace));
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(4000));
    t.send(b"\x06"); // Ctrl+F
    thread::sleep(Duration::from_millis(300));
    // 一致しない文字を打つ (全件を走査する。`k` `s` を含めない: 含むと行ごとに畳み込む経路になる、03 §12.4)。30 ms ごと
    for i in 0..runs + warmup {
        let c = b"qzxjwv"[i % 6];
        t.send(&[c]);
        thread::sleep(Duration::from_millis(30));
    }
    t.send(b"\x1b"); // 検索バーを閉じる
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk.is_some_and(|v| (0x41..=0x5A).contains(&v)))
        .collect();
    let _ = std::fs::remove_file(&trace);
    spans
        .iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// BM-103b-search-multiline (v0.4 の M24、09 §5.2): `BM-103b-search` と同じく 100 MB を開き、正規表現のモードの検索欄に行をまたぐ
/// パターン (一致しない `\nzq`) を入れた後、1 文字ずつ 30 ms ごとに打つ (行の窓の全件の走査が走り続ける。03 §12.3.1)。
/// キー入力の判定区間 (FR-404 AC-1 を複数行のパターンに広げたもの)。前置きの `n` `z` `q` は数えない。
fn search_load_multiline(dir: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    let path = make_big(dir, "big_100mb.txt", 100);
    let trace = dir.join("search-ml.jsonl");
    let (mut t, _) = Term::start(&[path.to_str().unwrap()], "quick brown", Some(&trace));
    t.wait("開く", || t.marker.load(Ordering::Acquire));
    thread::sleep(Duration::from_millis(4000));
    t.send(b"\x06"); // Ctrl+F
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x0bx"); // Ctrl+K X (search.toggle_regex)
    thread::sleep(Duration::from_millis(300));
    t.send(b"\\nzq");
    thread::sleep(Duration::from_millis(300));
    // `BM-103b-search` と同じ文字 (`k` `s` を含めない)
    for i in 0..runs + warmup {
        let c = b"qzxjwv"[i % 6];
        t.send(&[c]);
        thread::sleep(Duration::from_millis(30));
    }
    t.send(b"\x1b"); // 検索バーを閉じる
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans: Vec<Span> = read_spans(&trace)
        .into_iter()
        .filter(|s| s.name == "input.to_flush" && s.vk.is_some_and(|v| (0x41..=0x5A).contains(&v)))
        .collect();
    let _ = std::fs::remove_file(&trace);
    // 前置きの `n` `z` `q` と、`Ctrl+F` / `Ctrl+K X` の英字の分を飛ばす
    let skip = spans.len().saturating_sub(runs + warmup) + warmup;
    spans
        .iter()
        .skip(skip)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// ファインダの一覧の件数の欄 (`{matched}/{total}`) を画面から読む。走査中 (`走査中`) や、一覧が無ければ `None`。
fn finder_counts(t: &Term) -> Option<(u64, u64)> {
    let screen = t.parser.lock().unwrap().screen().contents();
    if !screen.contains("ファイルを開く")
        || screen.contains("走査中")
        || screen.contains("調べています")
    {
        return None;
    }
    // 枠の下辺の `─ 123/456 ─` (画面の解釈では `- 123/456 -+` にもなる)。ほかの行の数字 (ステータスバーの行:桁) と取り違えない
    // よう、枠の線のある行だけを見る
    let border = |l: &&str| l.contains('─') || l.trim_end().ends_with("-+");
    screen.lines().filter(border).find_map(|l| {
        let i = l.find('/')?;
        let m = l[..i].rsplit(|c: char| !c.is_ascii_digit()).next()?;
        let n = l[i + 1..].split(|c: char| !c.is_ascii_digit()).next()?;
        Some((m.parse().ok()?, n.parse().ok()?))
    })
}

/// ファインダの件数が `want` の検索語の結果になるまで待つ (前の結果の件数と違う値が出て、変わらなくなるまで)。
fn finder_settle(t: &Term, what: &str) -> (u64, u64) {
    t.wait(what, || finder_counts(t).is_some());
    let mut last = finder_counts(t);
    loop {
        thread::sleep(Duration::from_millis(400));
        let now = finder_counts(t);
        if let Some(c) = now
            && now == last
        {
            return c;
        }
        last = now;
    }
}

/// BM-125 / BM-103b-finder の 1 つの場面: 入力欄に `base` を入れておき、`key` と `BackSpace` を交互に 30 ms ごとに打つ。
struct FinderCase {
    name: &'static str,
    base: &'static str,
    key: u8,
}

/// 1 つの場面の結果: BM-125 (打鍵 → その入力の候補を描いた Frame)、BM-103b-finder (打鍵 → 入力欄を反映した Frame)、
/// 送った `key` の数、`(base の件数, base + key の件数, 候補の総数)`。
struct FinderRun {
    update: Vec<Duration>,
    typing: Vec<Duration>,
    sent: usize,
    counts: (u64, u64, u64),
}

/// BM-125 / BM-103b-finder (01 FR-125 AC-2、09 §5.2): ワークスペースの木 `tree` を `DIR` で開き (ファインダが開く)、走査を
/// 終えてから、入力欄に `case.base` を入れた後、`case.key` と `BackSpace` を 30 ms ごとに交互に打つ。BM-125 は `key` の
/// 読取完了 → その入力で絞り込んだ件数が件数の欄に出た Frame の `write` (`search.first_match`。件数で見分けるので、先に
/// 別のプロセスで `base` と `base + key` の件数を読んでおき、違うことを確かめる)。BM-103b-finder は同じ打鍵の
/// `input.to_flush`。30 ms のうちに結果が描かれなかった打鍵は BM-125 の記録が残らない (送った数との差を報告する)。
fn finder_typing(
    dir: &Path,
    tree: &Path,
    case: &FinderCase,
    runs: usize,
    warmup: usize,
) -> FinderRun {
    let tree_s = tree.to_str().expect("木のパス");
    // 1. 件数を読む (計測しないプロセス)
    let (mut t, _) = Term::start(&[tree_s], "", None);
    let (_, total) = finder_settle(&t, "走査の完了");
    t.send(case.base.as_bytes());
    let (m0, _) = finder_settle(&t, "base の件数");
    t.send(&[case.key]);
    let (m1, _) = finder_settle(&t, "base + key の件数");
    t.send(b"\x11");
    let _ = t.wait_exit(WAIT);
    drop(t);
    assert_ne!(m0, m1, "{}: 打鍵で件数が変わらない ({m0})", case.name);
    // 2. 計測する
    let trace = dir.join(format!("finder-{}.jsonl", case.name));
    let marker = format!("{m1}/{total}");
    let (mut t, _) = Term::start_env(
        &[tree_s],
        "",
        Some(&trace),
        &[("EVE_TRACE_MATCH", marker.as_str())],
    );
    finder_settle(&t, "走査の完了");
    t.send(case.base.as_bytes());
    finder_settle(&t, "base の件数");
    let n = runs + warmup;
    for _ in 0..n {
        t.send(&[case.key]);
        thread::sleep(Duration::from_millis(30));
        t.send(b"\x7f"); // BackSpace
        thread::sleep(Duration::from_millis(30));
    }
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x1b");
    thread::sleep(Duration::from_millis(100));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let vk = u64::from(case.key.to_ascii_uppercase());
    let spans = read_spans(&trace);
    let _ = std::fs::remove_file(&trace);
    let pick = |name: &str| -> Vec<Duration> {
        let mut v: Vec<&Span> = spans
            .iter()
            .filter(|s| s.name == name && s.vk == Some(vk))
            .collect();
        v.sort_by_key(|s| s.start_ns);
        v.iter()
            .skip(warmup)
            .map(|s| ns_dur(s.end_ns - s.start_ns))
            .collect()
    };
    FinderRun {
        update: pick("search.first_match"),
        typing: pick("input.to_flush"),
        sent: runs,
        counts: (m0, m1, total),
    }
}

/// 横断検索の件数の欄 (`N 件 (h/f ファイル)…` / `N 件で打ち切りました (h ファイル)…`) を画面から読む。検索中・ルート待ち・
/// オーバーレイが無ければ `None`。
fn ws_footer(t: &Term) -> Option<String> {
    let screen = t.parser.lock().unwrap().screen().contents();
    if !screen.contains("ワークスペースを検索")
        || screen.contains("検索中")
        || screen.contains("調べています")
    {
        return None;
    }
    let border = |l: &&str| l.contains('─') || l.trim_end().ends_with("-+");
    screen.lines().filter(border).find_map(|l| {
        let i = l.find(" 件")?;
        let start = l[..i]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |j| j + 1);
        let tail = &l[i..];
        let end = tail.find(')').map(|j| i + j + 1)?;
        Some(l[start..end].to_owned())
    })
}

/// 横断検索の件数の欄が出て、変わらなくなるまで待つ (検索の完了)。
fn ws_settle(t: &Term, what: &str) -> String {
    ws_wait(t, what, || ws_footer(t).is_some());
    let mut last = ws_footer(t);
    loop {
        thread::sleep(Duration::from_millis(400));
        let now = ws_footer(t);
        if let Some(c) = &now
            && now == last
        {
            return c.clone();
        }
        last = now;
    }
}

/// 横断検索の待ち (`Term::wait` の 30 s では 10 万ファイルの木の検索が終わらないので、10 分まで待つ)。
fn ws_wait(t: &Term, what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(600),
            "待っても {what} にならない。画面:\n{}",
            t.parser.lock().unwrap().screen().contents()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// 横断検索の一覧の最初の行の `相対パス:行:` (末尾を切った行は切る前の部分)。
fn ws_first_row(t: &Term) -> Option<String> {
    let screen = t.parser.lock().unwrap().screen().contents();
    // 選択中の行 (先頭の行) の印 `▶` / `>` の後ろ。幅が足りずに末尾を `…` / `...` で切った行は、切る前の部分を印にする
    // (一覧の行の文字列はその部分で始まる)。切っていなければ `相対パス:行:` までにする
    screen.lines().find_map(|l| {
        let body = l
            .trim_start_matches(['~', ' ', '│', '|'])
            .strip_prefix(['▶', '>'])?
            .trim_start();
        let body = body.trim_end().trim_end_matches(['│', '|']).trim_end();
        if let Some(cut) = body.strip_suffix("...").or_else(|| body.strip_suffix('…')) {
            return (!cut.is_empty()).then(|| cut.to_owned());
        }
        let mut colons = body.match_indices(':').map(|(i, _)| i);
        let _ = colons.next()?;
        let second = colons.next()?;
        Some(body[..=second].to_owned())
    })
}

/// 件数の欄から、検索が終わった Frame を見分ける印 (`N 件 (` か `N 件で打ち切りました`)。
fn ws_done_marker(footer: &str) -> String {
    match footer.find(" 件 (") {
        Some(i) => footer[..i + " 件 (".len()].to_owned(),
        None => footer.find("件で打ち切りました").map_or_else(
            || footer.to_owned(),
            |i| footer[..i + "件で打ち切りました".len()].to_owned(),
        ),
    }
}

/// 木を `DIR` で開き、ファインダの走査を終えて閉じ、横断検索を開く (`Ctrl+K F`。`regex` なら `Alt+R`)。
fn ws_open(t: &mut Term, regex: bool) {
    finder_settle(t, "走査の完了");
    t.send(b"\x1b");
    thread::sleep(Duration::from_millis(300));
    // 続けて送ると貼り付けのバースト (04 §6.6) と見分けにくいので、チョードの 2 打目は間を置く。待つのは見出しの
    // トグルの記号まで (続けて押すキーの候補の「ワークスペースを検索」と取り違えない)
    t.send(b"\x0b");
    thread::sleep(Duration::from_millis(150));
    t.send(b"f");
    t.wait("横断検索のオーバーレイ", || {
        t.parser
            .lock()
            .unwrap()
            .screen()
            .contents()
            .contains("ワークスペースを検索 [Aa")
    });
    if regex {
        t.send(b"\x1br");
        thread::sleep(Duration::from_millis(300));
    }
}

/// BM-103b-search-ws (01 FR-405 AC-3、09 §5.2): 横断検索の入力欄に一致しない語 `zqxj` を入れた後、`k` と `BackSpace` を
/// 30 ms ごとに交互に打つ (打鍵ごとに前の検索を取り消して探し直すので、横断の走査が走り続ける)。`k` の `input.to_flush`。
fn ws_typing(dir: &Path, tree: &Path, runs: usize, warmup: usize) -> Vec<Duration> {
    let tree_s = tree.to_str().expect("木のパス");
    let trace = dir.join("ws-typing.jsonl");
    let (mut t, _) = Term::start(&[tree_s], "", Some(&trace));
    ws_open(&mut t, false);
    t.send(b"zqxj");
    // 検索は終わるのを待たない (打鍵ごとに探し直すので、横断の走査が走り続ける)
    thread::sleep(Duration::from_millis(500));
    for _ in 0..runs + warmup {
        t.send(b"k");
        thread::sleep(Duration::from_millis(30));
        t.send(b"\x7f");
        thread::sleep(Duration::from_millis(30));
    }
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x1b");
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let spans = read_spans(&trace);
    let _ = std::fs::remove_file(&trace);
    let mut v: Vec<&Span> = spans
        .iter()
        .filter(|s| s.name == "input.to_flush" && s.vk == Some(u64::from(b'K')))
        .collect();
    v.sort_by_key(|s| s.start_ns);
    v.iter()
        .skip(warmup)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
        .collect()
}

/// BM-405 の 1 つの場面: 検索語 `query` (正規表現なら `regex`)。最後の 1 文字の打鍵を検索の開始とする。
struct WsCase {
    name: &'static str,
    query: &'static str,
    regex: bool,
}

/// BM-405 の 1 回: 検索語の最後の 1 文字の前までを打って検索を終えさせ、最後の 1 文字の読取完了 → 印 `marker` の出た Frame
/// の `write` (`search.first_match`)。
fn ws_once(dir: &Path, tree: &Path, case: &WsCase, marker: &str, tag: &str) -> Option<Duration> {
    let tree_s = tree.to_str().expect("木のパス");
    let trace = dir.join(format!("ws-{}-{tag}.jsonl", case.name));
    let (mut t, _) = Term::start_env(&[tree_s], "", Some(&trace), &[("EVE_TRACE_MATCH", marker)]);
    ws_open(&mut t, case.regex);
    let (head, last) = case.query.split_at(case.query.len() - 1);
    t.send(head.as_bytes());
    // 前の検索語の検索は待たない (最後の 1 文字で取り消して探し直す。前の検索語は正規表現の誤りのこともある)
    thread::sleep(Duration::from_millis(300));
    t.send(last.as_bytes());
    if tag.starts_with("first") {
        // 最初の一致の行が出たら終える (完了を待たない)
        ws_wait(&t, "最初の一致", || {
            t.parser
                .lock()
                .unwrap()
                .screen()
                .contents()
                .contains(marker)
        });
        thread::sleep(Duration::from_millis(200));
    } else {
        ws_settle(&t, "検索の完了");
    }
    t.send(b"\x1b");
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    assert_eq!(t.wait_exit(WAIT), Some(0), "正常に終了しません");
    let vk = u64::from(last.as_bytes()[0].to_ascii_uppercase());
    let spans = read_spans(&trace);
    let _ = std::fs::remove_file(&trace);
    spans
        .iter()
        .filter(|s| s.name == "search.first_match" && s.vk == Some(vk))
        .max_by_key(|s| s.start_ns)
        .map(|s| ns_dur(s.end_ns - s.start_ns))
}

/// BM-405 の場面の結果: 開始 → 最初の一致の Frame、開始 → 完了の Frame (それぞれ `runs` 回)、完了の件数の欄、最初の行。
struct WsRun {
    first: Vec<Duration>,
    done: Vec<Duration>,
    footer: String,
    first_row: String,
}

/// BM-405-<名前> (01 FR-405 AC-3、09 §5.2。参考値): 計測しないプロセスで、完了の件数の欄と最初の行を読んでおき、それを印にして
/// 「開始 → 最初の一致を描いた Frame」と「開始 → 完了 (または上限での打切り) を描いた Frame」を別のプロセスで `runs` 回ずつ測る。
fn ws_case(dir: &Path, tree: &Path, case: &WsCase, runs: usize) -> WsRun {
    let tree_s = tree.to_str().expect("木のパス");
    let (mut t, _) = Term::start(&[tree_s], "", None);
    ws_open(&mut t, case.regex);
    t.send(case.query.as_bytes());
    let footer = ws_settle(&t, "検索の完了");
    let first_row = ws_first_row(&t).unwrap_or_else(|| {
        panic!(
            "{}: 最初の行を読めない。画面:\n{}",
            case.name,
            t.parser.lock().unwrap().screen().contents()
        )
    });
    t.send(b"\x1b");
    thread::sleep(Duration::from_millis(300));
    t.send(b"\x11");
    let _ = t.wait_exit(WAIT);
    drop(t);
    let done_marker = ws_done_marker(&footer);
    let mut first = Vec::new();
    let mut done = Vec::new();
    for i in 0..runs {
        if let Some(d) = ws_once(dir, tree, case, &first_row, &format!("first{i}")) {
            first.push(d);
        }
        if let Some(d) = ws_once(dir, tree, case, &done_marker, &format!("done{i}")) {
            done.push(d);
        }
    }
    WsRun {
        first,
        done,
        footer,
        first_row,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // BM-120 のパイプの書き手として起こされた (計測ではない)
    if let Some(i) = args.iter().position(|a| a == "--pipe-writer") {
        pipe_writer(Path::new(&args[i + 1]));
        return;
    }
    let json = args.iter().any(|a| a == "--json");
    let runs: usize = args
        .iter()
        .position(|a| a == "--runs")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let quick = runs < 1000;
    let only: Option<Vec<String>> = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1))
        .map(|v| v.split(',').map(str::to_owned).collect());
    let want = |id: &str| only.as_ref().is_none_or(|o| o.iter().any(|x| x == id));
    let workspace_tree: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--workspace-tree")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let warmup = runs / 10;

    let dir = std::env::temp_dir().join(format!("evo-bench-pty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("作業ディレクトリ");

    // ---- 計測用ビルド: プロセス内の区間の記録で、仕様の区間を測る (判定に使う値) ----
    let traced = is_traced_build(&dir);
    if !traced && (want("101") || want("102") || want("103") || want("107")) {
        println!(
            "(計測用ビルドではないので、BM-101a/b・102a/b・103b・107 は測りません。`--features bench-trace` を付けてください)"
        );
    }
    if traced && want("101") {
        let (a, b) = startup(&dir, None, runs, warmup);
        report(
            "BM-101a",
            "起動 (a) main 入口 → 最初の Frame",
            a,
            json,
            quick,
        );
        report("BM-101b", "起動 (b) spawn → 最初の Frame", b, json, quick);
    }
    if traced && want("101l") {
        let (with, without) = startup_locale_pair(&dir, runs, warmup);
        let mut diff: Vec<f64> = with
            .iter()
            .zip(&without)
            .map(|(a, b)| a.as_secs_f64() * 1e3 - b.as_secs_f64() * 1e3)
            .collect();
        diff.sort_by(f64::total_cmp);
        let mut base = without.clone();
        base.sort();
        let extra_json = format!(
            ",\"pair_id\":\"BM-101a\",\"pair_p50_ms\":{:.2},\"diff_p50_ms\":{:.2}",
            ms(percentile(&base, 0.5)),
            diff[diff.len() / 2]
        );
        let extra_text = format!(
            "  同じ回の BM-101a (言語ファイルなし) の p50 {:.2} ms、増分の中央値 {:.2} ms",
            ms(percentile(&base, 0.5)),
            diff[diff.len() / 2]
        );
        report_with(
            "BM-101a-locale",
            "起動 (a) main 入口 → 最初の Frame (全訳のユーザーの言語ファイル、参考)",
            with,
            json,
            quick,
            &extra_json,
            &extra_text,
        );
    }
    if traced && want("101g") {
        let (with, without) = startup_lang_pair(&dir, None, runs, warmup);
        report_pair(
            "BM-101a-lang",
            "BM-101a",
            "起動 (a) main 入口 → 最初の Frame (languages/ に 20 ファイルと条件付きセクション)",
            with,
            &without,
            json,
            quick,
        );
    }
    if traced && want("102g") {
        let file = make_one_mb(&dir);
        let (with, without) = startup_lang_pair(&dir, Some(&file), runs, warmup);
        report_pair(
            "BM-102a-lang",
            "BM-102a",
            "起動 (a) main 入口 → 本文の最初の Frame (1 MB。languages/ に 20 ファイルと条件付きセクション)",
            with,
            &without,
            json,
            quick,
        );
    }
    if traced && want("102") {
        let file = make_one_mb(&dir);
        let (a, b) = startup(&dir, Some(&file), runs, warmup);
        report(
            "BM-102a",
            "起動 (a) main 入口 → 本文の最初の Frame (1 MB)",
            a,
            json,
            quick,
        );
        report(
            "BM-102b",
            "起動 (b) spawn → 本文の最初の Frame (1 MB)",
            b,
            json,
            quick,
        );
    }
    if traced && want("103") {
        let file = make_one_mb(&dir);
        let spans = key_latency_trace(&dir, &file, runs, warmup);
        let v: Vec<Duration> = spans
            .iter()
            .map(|s| ns_dur(s.end_ns - s.start_ns))
            .collect();
        report(
            "BM-103b",
            "キー入力 (入力の読取完了 → 描画の write) 打鍵間隔 30 ms",
            v,
            json,
            quick,
        );
        // 内訳 (切り分け用。判定には使わない)
        let names = [
            (
                "BM-103b-1-read-to-sent",
                "内訳 1: 読取完了 → 受信口へ送り終え",
            ),
            (
                "BM-103b-2-sent-to-render",
                "内訳 2: → 描画の呼出し (core の処理と Frame 生成)",
            ),
            ("BM-103b-3-render-to-emit", "内訳 3: → 差分の出力の文字列"),
            ("BM-103b-4-emit-to-write", "内訳 4: → write が戻る"),
        ];
        for (series, (id, label)) in breakdown(&spans).into_iter().zip(names) {
            if !series.is_empty() {
                report(id, label, series, json, quick);
            }
        }
    }

    // BM-101c: 起動 → 最初の画面
    if want("101") {
        let mut v = Vec::new();
        for i in 0..runs + warmup {
            let (t, t0) = Term::start(&[], "", None);
            t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
            let d = t0.elapsed();
            drop(t);
            if i >= warmup {
                v.push(d);
            }
        }
        report(
            "BM-101c",
            "起動 (spawn → 最初の画面、端末込み)",
            v,
            json,
            quick,
        );
    }

    // BM-102b: 1 MB のファイル引数
    if want("102") {
        let path = dir.join("one_mb.txt");
        let mut body = String::new();
        let mut i = 0u64;
        while body.len() < 1024 * 1024 {
            body.push_str(&format!(
                "{i:08} the quick brown fox 日本語の行です 0123456789\n"
            ));
            i += 1;
        }
        std::fs::write(&path, &body).expect("1 MB のファイル");
        let mut v = Vec::new();
        for i in 0..runs + warmup {
            let (t, t0) = Term::start(&[path.to_str().unwrap()], "00000000", None);
            t.wait("ファイルの先頭", || t.marker.load(Ordering::Acquire));
            let d = t0.elapsed();
            drop(t);
            if i >= warmup {
                v.push(d);
            }
        }
        report(
            "BM-102c",
            "起動 (1 MB のファイル → 先頭の表示)",
            v,
            json,
            quick,
        );
    }

    // BM-103b: キー入力 → 画面
    if want("103") {
        let (mut t, _) = Term::start(&[], "", None);
        t.wait("最初の画面", || t.ready.load(Ordering::Acquire));
        let mut v = Vec::new();
        // 行が伸び続けないよう、時々改行する (入力そのものは `a`)
        for i in 0..runs * 5 {
            if i % 40 == 39 {
                t.send(b"\x01\x1b[3~"); // 全選択して削除
                thread::sleep(Duration::from_millis(50));
            }
            let d = t.key_latency();
            if i >= warmup {
                v.push(d);
            }
        }
        report("BM-103c", "キー入力 → 画面 (端末込み)", v, json, quick);
    }

    // BM-107: 100 MB の文書の保存ジョブの実行中の入力
    if want("107") {
        save_window(&dir, 100, "BM-107", traced, json, quick);
    }
    // ---- 計測用ビルド: 負荷の下のキー入力と、開く・リサイズ・アイドルの区間 (判定に使う値) ----
    if traced && want("104p") {
        let a10 = make_big(&dir, "p10_a.txt", 10);
        let b10 = make_big(&dir, "p10_b.txt", 10);
        let v = open_progress(&dir, &a10, &b10, runs, warmup);
        report(
            "BM-104p-10m",
            "開く → 進捗 (10 MB。Enter の読取完了 → 進捗を含む最初の Frame の write)",
            v,
            json,
            quick,
        );
        let a100 = make_big(&dir, "big_100mb.txt", 100);
        let b100 = make_big(&dir, "p100_b.txt", 100);
        let n = if quick { 10 } else { 30 };
        let v = open_progress(&dir, &a100, &b100, n, 3);
        report(
            "BM-104p-100m",
            "開く → 進捗 (100 MB。30 回)",
            v,
            json,
            quick,
        );
    }
    if traced && want("104v") {
        // BM-104v: 100 MB の UTF-8 と Shift_JIS。30 回で p50 と最大値 (09 §5.2)。ウォームアップの 3 回でファイルを OS のキャッシュに載せる
        let n = if quick { 10 } else { 30 };
        let ua = make_big(&dir, "big_100mb.txt", 100);
        let ub = make_big(&dir, "p100_b.txt", 100);
        let v = open_head(&dir, &ua, &ub, n, 3);
        report_head(
            "BM-104v-100m",
            "開く → 先頭の表示 (UTF-8 100 MB。Enter の読取完了 → 先頭部分を含む最初の Frame の write。30 回)",
            &v,
            json,
            quick,
        );
        let sa = make_big_sjis(&dir, "v100_sjis_a.txt", 100);
        let sb = make_big_sjis(&dir, "v100_sjis_b.txt", 100);
        let v = open_head(&dir, &sa, &sb, n, 3);
        report_head(
            "BM-104v-100m-sjis",
            "開く → 先頭の表示 (Shift_JIS 100 MB。30 回)",
            &v,
            json,
            quick,
        );
    }
    #[cfg(windows)]
    if traced && want("120") {
        // BM-120-100m: 標準入力の起動 (参考)。比べる相手 (BM-104-100m と同じ手順、起動時のパス) と回ごとに交互に測る
        let n = if quick { 10 } else { 30 };
        let file = make_corpus_80(&dir, "stdin_100mb.txt", 100);
        let r = stdin_rounds(&dir, &file, n, 3);
        report_stdin(&r, json, quick);
    }
    if traced && want("512") {
        let v = resize_redraw(&dir, runs, warmup);
        report(
            "BM-512",
            "リサイズ → 再描画 (最後のリサイズの読取完了 → 新しい大きさの Frame の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("404") {
        let v = search_load(&dir, runs, warmup);
        report(
            "BM-103b-search",
            "100 MB の全件検索中のキー入力 (入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("103s") {
        let file = make_one_mb(&dir);
        let v = search_typing_1m(&dir, &file, runs, warmup, false);
        report(
            "BM-103b-search-1m",
            "1 MB の文書の検索欄への入力 (一致を強調し直す。入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("103r") {
        let file = make_one_mb(&dir);
        let v = search_typing_1m(&dir, &file, runs, warmup, true);
        report(
            "BM-103b-search-1m-regex",
            "1 MB の文書の検索欄への正規表現の入力 (一致を強調し直す。入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("103m") {
        let file = make_one_mb(&dir);
        let v = search_typing_multiline_1m(&dir, &file, runs, warmup);
        report(
            "BM-103b-search-multiline-1m",
            "1 MB の文書の検索欄への行をまたぐ正規表現の入力 (可視範囲を同期検索で強調し直す。入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("103bk") {
        let v = bracket_typing(&dir, runs, warmup, false);
        report(
            "BM-103b-bracket",
            "10 MB の文書の末尾の、対応の無い ) の直前への入力 (打鍵ごとに前へ 1 MiB を探す。入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("103bkj") {
        let v = bracket_typing(&dir, runs, warmup, true);
        report(
            "BM-103b-bracket-ja",
            "10 MB の日本語の文書 (、。全角の空白が多い) の末尾の、対応の無い 」 の直前への入力 (入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("125") {
        match workspace_tree.as_deref() {
            None => println!(
                "(BM-125 / BM-103b-finder は `--workspace-tree <cargo xtask gen-corpus --workspace large の木>` を付けたときだけ測ります)"
            ),
            Some(tree) => {
                let cases = [
                    FinderCase {
                        name: "many",
                        base: "",
                        key: b'e',
                    },
                    FinderCase {
                        name: "few",
                        base: "flat/case1234",
                        key: b'5',
                    },
                ];
                for case in &cases {
                    let r = finder_typing(&dir, tree, case, runs, warmup);
                    let (m0, m1, total) = r.counts;
                    println!(
                        "  ファインダの場面 {}: 入力欄 {:?} の件数 {m0}、打鍵 {:?} の後 {m1} (候補 {total})。BM-125 の記録 {} / 送った打鍵 {} (ウォームアップを除く。30 ms のうちに結果が描かれなかった打鍵は記録が残らない)",
                        case.name,
                        case.base,
                        case.key as char,
                        r.update.len(),
                        r.sent
                    );
                    report(
                        &format!("BM-125-{}", case.name),
                        "ファインダの候補の更新 (打鍵の読取完了 → その入力で絞り込んだ候補を描いた Frame の write)",
                        r.update,
                        json,
                        quick,
                    );
                    report(
                        &format!("BM-103b-finder-{}", case.name),
                        "ファインダの入力欄への打鍵 (入力の読取完了 → 描画の write)",
                        r.typing,
                        json,
                        quick,
                    );
                }
            }
        }
    }
    if traced && (want("405") || want("103ws")) {
        match workspace_tree.as_deref() {
            None => println!(
                "(BM-103b-search-ws / BM-405 は `--workspace-tree <cargo xtask gen-corpus --workspace large の木>` を付けたときだけ測ります)"
            ),
            Some(tree) => {
                if want("103ws") {
                    let v = ws_typing(&dir, tree, runs, warmup);
                    report(
                        "BM-103b-search-ws",
                        "横断検索の入力欄への打鍵 (打鍵ごとに探し直す。入力の読取完了 → 描画の write)",
                        v,
                        json,
                        quick,
                    );
                }
                if want("405") {
                    let cases = [
                        WsCase {
                            name: "literal",
                            query: "leaf",
                            regex: false,
                        },
                        WsCase {
                            name: "regex",
                            query: "pro[b]e|leaf",
                            regex: true,
                        },
                        WsCase {
                            name: "many",
                            query: "editor",
                            regex: false,
                        },
                        WsCase {
                            name: "sjis",
                            query: r"\x{65E5}\x{672C}\w",
                            regex: true,
                        },
                    ];
                    for case in &cases {
                        let r = ws_case(&dir, tree, case, 5);
                        println!(
                            "  横断検索の場面 {}: 検索語 {:?} の件数の欄 {:?}、最初の行 {:?}",
                            case.name, case.query, r.footer, r.first_row
                        );
                        report(
                            &format!("BM-405-{}-first", case.name),
                            "横断検索の開始 → 最初の一致を描いた Frame の write (参考)",
                            r.first,
                            json,
                            true,
                        );
                        report(
                            &format!("BM-405-{}-done", case.name),
                            "横断検索の開始 → 完了 (または上限での打切り) を描いた Frame の write (参考)",
                            r.done,
                            json,
                            true,
                        );
                    }
                }
            }
        }
    }
    if traced && want("404m") {
        let v = search_load_multiline(&dir, runs, warmup);
        report(
            "BM-103b-search-multiline",
            "100 MB の行をまたぐ正規表現の全件検索中のキー入力 (入力の読取完了 → 描画の write)",
            v,
            json,
            quick,
        );
    }
    if traced && want("108") {
        let n = if quick { 5 } else { 30 };
        let v = first_match_100m(&dir, n, 2);
        report(
            "BM-108",
            "100 MB の文書の最初の一致の表示 (検索語と Enter の読取完了 → 一致の行が出た Frame の write。30 回)",
            v,
            json,
            quick,
        );
    }
    if traced && want("117") {
        save_window(&dir, 15, "BM-103b-reconcile", traced, json, quick);
    }
    if traced && want("307") {
        // NFR-307: 60 MB の dirty な文書のスワップ書出し中のキー入力 (64 MiB 以下なので全文を書く)
        swap_window(&dir, 60, "BM-103b-swap60", json, quick);
    }
    if traced && want("205") {
        // FR-205 AC-4: 60 MB (システムへ書く) と 100 MB (上限超過で内部レジスタだけ) の全選択のコピー中のキー入力
        clip_window(&dir, 60, "BM-103b-clip60", json, quick);
        clip_window(&dir, 100, "BM-103b-clip100", json, quick);
    }
    if want("201") || want("204") {
        let n = if quick { 1 } else { 5 };
        let cpu_secs = if quick { 10 } else { 60 };
        let mut mems = Vec::new();
        let mut cpu = 0.0;
        for i in 0..n {
            let (m, c) = idle_stats(&dir, if i == 0 { cpu_secs } else { 1 });
            mems.push(m);
            if i == 0 {
                cpu = c;
            }
        }
        mems.sort_unstable();
        let (mem_med, mem_max) = (mems[mems.len() / 2], mems[mems.len() - 1]);
        let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
        if json {
            println!(
                "{{\"id\":\"BM-201\",\"n\":{n},\"value\":{:.2},\"max\":{:.2},\"unit\":\"MB\",\"quick\":{quick}}}",
                mb(mem_med),
                mb(mem_max)
            );
            println!(
                "{{\"id\":\"BM-204\",\"n\":1,\"value\":{cpu:.4},\"unit\":\"%\",\"seconds\":{cpu_secs},\"quick\":{quick}}}"
            );
        } else {
            println!(
                "BM-201 アイドル時のメモリ (Private Bytes、最初の Frame の 10 秒後): n={n} 中央値 {:.2} MB / 最大 {:.2} MB",
                mb(mem_med),
                mb(mem_max)
            );
            println!("BM-204 アイドル時の CPU 使用率 ({cpu_secs} 秒間): {cpu:.4} %");
        }
    }

    if want("204w") {
        // FR-117 AC-10 / NFR-204 AC-1 (v0.5 の M33 の段 8): 別々のディレクトリの 10 個のファイルを開き、監視している状態の
        // アイドルの CPU 使用率 (BM-204 と同じ測り方)
        let cpu_secs = if quick { 10 } else { 60 };
        let (cpu, wakeups) = idle_watch_cpu(&dir, cpu_secs);
        if json {
            println!(
                "{{\"id\":\"BM-204w\",\"n\":1,\"value\":{cpu:.4},\"unit\":\"%\",\"seconds\":{cpu_secs},\"quick\":{quick}{}}}",
                wakeups.json()
            );
        } else {
            println!(
                "BM-204w 監視ありのアイドル時の CPU 使用率 (10 個のディレクトリ、{cpu_secs} 秒間): {cpu:.4} %{}",
                wakeups.text()
            );
        }
    }
    if want("117w") {
        // FR-117 (参考、v0.5 の M33 の段 8): 外部のプロセスが表示していない文書のファイルを書いてから、知らせが画面に出るまで
        let n = if quick { 5 } else { 30 };
        let v = watch_notice_latency(&dir, n);
        report(
            "BM-117w",
            "表示していない文書のファイルを外部で書く → 外部変更の知らせ (印と同じ Frame のメッセージ行) が画面に出るまで (端末込み、参考)",
            v,
            json,
            true,
        );
        // 横断検索を走らせている間の場面 (10 万ファイルの木が要る。BM-405 と同じ `--workspace-tree`)
        match workspace_tree.as_deref() {
            None => println!(
                "(BM-117w-search は `--workspace-tree <cargo xtask gen-corpus --workspace large の木>` を付けたときだけ測ります)"
            ),
            Some(tree) => {
                let (v, skipped) = watch_notice_latency_search(&dir, tree, n);
                report_with(
                    "BM-117w-search",
                    "同じ測り方を、横断検索を走らせている間 (知らせの出た Frame に検索中の表示がある回だけ。端末込み、参考)",
                    v,
                    json,
                    true,
                    &format!(",\"skipped\":{skipped}"),
                    &format!("  (検索が先に終わって数えなかった回 {skipped})"),
                );
            }
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
    if quick && !json {
        println!("(--runs 1000 未満は動作確認用です。記録には使いません)");
    }
}

impl Term {
    /// カーソルを右へ動かし、ステータスバーの桁が変わるまでの時間 (文書は変わらない)。
    fn move_latency(&mut self) -> Duration {
        let col = |t: &Term| {
            let c = t.parser.lock().unwrap().screen().contents();
            let rest = &c[c.rfind("桁 ").map_or(0, |i| i + "桁 ".len())..];
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .unwrap_or(0)
        };
        let before = col(self);
        let t = Instant::now();
        self.send(b"[C");
        self.wait("カーソル移動の表示", || col(self) != before);
        t.elapsed()
    }
}
