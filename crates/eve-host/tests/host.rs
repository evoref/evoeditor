//! `Host::step` / `Host::run` の駆動 (docs/02 §9.2)。端末は `HeadlessFrontend`、時計・ジョブは手動。

use std::rc::Rc;
use std::sync::Arc;

use eve_core::{JobPorts, Ports};
use eve_host::{ExitCode, FatalReason, Host, HostInit, HostMsg, SignalKind, StepOutcome};
use eve_testkit::{
    AsciiOptions, FixedPaths, HeadlessFrontend, HeadlessProbe, ManualClock, ManualJobSpawner, MemFs,
};
use eve_view::{InputEvent, KeyCode, KeyEvent, Modifiers};

struct Env {
    host: Host,
    fe: HeadlessFrontend,
    probe: HeadlessProbe,
    clock: ManualClock,
    fs: Arc<MemFs>,
    jobs: Rc<ManualJobSpawner>,
}

fn env() -> Env {
    env_with(HostInit::default())
}

fn env_with(init: HostInit) -> Env {
    env_stdin(init, None)
}

/// `env_with` の、読込のジョブに標準入力 (`StdinSource`) を渡す版。
fn env_stdin(init: HostInit, stdin: Option<Arc<dyn eve_core::StdinSource>>) -> Env {
    let clock = ManualClock::new();
    let fs = Arc::new(MemFs::new(Arc::new(clock.clone())));
    fs.add_dir("/w");
    let paths = Arc::new(FixedPaths::default());
    let jp = JobPorts {
        stdin,
        fs: fs.clone(),
        clock: Arc::new(clock.clone()),
        paths: paths.clone(),
    };
    let jobs = ManualJobSpawner::new(jp);
    let ports = Ports {
        watcher: None,
        fs: fs.clone(),
        clock: Arc::new(clock.clone()),
        jobs: Rc::clone(&jobs) as Rc<dyn eve_core::JobSpawner>,
        paths,
    };
    let fe = HeadlessFrontend::new(40, 8);
    let probe = fe.probe();
    Env {
        host: Host::with_channel(ports, eve_host::channel(), init),
        fe,
        probe,
        clock,
        fs,
        jobs,
    }
}

impl Env {
    fn start(&mut self) {
        self.host.start(&mut self.fe, &[], false).unwrap();
    }

    fn input(&mut self, ev: InputEvent) -> StepOutcome {
        let w = self.host.window().unwrap();
        self.host.step(&mut self.fe, HostMsg::Input(w, ev))
    }

    fn ascii(&self) -> String {
        self.probe.last_ascii(AsciiOptions::default()).unwrap()
    }

    /// 積まれたジョブを実行し、結果を Host に返す (最後の `step` の結果)。
    fn run_jobs(&mut self) -> StepOutcome {
        self.jobs.run_jobs();
        let mut out = StepOutcome::Continue;
        for r in self.jobs.take_results() {
            out = self.host.step(&mut self.fe, HostMsg::Job(Box::new(r)));
            if matches!(out, StepOutcome::Exit(_)) {
                break;
            }
        }
        out
    }
}

#[test]
fn 起動すると最初の_frame_を描く() {
    let mut e = env();
    e.start();
    assert_eq!(e.probe.render_count(), 1);
    assert!(e.host.window().is_some());
}

#[test]
fn 入力は編集され即時に描かれる() {
    let mut e = env();
    e.start();
    assert_eq!(
        e.input(InputEvent::Text("abc".into())),
        StepOutcome::Continue
    );
    assert_eq!(e.probe.render_count(), 2);
    assert!(e.ascii().contains("abc"), "{}", e.ascii());
}

#[test]
fn 変化が無ければ描かない() {
    let mut e = env();
    e.start();
    e.host.step(&mut e.fe, HostMsg::Tick);
    assert_eq!(e.probe.render_count(), 1);
}

#[test]
fn 終了のコマンドで_restore_して終了コードを返す() {
    let mut e = env();
    e.start();
    let k = InputEvent::Key(KeyEvent::press(KeyCode::Char('q'), Modifiers::CTRL));
    assert_eq!(e.input(k), StepOutcome::Exit(ExitCode::OK));
    assert_eq!(e.probe.restore_count(), 1);
}

#[test]
fn シグナルと致命的エラーは_restore_して終了する() {
    let mut e = env();
    e.start();
    assert_eq!(
        e.host
            .step(&mut e.fe, HostMsg::Signal(SignalKind::Interrupt)),
        StepOutcome::Exit(ExitCode::INTERRUPTED)
    );
    // SIGHUP (Unix) も同じ非対話の終了 (05 §11.1)
    let mut eh = env();
    eh.start();
    assert_eq!(
        eh.host
            .step(&mut eh.fe, HostMsg::Signal(SignalKind::Hangup)),
        StepOutcome::Exit(ExitCode::INTERRUPTED)
    );
    assert_eq!(eh.probe.restore_count(), 1);
    let mut e2 = env();
    e2.start();
    assert_eq!(
        e2.host
            .step(&mut e2.fe, HostMsg::Fatal(FatalReason::InputThreadDied)),
        StepOutcome::Exit(ExitCode::FATAL)
    );
    assert_eq!(e.probe.restore_count(), 1);
    assert_eq!(e2.probe.restore_count(), 1);
}

#[test]
fn 入力口から送ったメッセージが溜まっていれば_1_回の_step_でまとめて処理する() {
    let mut e = env();
    e.start();
    let sink = e.probe.sink().unwrap();
    assert!(sink.send(InputEvent::Text("b".into())));
    assert!(sink.send(InputEvent::Text("c".into())));
    let w = e.host.window().unwrap();
    e.host
        .step(&mut e.fe, HostMsg::Input(w, InputEvent::Text("a".into())));
    assert_eq!(e.probe.render_count(), 2, "描画は 1 回");
    assert!(e.ascii().contains("abc"), "{}", e.ascii());
}

#[test]
fn ジョブの進捗は間引かれ_完了は待たせずに描く() {
    let mut e = env();
    e.fs.set_file(&eve_core::FsPath::from("/w/a.txt"), b"hello");
    e.start();
    // 開く (入力の結果なので即時に描く)
    e.host.editor_mut().open_initial(Some("/w/a.txt"), false);
    e.jobs.run_jobs();
    let before = e.probe.render_count();
    let (progress, done): (Vec<_>, Vec<_>) = e
        .jobs
        .take_results()
        .into_iter()
        .partition(|r| matches!(r.body, eve_core::JobResult::Progress { .. }));
    for r in progress {
        e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
    }
    // 進捗は、直前の描画から 16 ms 未満なら描かず、期限で描く
    assert_eq!(e.probe.render_count(), before);
    e.clock.advance(eve_core::Millis(20));
    e.host.step(&mut e.fe, HostMsg::Tick);
    let after_progress = e.probe.render_count();
    // 完了は待たせずに描く (開く操作の最初の画面を 16 ms 遅らせない。NFR-102)
    for r in done {
        e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
    }
    assert!(e.probe.render_count() > after_progress);
    assert!(e.ascii().contains("hello"), "{}", e.ascii());
}

#[test]
fn 未保存の文書は退避用のスロットに公開される() {
    let mut e = env();
    e.start();
    assert!(e.host.emergency_slots().is_empty());
    e.input(InputEvent::Text("x".into()));
    assert_eq!(e.host.emergency_slots().len(), 1);
}

#[test]
fn 破棄して閉じた文書のスロットは消える() {
    let mut e = env();
    e.start();
    e.input(InputEvent::Text("x".into()));
    assert_eq!(e.host.emergency_slots().len(), 1);
    // buffer.close → 未保存の確認で「破棄」
    e.input(InputEvent::Key(KeyEvent::press(
        KeyCode::Char('w'),
        Modifiers::CTRL,
    )));
    e.input(InputEvent::Key(KeyEvent::press(
        KeyCode::Char('d'),
        Modifiers::NONE,
    )));
    assert!(e.host.emergency_slots().is_empty(), "{}", e.ascii());
}

// ---- 緊急退避 (02 §11.2.1) ----

use std::sync::Mutex;
use std::time::Duration;

use eve_core::{DocSnapshot, RescueOutcome, RescueReason, RescueWriter};

/// 呼ばれた回数・契機・文書の数を記録する書き手。
#[derive(Default)]
struct Spy {
    calls: Mutex<Vec<(RescueReason, usize)>>,
    budgets: Mutex<Vec<Duration>>,
}

impl RescueWriter for Spy {
    fn write(
        &self,
        docs: &[Arc<DocSnapshot>],
        reason: RescueReason,
        _received: std::time::Instant,
        budget: Duration,
    ) -> RescueOutcome {
        self.calls.lock().unwrap().push((reason, docs.len()));
        self.budgets.lock().unwrap().push(budget);
        RescueOutcome {
            total: docs.len(),
            written: docs.len(),
            stored: docs.len(),
            complete: true,
            ..RescueOutcome::default()
        }
    }
}

fn with_spy() -> (Env, Arc<Spy>) {
    let spy = Arc::new(Spy::default());
    let e = env_with(HostInit {
        rescue_writer: Some(spy.clone()),
        ..HostInit::default()
    });
    (e, spy)
}

#[test]
fn 致命的エラーでは_dirty_な文書を退避してから_restore_する() {
    let (mut e, spy) = with_spy();
    e.start();
    e.input(InputEvent::Text("unsaved".into()));
    let out = e
        .host
        .step(&mut e.fe, HostMsg::Fatal(FatalReason::InputThreadDied));
    assert_eq!(out, StepOutcome::Exit(ExitCode::FATAL));
    assert_eq!(*spy.calls.lock().unwrap(), vec![(RescueReason::Fatal, 1)]);
    assert_eq!(e.probe.restore_count(), 1);
    let o = e.host.emergency().outcome().expect("結果を bin が読む");
    assert!(o.complete && o.written == 1);
}

#[test]
fn シグナルとコンソールの閉鎖は契機を区別して退避する() {
    let (mut e, spy) = with_spy();
    e.start();
    e.input(InputEvent::Text("x".into()));
    e.host
        .step(&mut e.fe, HostMsg::Signal(SignalKind::ConsoleClose));
    assert_eq!(
        *spy.calls.lock().unwrap(),
        vec![(RescueReason::ConsoleClose, 1)]
    );
}

#[test]
fn 受信スレッドが先に退避していればメインは書き直さない() {
    let (mut e, spy) = with_spy();
    e.start();
    e.input(InputEvent::Text("x".into()));
    // コンソールハンドラのスレッドが先に書いた (メインを待たない、02 §11.2.1)
    let ctl = e.host.emergency();
    std::thread::spawn(move || ctl.run(RescueReason::Signal, Duration::from_secs(1)))
        .join()
        .unwrap();
    e.host
        .step(&mut e.fe, HostMsg::Signal(SignalKind::Interrupt));
    assert_eq!(
        spy.calls.lock().unwrap().len(),
        1,
        "退避はプロセスで 1 回だけ"
    );
}

#[test]
fn 保存済みの文書しか無ければ退避する文書は無い() {
    let (mut e, spy) = with_spy();
    e.start();
    e.host
        .step(&mut e.fe, HostMsg::Fatal(FatalReason::InputThreadDied));
    assert_eq!(*spy.calls.lock().unwrap(), vec![(RescueReason::Fatal, 0)]);
}

#[test]
fn 設定の診断は最初の_frame_の後にメッセージとして出す() {
    let l = eve_config::load_str("[editor]\ntab_width = 0\n");
    let mut e = env_with(HostInit {
        config: Some(l.config),
        config_reports: vec![("config.toml".to_owned(), l.diagnostics)],
        ..HostInit::default()
    });
    e.start();
    assert_eq!(e.probe.render_count(), 2, "最初の Frame の後に再描画する");
    let screen = e
        .probe
        .last_ascii(AsciiOptions {
            show_chrome: true,
            ..AsciiOptions::default()
        })
        .unwrap();
    assert!(screen.contains("config.toml:2"), "{screen}");
}

/// 時計を進めて期限の tick を処理し、積まれたジョブを実行して結果を Host に返す。
fn advance_and_run(e: &mut Env, ms: u64) {
    e.clock.advance(eve_core::Millis(ms));
    e.host.step(&mut e.fe, HostMsg::Tick);
    e.jobs.run_jobs();
    for r in e.jobs.take_results() {
        e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
    }
}

#[test]
fn 正常終了ではスワップを消し_異常終了では残す() {
    // 正常終了 (破棄して終了): 消す
    let mut e = env();
    e.start();
    e.input(InputEvent::Text("abc".into()));
    advance_and_run(&mut e, 2000);
    assert_eq!(e.fs.swap_count(), 1, "最後の入力から 2 秒後に書かれる");
    e.input(InputEvent::Key(KeyEvent::press(
        KeyCode::Char('q'),
        Modifiers::CTRL,
    )));
    assert_eq!(
        e.input(InputEvent::Key(KeyEvent::press(
            KeyCode::Char('d'),
            Modifiers::NONE
        ))),
        StepOutcome::Exit(ExitCode::OK)
    );
    assert_eq!(e.fs.swap_count(), 0, "正常終了ではスワップを消す");

    // 割り込み (異常終了): 復旧の材料なので残す
    let mut e = env();
    e.start();
    e.input(InputEvent::Text("abc".into()));
    advance_and_run(&mut e, 2000);
    assert_eq!(
        e.host
            .step(&mut e.fe, HostMsg::Signal(SignalKind::Interrupt)),
        StepOutcome::Exit(ExitCode::INTERRUPTED)
    );
    assert_eq!(e.fs.swap_count(), 1, "異常終了ではスワップを残す");
}

// spec: 03 §9.7.1 の (c) の「通常の終了」、01 §4.6
// verifies: FR-107
#[test]
fn スワップの片付けが応答しなくても_通常の終了で抜けられる() {
    let mut e = env();
    e.start();
    e.input(InputEvent::Text("abc".into()));
    advance_and_run(&mut e, 2000);
    assert_eq!(e.fs.swap_count(), 1);
    let (respond, until) = std::sync::mpsc::channel();
    e.fs.stall_discard_swap(until);
    // 見張り: 片付けを待ち続ける退行では、20 秒で応答を戻して (スワップが消えるので) 試験を失敗にする
    let (finished, watching) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let _ = watching.recv_timeout(Duration::from_secs(20));
        drop(respond);
    });
    let key = |c: char, m: Modifiers| InputEvent::Key(KeyEvent::press(KeyCode::Char(c), m));
    e.input(key('q', Modifiers::CTRL));
    assert_eq!(
        e.input(key('d', Modifiers::NONE)),
        StepOutcome::Exit(ExitCode::OK),
        "片付けを待ち続けない"
    );
    assert_eq!(e.probe.restore_count(), 1);
    assert_eq!(e.fs.swap_count(), 1, "残ったスワップは次の起動で扱う");
    drop(finished);
    watchdog.join().expect("見張りはパニックしない");
}

#[test]
fn 保存を中止して終了すると_dirty_な文書を退避してから_restore_する() {
    let (mut e, spy) = with_spy();
    e.fs.set_file(&eve_core::FsPath::from("/w/a.txt"), b"hello");
    e.start();
    e.host.editor_mut().open_initial(Some("/w/a.txt"), false);
    e.jobs.run_jobs();
    for r in e.jobs.take_results() {
        e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
    }
    e.input(InputEvent::Text("x".into()));
    let key = |c: char, m: Modifiers| InputEvent::Key(KeyEvent::press(KeyCode::Char(c), m));
    // 保存を始める (ジョブは実行待ちのまま) → 終了 → 5 秒を超えたら確認が出る
    e.input(key('s', Modifiers::CTRL));
    assert_eq!(e.input(key('q', Modifiers::CTRL)), StepOutcome::Continue);
    e.clock.advance(eve_core::Millis(5000));
    e.host.step(&mut e.fe, HostMsg::Tick);
    let screen = e
        .probe
        .last_ascii(AsciiOptions {
            show_chrome: true,
            ..AsciiOptions::default()
        })
        .unwrap();
    assert!(
        screen.contains("Enter 決定"),
        "確認ダイアログが出る: {screen}"
    );
    // 「保存を中止して終了」: 取消しの結果を受けたら、退避してから終了する (期限で開いた確認なので、待ちが明けてから打つ)
    e.clock.advance(eve_core::CONFIRM_KEY_WAIT_MS);
    e.input(key('q', Modifiers::NONE));
    e.jobs.run_jobs();
    let mut out = StepOutcome::Continue;
    for r in e.jobs.take_results() {
        out = e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
        if matches!(out, StepOutcome::Exit(_)) {
            break;
        }
    }
    assert_eq!(out, StepOutcome::Exit(ExitCode::OK));
    assert_eq!(
        *spy.calls.lock().unwrap(),
        vec![(RescueReason::QuitAbortedSave, 1)],
        "取り消した保存の文書は dirty のままなので退避する"
    );
    assert_eq!(
        *spy.budgets.lock().unwrap(),
        vec![eve_host::RESCUE_BUDGET_UNBOUNDED],
        "「保存を中止して終了」の退避は時間予算なし (02 §11.2.1)"
    );
    assert_eq!(e.probe.restore_count(), 1);
}

/// 状態ディレクトリが応答しない書き手の偽物: `write` は、呼ばれたら終わらない代わりに panic する。
#[derive(Default)]
struct StuckState {
    avoided: Mutex<Vec<(RescueReason, usize)>>,
}

impl RescueWriter for StuckState {
    fn write(
        &self,
        _docs: &[Arc<DocSnapshot>],
        _reason: RescueReason,
        _received: std::time::Instant,
        _budget: Duration,
    ) -> RescueOutcome {
        panic!("応答しない状態ディレクトリに書こうとした (本番ならここで止まる)");
    }

    fn write_avoiding_state_dir(
        &self,
        docs: &[Arc<DocSnapshot>],
        reason: RescueReason,
        _received: std::time::Instant,
        _budget: Duration,
    ) -> RescueOutcome {
        self.avoided.lock().unwrap().push((reason, docs.len()));
        RescueOutcome {
            total: docs.len(),
            written: docs.len(),
            stored: docs.len(),
            complete: true,
            fallback: true,
            ..RescueOutcome::default()
        }
    }
}

// spec: 02 §11.2.1 の「応答しない退避先」、03 §9.7 の「退避先に書く間の終了」
// verifies: FR-107
#[test]
fn 退避先への書込が終わらないまま中止して終了すると_代替の退避先に書いて終わる() {
    let writer = Arc::new(StuckState::default());
    let mut e = env_with(HostInit {
        rescue_writer: Some(writer.clone()),
        ..HostInit::default()
    });
    e.fs.set_file(&eve_core::FsPath::from("/w/a.txt"), b"hello");
    e.start();
    e.host.editor_mut().open_initial(Some("/w/a.txt"), false);
    let run = |e: &mut Env| {
        e.jobs.run_jobs();
        for r in e.jobs.take_results() {
            e.host.step(&mut e.fe, HostMsg::Job(Box::new(r)));
        }
    };
    run(&mut e);
    e.input(InputEvent::Text("x".into()));
    let key = |c: char, m: Modifiers| InputEvent::Key(KeyEvent::press(KeyCode::Char(c), m));
    // 保存が失敗し、「退避先に保存」を選ぶ。その書込は終わらない (ジョブを走らせない)
    e.fs.fail_next(
        eve_testkit::FsOp::WriteAtomic,
        eve_core::FsErrorKind::DiskFull,
    );
    e.input(key('s', Modifiers::CTRL));
    run(&mut e);
    // 保存の結果で開いた確認なので、待ちが明けてから打つ (04 §8.3.1)
    e.clock.advance(eve_core::CONFIRM_KEY_WAIT_MS);
    e.input(key('r', Modifiers::NONE));
    assert!(e.host.editor_mut().state_dir_busy());
    e.input(key('q', Modifiers::CTRL));
    e.input(key('q', Modifiers::CTRL));
    assert_eq!(
        e.input(key('q', Modifiers::NONE)),
        StepOutcome::Continue,
        "書込の終わりを 2 秒まで待つ (03 §9.7.1 の (c))"
    );
    e.clock.advance(eve_core::Millis(2_000));
    assert_eq!(
        e.host.step(&mut e.fe, HostMsg::Tick),
        StepOutcome::Exit(ExitCode::OK)
    );
    assert_eq!(
        *writer.avoided.lock().unwrap(),
        vec![(RescueReason::QuitAbortedSave, 1)]
    );
    let o = e.host.emergency().outcome().expect("結果を bin が読む");
    assert!(o.complete && o.fallback, "{o:?}");
    assert_eq!(e.probe.restore_count(), 1);
}

// spec: 02 §11.2.1 の「応答しない退避先」、03 §9.7.1 の (b)・(c)
// verifies: FR-107
#[test]
fn スワップの書込が終わらないまま中止して終了しても_代替の退避先に書いて終わる() {
    let writer = Arc::new(StuckState::default());
    let mut e = env_with(HostInit {
        rescue_writer: Some(writer.clone()),
        ..HostInit::default()
    });
    e.fs.set_file(&eve_core::FsPath::from("/w/a.txt"), b"hello");
    e.start();
    e.host.editor_mut().open_initial(Some("/w/a.txt"), false);
    e.run_jobs();
    e.input(InputEvent::Text("x".into()));
    // スワップの書込が `io` を止め、保存はその後ろに並ぶ
    e.jobs.stall_io(true);
    e.clock.advance(eve_core::Millis(2_000));
    e.host.step(&mut e.fe, HostMsg::Tick);
    assert!(e.host.editor_mut().state_dir_busy());
    let key = |c: char, m: Modifiers| InputEvent::Key(KeyEvent::press(KeyCode::Char(c), m));
    e.input(key('s', Modifiers::CTRL));
    e.input(key('q', Modifiers::CTRL));
    e.input(key('q', Modifiers::CTRL));
    assert_eq!(
        e.input(key('q', Modifiers::NONE)),
        StepOutcome::Continue,
        "取消しの結果は届かない"
    );
    e.clock.advance(eve_core::Millis(2_000));
    assert_eq!(
        e.host.step(&mut e.fe, HostMsg::Tick),
        StepOutcome::Exit(ExitCode::OK)
    );
    assert_eq!(
        *writer.avoided.lock().unwrap(),
        vec![(RescueReason::QuitAbortedSave, 1)]
    );
}

// ---- `--readonly` で開いた標準入力の文書の退避 (03 §9.2.2 の「スワップと緊急退避」・§10.1 の「対象」、v0.5 の M29) ----

/// 退避の書き手のスパイと、標準入力を渡した Env。
fn with_spy_stdin(fake: &eve_testkit::FakeStdin) -> (Env, Arc<Spy>) {
    let spy = Arc::new(Spy::default());
    let e = env_stdin(
        HostInit {
            rescue_writer: Some(spy.clone()),
            ..HostInit::default()
        },
        Some(Arc::new(fake.clone())),
    );
    (e, spy)
}

// verifies: AC-FR-120-3
#[test]
fn シグナルの緊急退避は_readonly_の標準入力の文書も数に入れる() {
    // `cmd | evoeditor --readonly -` を読み終えた後に端末が切れた (SIGHUP): 変更なしでも、読み直せないので退避する
    let fake = eve_testkit::FakeStdin::chunks(
        b"journal
",
        3,
    );
    let (mut e, spy) = with_spy_stdin(&fake);
    e.host
        .start(
            &mut e.fe,
            &[eve_core::InitialFile {
                target: eve_core::InitialTarget::Stdin(eve_core::StdinKind::Stream),
                line: None,
                col: None,
            }],
            true,
        )
        .unwrap();
    assert_eq!(e.run_jobs(), StepOutcome::Continue);
    assert_eq!(
        e.host.emergency_slots().len(),
        1,
        "読み終えた時点で公開する"
    );
    assert_eq!(
        e.host.step(&mut e.fe, HostMsg::Signal(SignalKind::Hangup)),
        StepOutcome::Exit(ExitCode::INTERRUPTED)
    );
    assert_eq!(*spy.calls.lock().unwrap(), vec![(RescueReason::Signal, 1)]);
}

#[expect(
    clippy::disallowed_methods,
    reason = "試験: 起動の後に `--readonly` の標準入力の文書を足すため、EditorState::open_stdin を直に呼ぶ"
)]
// verifies: AC-FR-120-3
#[test]
fn 保存を中止して終了の退避は_readonly_の標準入力の文書も数に入れる() {
    // 03 §9.7 (f): 「保存を中止して終了」の退避の対象は緊急退避と同じ (確認の文言「保存していない内容は退避します」)
    let fake = eve_testkit::FakeStdin::chunks(
        b"journal
",
        3,
    );
    let (mut e, spy) = with_spy_stdin(&fake);
    e.fs.set_file(&eve_core::FsPath::from("/w/a.txt"), b"hello");
    e.start();
    e.host.editor_mut().open_initial(Some("/w/a.txt"), false);
    e.run_jobs();
    // a.txt を表示したまま、`--readonly` の標準入力の文書を足して読み終える
    let stdin_doc = e.host.editor_mut().state_mut().open_stdin(
        eve_core::OpenOptions {
            user_read_only: true,
            ..eve_core::OpenOptions::default()
        },
        eve_core::StdinKind::Stream,
    );
    e.run_jobs();
    let d = e.host.editor().state().document(stdin_doc).expect("文書");
    assert!(!d.is_dirty(), "--readonly は変更なし");
    e.input(InputEvent::Text("x".into()));
    let key = |c: char, m: Modifiers| InputEvent::Key(KeyEvent::press(KeyCode::Char(c), m));
    // a.txt の保存を始める (ジョブは実行待ちのまま) → 終了 → 5 秒を超えたら確認が出る → 「保存を中止して終了」
    e.input(key('s', Modifiers::CTRL));
    assert_eq!(e.input(key('q', Modifiers::CTRL)), StepOutcome::Continue);
    e.clock.advance(eve_core::Millis(5000));
    e.host.step(&mut e.fe, HostMsg::Tick);
    // 期限で開いた確認なので、待ちが明けてから打つ (04 §8.3.1)
    e.clock.advance(eve_core::CONFIRM_KEY_WAIT_MS);
    e.input(key('q', Modifiers::NONE));
    assert_eq!(e.run_jobs(), StepOutcome::Exit(ExitCode::OK));
    assert_eq!(
        *spy.calls.lock().unwrap(),
        vec![(RescueReason::QuitAbortedSave, 2)],
        "取り消した保存の a.txt と、--readonly の標準入力の文書"
    );
}

// spec: 03 §9.7.1 の (c)、05 §4.1 の「置換中の計数」(スレッドを作るので eve-core に置けない。R11)
// verifies: NFR-301
#[test]
fn 置換を始めるのと門を閉じるのが競っても_どちらか一方だけが勝つ() {
    for _ in 0..200 {
        let c = eve_core::ReplacingCount::default();
        // 同時に始める (スレッドを起こす時間の差で、いつも同じ側が先に着かないように)
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let worker = {
            let (c, start) = (c.clone(), std::sync::Arc::clone(&start));
            std::thread::spawn(move || {
                start.wait();
                c.guard("a.txt")
            })
        };
        start.wait();
        let closed = c.close_if_idle();
        let guard = worker.join().expect("パニックしない");
        // ガードを取って返したスレッドは持ったまま終わるので、門が閉じたのは取れなかったときだけ
        assert_ne!(closed, guard.is_some());
    }
}
