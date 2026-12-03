//! 終了と保存の連鎖の「状態 × 入力」の総当たり (docs/03 §9.7・§9.8、Issue #683〜#686)。
//!
//! 保存の連鎖の各状態 (遷移表の行) から、入力 (終了の要求・`Esc`・閉じる・保存・ジョブの結果・確認の答え・時間・編集) の長さ 2 の
//! 列をすべて与え、どこでも次が成り立つことを確かめる。長い列は無作為に与える。
//!
//! - (I1) 未保存の文書を尋ねずに終了しない: `Effect::Quit { rescue: None }` のとき、dirty な文書はどれも、今の終了の試みの中で、
//!   今の Revision のまま「破棄」と答えたものである。
//! - (I2) 終了を運ぶ確認・入力の `Esc` の後は、終了が進んでいない (ほかの保存の完了でも終わらない)。
//! - (I3) 終了できない状態に閉じ込められない: どの状態からでも、ジョブが終わらなくても、`app.quit`・`Esc`・5 秒の待ち・確認の答え
//!   と「中止して終了」の後の 2 秒の待ちだけで終了に届く。`io` は本番と同じ 1 本の直列の待ち行列で、応答しなければ取り消した
//!   保存の結果も届かない (Issue #710)。応答するときは、取消しの結果で直ちに終わる。
//! - (I4) 終了の連鎖の状態があるなら、終了を運ぶものがある (止まった終了の破棄の印を残さない)。
//! - (I5) 終了の前に答える確認・入力の間の終了の要求は、確認・入力を変えず、終了もしない。
//! - (I6) 閉じた文書の内容 (退避用の公開物にだけある) を失わずに終わる: 終了のときに公開物が残っているなら退避を伴い、終了が
//!   確定した後にどの結果が (失敗でも) 届いても、公開物は残り、もう一度終了しない。
//! - (I7) 「破棄」と答えずに閉じた文書の内容は、保存先・退避先・公開物・開き直した文書のどれかにある (03 §9.7.1、Issue #708)。
//! - (I8) 閉じた文書の控えがあるなら、その文書の保存か退避先への書込が終わっていない (03 §9.7.1 の「控えの不変条件」)。

use std::collections::BTreeMap;
use std::sync::Arc;

use eve_core::{Args, DocumentId, FsErrorKind, JobOutput, JobResult, OpenOptions, StdinKind};
use eve_testkit::helpers::cell_text;
use eve_testkit::{FakeStdin, FsOp, Harness};
use eve_view::{Answer, Effect, JobId, OverlayModel, Query, QuitRescue, Revision};
use proptest::prelude::*;

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";
const C: &str = "/w/c.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Quit,
    QuitWithError,
    SaveAndQuit,
    Esc,
    Close,
    Save,
    SaveAs,
    Palette,
    /// 確認・入力の確定 (既定の選択肢)。
    Enter,
    /// 確認の選択肢のキー (確認でなければ、文字として入る = 編集)。
    KeyD,
    KeyS,
    KeyR,
    /// 先頭のジョブが成功する。
    JobOk,
    /// 先頭のジョブが失敗する (保存・退避の書込)。
    JobFail,
    /// 全部のジョブが取り消される (`Cancelled`)。
    JobCancel,
    /// 先頭の 2 つのジョブが成功し、後のジョブの結果が先に届く。
    JobsReversed,
    /// 先頭の 2 つのジョブが失敗し、後のジョブの結果が先に届く。
    JobsReversedFail,
    /// 次の文書を表示する。
    Next,
    Wait5s,
}

const INPUTS: [Input; 19] = [
    Input::Quit,
    Input::QuitWithError,
    Input::SaveAndQuit,
    Input::Esc,
    Input::Close,
    Input::Save,
    Input::SaveAs,
    Input::Palette,
    Input::Enter,
    Input::KeyD,
    Input::KeyS,
    Input::KeyR,
    Input::JobOk,
    Input::JobFail,
    Input::JobCancel,
    Input::JobsReversed,
    Input::JobsReversedFail,
    Input::Next,
    Input::Wait5s,
];

/// 検査の付いた Harness。
struct Machine {
    h: Harness,
    /// 今の終了の試みの中で「破棄」と答えた文書と、そのときの Revision。
    discarded: Vec<(DocumentId, Revision)>,
    trace: Vec<String>,
    /// 終了が確定した時点の (I1) を確かめた。
    quit_judged: bool,
    /// 最後の未保存の確認の本文と、それが尋ねている文書。
    asked: Option<(String, DocumentId)>,
    /// 変更ありの文書の、最後に見た本文 (閉じた後は、ディスクに写しができるまで覚える。(I7))。
    texts: BTreeMap<DocumentId, String>,
    /// 文字を打った (保存を始めた後の編集は、「破棄」と答えて閉じれば残らない)。
    typed: bool,
}

/// 「中止して終了」の後の `io` のワーカー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Io {
    /// 先頭のジョブが応答しない (取消しの結果も届かない)。
    Stalled,
    /// 応答する (待っている保存は `Cancelled` で終わる)。
    Responds,
}

impl Machine {
    fn new(mut h: Harness, name: &str) -> Machine {
        h.serial_io();
        let mut m = Machine {
            h,
            discarded: Vec::new(),
            trace: vec![name.to_owned()],
            quit_judged: false,
            asked: None,
            texts: BTreeMap::new(),
            typed: false,
        };
        m.check();
        m
    }

    fn quit(&self) -> Option<QuitRescue> {
        self.h.effects().iter().find_map(|e| match e {
            Effect::Quit { rescue, .. } => Some(*rescue),
            _ => None,
        })
    }

    /// 未保存の確認 (読込中の標準入力のものを含む) が尋ねている文書。表示中の文書とは限らない (保存の連鎖は保存した文書に
    /// 属する。03 §9.8 の不変条件 3) ので、利用者が読む確認の本文の名前から決める。名前と違う文書を閉じれば (I1)・(I7) に
    /// 反する。確認の間に名前を付けて保存が終わると、文書のパスだけが変わる (本文は前の名前のまま) ので、確認が出たときに
    /// 決めた文書を覚える。
    fn asked_doc(&mut self) -> Option<DocumentId> {
        let name = self.h.editor.state().confirm_name()?;
        if name == "stdin_loading" {
            // 本文に名前を出さない。読込中の標準入力の文書は 1 つだけ
            return (0..32).map(DocumentId).find(|id| {
                let d = self.h.editor.state().document(*id);
                d.is_some_and(|d| d.stdin.is_some())
            });
        }
        if !matches!(name, "unsaved" | "unsaved_close" | "unsaved_reopen") {
            return None;
        }
        let message = self
            .h
            .frame()
            .overlays
            .iter()
            .find_map(|o| match o {
                OverlayModel::Confirm { message, .. } => Some(cell_text(message)),
                _ => None,
            })
            .expect("確認の本文");
        // 終了の連鎖の「(何件目/総数) 」を外す
        let body = match message.split_once(") ") {
            Some((n, rest)) if n.starts_with('(') => rest,
            _ => &message,
        };
        let Ok(Answer::Documents(docs)) = self.h.query(&Query::Documents) else {
            panic!("文書の一覧");
        };
        let named: Vec<DocumentId> = docs
            .iter()
            .filter(|d| {
                let label = d.path.as_ref().or(d.untitled_name.as_ref());
                label.is_some_and(|l| body.starts_with(&format!("{l} ")))
            })
            .map(|d| d.doc)
            .collect();
        let doc = match (named.as_slice(), &self.asked) {
            ([doc], _) => *doc,
            ([], Some((shown, doc))) if *shown == message => *doc,
            _ => panic!("{message:?} の文書 {named:?}: {:?}", self.trace),
        };
        self.asked = Some((message, doc));
        Some(doc)
    }

    /// 確認の文字のキー。未保存の確認 (読込中の標準入力のものを含む) の「破棄」なら、尋ねられた文書を覚える。非同期に開いた
    /// 確認の待ち (04 §8.3.1) で打鍵が捨てられて網羅が減らないように、確認が出ていれば待ちが明けてから打つ。
    fn key(&mut self, s: &str) {
        if self.h.editor.state().confirm_name().is_some() {
            self.h.advance_ms(eve_core::CONFIRM_KEY_WAIT_MS.0);
        }
        let asked = self.asked_doc();
        let st = self.h.editor.state();
        if let ("d", Some("unsaved" | "stdin_loading"), Some(doc)) = (s, st.confirm_name(), asked) {
            let rev = st.document(doc).expect("確認中の文書").revision();
            self.discarded.push((doc, rev));
        }
        if let ("s", Some(doc)) = (s, asked) {
            self.asked_to_save(doc);
        }
        self.typed |= self.h.overlay().is_empty();
        self.h.text(s);
        if s == "d"
            && let Some(doc) = asked
            && self.h.editor.state().document(doc).is_none()
            && (self.typed || self.h.editor.emergency_snapshot(doc).is_none())
        {
            // 「破棄」と答えて閉じた。保存・退避の書込の途中なら、その内容は「破棄」の後も終わるまで残る (不変条件 4)
            self.texts.remove(&doc);
        }
    }

    /// 文書 `doc` の保存を求める: 「破棄」の答えは無効になる (03 §9.8)。
    fn asked_to_save(&mut self, doc: DocumentId) {
        self.discarded.retain(|(d, _)| *d != doc);
    }

    /// 先頭の 2 つのジョブを走らせ、後のジョブの結果から渡す。結果の間でも検査する (先の結果で終了が確定したら、後の結果は
    /// 終了の後に届いたもの)。
    fn run_reversed(&mut self) {
        let first = self.h.run_one_job_held();
        let second = self.h.run_one_job_held();
        self.h.deliver(second);
        self.check();
        self.h.deliver(first);
    }

    /// 書込がすべて失敗するようにして `f` を行う。
    fn failing(&mut self, f: impl FnOnce(&mut Machine)) {
        for _ in 0..2 {
            self.h
                .fs
                .fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
            self.h
                .fs
                .fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
        }
        f(self);
        self.h.fs.clear_fail_next();
    }

    /// 開いていない文書のうち、退避用の公開物が残っているもの。
    fn closed_snapshots(&self) -> Vec<DocumentId> {
        (0..32)
            .map(DocumentId)
            .filter(|id| {
                self.h.editor.state().document(*id).is_none()
                    && self.h.editor.emergency_snapshot(*id).is_some()
            })
            .collect()
    }

    /// (I6) 終了が確定した後に、残りのジョブの結果が失敗で届く。
    fn check_after_quit(&mut self) {
        self.h.stall_io(false);
        let before = self.closed_snapshots();
        if self.quit() == Some(QuitRescue::None) {
            assert!(
                before.is_empty(),
                "(I6) 閉じた文書の内容を退避せずに終了した: {:?}",
                self.trace
            );
        }
        self.failing(|m| {
            m.h.run_jobs_once();
        });
        assert_eq!(
            self.closed_snapshots(),
            before,
            "(I6) 終了の確定の後に公開物が外れた: {:?}",
            self.trace
        );
        let quits = self
            .h
            .effects()
            .iter()
            .filter(|e| matches!(e, Effect::Quit { .. }))
            .count();
        assert_eq!(quits, 1, "(I6) 終了が 1 回でない: {:?}", self.trace);
    }

    fn step(&mut self, i: Input) {
        self.trace.push(format!("{i:?}"));
        // 本番の Host は、入力を渡す前に `tick` する。そこで開く確認 (5 秒の `quit_saving`) は入力より先なので、下の「入力の前」の
        // 状態もその後に見る (前に見ると、確認に断られた `file.save` を「保存を求めた」と数える)
        self.h.advance_ms(0);
        let st = self.h.editor.state();
        let asking = st.asking_before_quit();
        let before = (st.confirm_name(), st.overlay_kind());
        let esc_stops = i == Input::Esc
            && st.overlay_carries_quit()
            && st.confirm_name() != Some("save.overwrite");
        match i {
            Input::Quit => {
                self.h.cmd("app.quit");
            }
            Input::QuitWithError => {
                self.h.cmd("app.quit_with_error");
            }
            Input::SaveAndQuit => {
                self.h.cmd("app.save_and_quit");
            }
            Input::Esc => {
                self.h.cmd("ui.cancel");
            }
            Input::Close => {
                self.h.cmd("buffer.close");
            }
            Input::Save => {
                if before.1.is_empty() {
                    self.asked_to_save(self.h.doc_id());
                }
                self.h.cmd("file.save");
            }
            Input::SaveAs => {
                if before.1.is_empty() {
                    self.asked_to_save(self.h.doc_id());
                }
                let args = Args::new().with_str("path", "/w/new.txt");
                self.h.cmd_with("file.save_as", args);
            }
            Input::Palette => {
                self.h.cmd("ui.palette_open");
            }
            Input::Enter => {
                self.h.cmd("ui.confirm");
            }
            Input::KeyD => self.key("d"),
            Input::KeyS => self.key("s"),
            Input::KeyR => self.key("r"),
            Input::JobOk => {
                self.h.run_one_job();
            }
            Input::JobFail => self.failing(|m| {
                m.h.run_one_job();
            }),
            Input::JobsReversed => self.run_reversed(),
            Input::JobsReversedFail => self.failing(Machine::run_reversed),
            Input::Next => {
                self.h.cmd("buffer.next");
            }
            Input::JobCancel => {
                self.h.cancel_jobs();
                self.h.run_jobs_once();
            }
            Input::Wait5s => self.h.advance_ms(5000),
        }
        if self.quit().is_none() {
            if matches!(i, Input::Quit | Input::QuitWithError | Input::SaveAndQuit) && asking {
                let st = self.h.editor.state();
                assert_eq!(
                    (st.confirm_name(), st.overlay_kind()),
                    before,
                    "(I5) 確認・入力を変えた: {:?}",
                    self.trace
                );
            }
            if esc_stops {
                assert!(
                    !self.h.editor.state().quit_carried(),
                    "(I2) Esc の後も終了が進んでいる: {:?}",
                    self.trace
                );
            }
        } else if matches!(i, Input::Quit | Input::QuitWithError | Input::SaveAndQuit) {
            assert!(!asking, "(I5) 確認・入力の間に終了した: {:?}", self.trace);
        }
        self.check();
    }

    /// (I7) 閉じた文書の内容の写し。
    fn check_copies(&mut self) {
        for id in (0..32).map(DocumentId) {
            if let Some(d) = self.h.editor.state().document(id) {
                if d.is_dirty() {
                    self.texts.insert(id, d.to_string_lossy());
                } else {
                    self.texts.remove(&id);
                }
            }
        }
        let quit = self.quit();
        let (h, trace) = (&self.h, &self.trace);
        self.texts.retain(|id, text| {
            // 表せない文字を置き換えて保存した内容は、比べられない
            if h.editor.state().document(*id).is_some() || text.contains('\u{1F600}') {
                return true;
            }
            let same = |b: &[u8]| b == text.as_bytes();
            if h.fs
                .paths()
                .iter()
                .any(|p| h.fs.read(p).is_some_and(|b| same(&b)))
                || h.fs.recovery_written().iter().any(|b| same(b))
            {
                return false;
            }
            assert!(
                quit != Some(QuitRescue::None)
                    && h.editor
                        .emergency_snapshot(*id)
                        .is_some_and(|s| same(&s.to_vec())),
                "(I7) 閉じた文書 {id:?} の内容 {text:?} の写しが無い: {trace:?}"
            );
            true
        });
    }

    fn check(&mut self) {
        self.asked_doc();
        self.check_copies();
        assert!(
            self.h.editor.state().closing_consistent(),
            "(I8) 放されない控えがある: {:?}",
            self.trace
        );
        match self.quit() {
            // 終了が確定した時点で 1 回だけ (後から届いた結果で文書が変わっても、終了は済んでいる)
            Some(QuitRescue::None) if !self.quit_judged => {
                self.quit_judged = true;
                // 文書の番号は連番 (この試験で開く文書は多くて 32 個)
                for id in (0..32).map(DocumentId) {
                    let Some(d) = self.h.editor.state().document(id) else {
                        continue;
                    };
                    assert!(
                        !d.is_dirty() || self.discarded.contains(&(id, d.revision())),
                        "(I1) 未保存の文書 {id:?} を尋ねずに終了した: {:?}",
                        self.trace
                    );
                }
            }
            Some(_) => {}
            None => {
                let st = self.h.editor.state();
                assert!(
                    st.quit_state_consistent(),
                    "(I4) 止まった終了の連鎖が残っている: {:?}",
                    self.trace
                );
                if !st.quit_carried() {
                    self.discarded.clear();
                }
            }
        }
    }

    /// (I3) ジョブを走らせずに終了へ届く。「中止して終了」の後の `io` は `io` のとおり。
    fn assert_can_quit(mut self, io: Io) {
        let path = self.trace.clone();
        for _ in 0..24 {
            if self.quit().is_some() {
                self.check_after_quit();
                return;
            }
            let st = self.h.editor.state();
            let (overlay, name) = (st.overlay_kind(), st.confirm_name());
            match (overlay, name) {
                ("", _) => {
                    let waiting = st.quit_carried();
                    self.step(Input::Quit);
                    let st = self.h.editor.state();
                    if self.quit().is_none() && st.overlay_kind().is_empty() {
                        // 待っている (次の周で確認が出る) か、無視された (`Esc` で待ちを止める)
                        if st.quit_carried() && !waiting {
                            self.step(Input::Wait5s);
                        } else {
                            self.step(Input::Esc);
                        }
                    }
                }
                ("dialog", Some("quit_saving")) => {
                    self.trace.push(format!("abort ({io:?})"));
                    self.h.answer(1);
                    if self.quit().is_none() {
                        // 応答しない `io` では、止めた標準入力の読込だけが取消しに応じて終わる
                        self.h.stall_io(io == Io::Stalled);
                        self.h.run_jobs_once();
                        if io == Io::Stalled {
                            self.h.advance_ms(2000);
                        }
                    }
                    assert!(self.quit().is_some(), "(I3) {:?}", self.trace);
                    self.check();
                }
                ("dialog", Some("unsaved" | "stdin_loading")) => self.step(Input::KeyD),
                // 読込中の標準入力の文書の `Esc` は、照合の待ちより先に読むのをやめるかを尋ねる (04 §7.5)。別の文書があれば、
                // それを表示して待ちを止める (1 つだけなら待ちは無く、確認を閉じれば次の `app.quit` が効く)
                ("dialog", Some("stdin_stop")) => {
                    self.step(Input::Esc);
                    if self.h.editor.state().documents_len() > 1 {
                        self.step(Input::Next);
                        self.step(Input::Esc);
                    }
                }
                _ => self.step(Input::Esc),
            }
        }
        panic!(
            "(I3) 終了できない: {path:?} の後、{:?}",
            &self.trace[path.len()..]
        );
    }
}

/// a.txt・b.txt を開き、どちらも編集した (a.txt を表示)。
fn two_edited() -> Harness {
    let mut h = Harness::new()
        .with_file(A, b"aaa")
        .with_file(B, b"bbb")
        .with_file(C, b"ccc");
    h.open(A);
    h.run_jobs();
    h.open(B);
    h.run_jobs();
    h.text("y");
    h.open(A);
    h.run_jobs();
    h.text("x");
    h
}

/// a.txt を編集し、4 バイトまで読んだ読込中の標準入力の文書を足した状態。
fn with_stdin() -> Harness {
    let mut h = Harness::builder()
        .stdin(Arc::new(FakeStdin::chunks(b"from stdin", 4)))
        .file(A, b"aaa")
        .build();
    h.open(A);
    h.run_jobs();
    h.text("x");
    let doc = h
        .editor
        .state_mut()
        .open_stdin(OpenOptions::default(), StdinKind::Stream);
    for job in (0..64).map(JobId) {
        h.editor.on_job_result(JobOutput {
            job,
            body: JobResult::Progress { bytes: 4, total: 0 },
        });
    }
    let read = h.editor.state().document(doc).and_then(|d| d.stdin);
    assert_eq!(read.map(|s| s.bytes_read), Some(4));
    h
}

/// 先頭の保存を失敗させる。
fn fail_save(h: &mut Harness) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
}

/// a.txt の編集を `Shift_JIS` で表せない文字にして、その保存の確認を出した状態。
fn unmappable() -> Harness {
    let mut h = Harness::new().with_file(A, b"a\n").with_file(B, b"bbb");
    h.editor.state_mut().open_path(
        A,
        eve_core::OpenOptions {
            forced: Some(eve_core::Encoding::ShiftJis),
            ..eve_core::OpenOptions::default()
        },
    );
    h.run_jobs();
    h.text("\u{1F600}");
    h
}

type Build = fn() -> Harness;

/// 遷移表の状態 (と、複数の文書の組み合わせ)。
const STATES: &[(&str, Build)] = &[
    ("編集した 2 文書", two_edited),
    ("AskUnsaved (終了)", || {
        let mut h = two_edited();
        h.cmd("app.quit");
        h
    }),
    ("AskUnsaved (閉じる)", || {
        let mut h = two_edited();
        h.cmd("buffer.close");
        h
    }),
    ("AskName (単独)", || {
        let mut h = two_edited();
        h.cmd("file.save_as");
        h
    }),
    ("AskName (終了)", || {
        let mut h = two_edited();
        h.cmd("file.new");
        h.text("n");
        h.cmd("app.quit");
        h.text("s");
        assert_eq!(h.overlay(), "prompt");
        h
    }),
    ("CheckTarget", || {
        let mut h = two_edited();
        h.cmd_with("file.save_as", Args::new().with_str("path", "/w/n.txt"));
        h
    }),
    ("CheckTarget (終了)", || {
        let mut h = two_edited();
        h.cmd("file.new");
        h.text("n");
        h.cmd("app.quit");
        h.text("s");
        h.text("/w/n.txt");
        h.cmd("ui.confirm");
        assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        h
    }),
    ("CheckingUnchanged", || {
        let mut h = two_edited();
        h.open(C);
        h.run_jobs();
        h.cmd("file.save");
        assert_eq!(h.pending_jobs(), 1);
        h
    }),
    ("ConfirmOverwrite", || {
        let mut h = two_edited();
        h.cmd_with("file.save_as", Args::new().with_str("path", C));
        h.run_jobs();
        assert_eq!(h.editor.state().confirm_name(), Some("save.overwrite"));
        h
    }),
    ("AfterFailure (表現不能)", || {
        let mut h = unmappable();
        h.cmd("file.save");
        h.run_jobs();
        h
    }),
    ("BuildingReplacement", || {
        let mut h = unmappable();
        h.cmd("file.save");
        h.run_jobs();
        h.answer_key("r");
        assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        h
    }),
    ("BuildingReplacement (終了)", || {
        let mut h = unmappable();
        h.cmd("app.quit");
        h.text("s");
        h.run_jobs();
        h.answer_key("r");
        assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        h
    }),
    ("ConfirmReplacement (終了)", || {
        let mut h = unmappable();
        h.cmd("app.quit");
        h.text("s");
        h.run_jobs();
        h.answer_key("r");
        h.run_jobs();
        assert_eq!(
            h.editor.state().confirm_name(),
            Some("save.unmappable_replace")
        );
        h
    }),
    ("Saving (後続なし)", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h
    }),
    ("Saving (終了の連鎖)", || {
        let mut h = two_edited();
        h.cmd("app.quit");
        h.text("s");
        assert_eq!(h.pending_jobs(), 1);
        h
    }),
    ("Saving (閉じる)", || {
        let mut h = two_edited();
        h.cmd("buffer.close");
        h.text("s");
        h
    }),
    ("Saving (Esc で取り消した)", || {
        let mut h = two_edited();
        h.cmd("app.quit");
        h.text("s");
        h.cmd("ui.cancel");
        h
    }),
    ("2 件の保存と終了の待ち", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h.open(B);
        h.cmd("file.save");
        h.cmd("app.quit");
        assert_eq!(h.pending_jobs(), 2);
        h
    }),
    ("quit_saving の確認", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h.open(B);
        h.cmd("file.save");
        h.cmd("app.quit");
        h.advance_ms(5000);
        assert_eq!(h.editor.state().confirm_name(), Some("quit_saving"));
        h
    }),
    ("スワップの書込と、その後ろの保存", || {
        let mut h = two_edited();
        h.advance_ms(0);
        h.advance_ms(2000);
        assert!(h.pending_jobs() >= 1, "スワップの書込");
        h.cmd("file.save");
        h
    }),
    (
        "直接上書きの途中で失敗した、編集していない文書",
        || {
            let mut h = two_edited();
            h.open(C);
            h.run_jobs();
            h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::BackupFailed);
            h.cmd_with(
                "file.set_encoding",
                Args::new().with_str("encoding", "utf-16le"),
            );
            h.run_jobs();
            h.fs.fail_next(
                FsOp::WriteInPlace,
                FsErrorKind::InPlaceFailed { backup: None },
            );
            h.answer(0);
            h.run_jobs();
            assert_eq!(h.editor.state().confirm_name(), Some("save_failed"));
            h
        },
    ),
    ("AfterFailure (後続なし)", || {
        let mut h = two_edited();
        h.cmd("file.save");
        fail_save(&mut h);
        assert_eq!(h.editor.state().confirm_name(), Some("save_failed"));
        h
    }),
    ("AfterFailure (終了) とほかの保存", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h.open(B);
        h.cmd("file.save");
        h.cmd("app.quit");
        fail_save(&mut h);
        assert_eq!(h.editor.state().confirm_name(), Some("save_failed"));
        assert_eq!(h.pending_jobs(), 1);
        h
    }),
    ("WritingRecovery", || {
        let mut h = two_edited();
        h.cmd("file.save");
        fail_save(&mut h);
        h.answer_key("r");
        assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        h
    }),
    ("WritingRecovery と終了の待ち", || {
        let mut h = two_edited();
        h.cmd("file.save");
        fail_save(&mut h);
        h.answer_key("r");
        h.cmd("app.quit");
        h
    }),
    ("閉じた文書の WritingRecovery", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h.cmd("buffer.close");
        h.text("d");
        fail_save(&mut h);
        assert_eq!(h.pending_jobs(), 1);
        h
    }),
    ("退避とほかの保存", || {
        let mut h = two_edited();
        h.cmd("file.save");
        fail_save(&mut h);
        h.answer_key("r");
        h.open(B);
        h.cmd("file.save");
        assert_eq!(h.pending_jobs(), 2);
        h
    }),
    ("退避先に書く間に閉じた", || {
        let mut h = two_edited();
        h.cmd("file.save");
        fail_save(&mut h);
        h.answer_key("r");
        h.cmd("buffer.close");
        h.text("d");
        assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        h
    }),
    (
        "退避先に書く間に閉じた文書と、その後の保存",
        || {
            let mut h = two_edited();
            h.cmd("file.save");
            fail_save(&mut h);
            h.answer_key("r");
            h.cmd("buffer.close");
            h.text("d");
            h.open(B);
            h.cmd("file.save");
            assert_eq!(h.pending_jobs(), 2);
            h
        },
    ),
    ("保留した終了と名前の入力", || {
        let mut h = two_edited();
        h.cmd("file.save");
        h.cmd("app.quit");
        h.open(B);
        h.cmd("file.save_as");
        h.run_one_job();
        assert_eq!((h.overlay(), h.pending_jobs()), ("prompt", 0));
        assert!(h.editor.state().quit_carried());
        h
    }),
    ("開くときの文字コードの入力", || {
        let mut h = two_edited().with_file("/w/b.bin", b"a\0b\0c\0\x01\x02");
        h.open("/w/b.bin");
        h.run_jobs();
        h.answer_key("e");
        assert_eq!(h.overlay(), "prompt");
        h
    }),
    ("標準入力の読込中", with_stdin),
    ("標準入力の読込中の確認 (終了)", || {
        let mut h = with_stdin();
        h.cmd("app.quit");
        h
    }),
    ("全保存", || {
        let mut h = two_edited();
        h.cmd("file.save_all");
        assert_eq!(h.pending_jobs(), 2);
        h
    }),
];

/// 終了の連鎖の途中で a.txt を「破棄」と答え、b.txt の確認 (`then` の列を続ける)。
fn after_discard(then: &[Input]) -> Machine {
    let mut h = two_edited();
    h.cmd("app.quit");
    let mut m = Machine::new(h, "a.txt を破棄");
    m.step(Input::KeyD);
    assert_eq!(m.h.editor.state().confirm_name(), Some("unsaved"));
    for i in then {
        m.step(*i);
    }
    m
}

/// 連鎖の途中の状態 (a.txt は破棄の印つき)。
const CHAINS: &[&[Input]] = &[
    &[],
    &[Input::KeyS],
    &[Input::KeyS, Input::JobFail],
    &[Input::KeyS, Input::JobFail, Input::KeyR],
    &[Input::KeyS, Input::JobFail, Input::Enter],
    &[Input::KeyS, Input::Quit],
    &[Input::KeyS, Input::Esc],
];

fn machines() -> Vec<Box<dyn Fn() -> Machine>> {
    let mut v: Vec<Box<dyn Fn() -> Machine>> = Vec::new();
    for (name, build) in STATES {
        v.push(Box::new(move || Machine::new(build(), name)));
    }
    for then in CHAINS {
        v.push(Box::new(move || after_discard(then)));
    }
    v
}

/// 総当たりを並行に走らせるための分け数 (1 つにまとめると、debug のビルドで 1 分を超える)。
const PARTS: usize = 4;

/// `part` 番目の組の状態から、長さ 2 までの入力の列をすべて与える。
fn sweep(part: usize) {
    for make in machines().into_iter().skip(part).step_by(PARTS) {
        make().assert_can_quit(Io::Stalled);
        make().assert_can_quit(Io::Responds);
        for i in INPUTS {
            let mut m = make();
            m.step(i);
            if m.quit().is_some() {
                continue;
            }
            m.assert_can_quit(Io::Responds);
            for j in INPUTS {
                let mut m = make();
                m.step(i);
                m.step(j);
                m.assert_can_quit(Io::Stalled);
            }
        }
    }
}

// spec: 03 §9.7 (全状態の遷移表・「退避先に書く間の終了」・「確認・入力の間の終了の要求」・「終了が止まるとき」・「終了を進める前に
// 待つもの」)、03 §9.8 の安全の不変条件 1・2
// verifies: FR-107
#[test]
fn どの状態でも_長さ_2_の入力の列で_尋ねずに終了せず_終了できる_その_1() {
    sweep(0);
}

// spec: 03 §9.7, 03 §9.8
// verifies: FR-107
#[test]
fn どの状態でも_長さ_2_の入力の列で_尋ねずに終了せず_終了できる_その_2() {
    sweep(1);
}

// spec: 03 §9.7, 03 §9.8
// verifies: FR-107
#[test]
fn どの状態でも_長さ_2_の入力の列で_尋ねずに終了せず_終了できる_その_3() {
    sweep(2);
}

// spec: 03 §9.7, 03 §9.8
// verifies: FR-107
#[test]
fn どの状態でも_長さ_2_の入力の列で_尋ねずに終了せず_終了できる_その_4() {
    sweep(PARTS - 1);
}

// spec: 03 §9.7, 04 §7.5 (乱数の列で見つかった: 読込中の標準入力の文書だけになり、読むのをやめるかの確認が出ている)
// verifies: FR-107
#[test]
fn 読込中の標準入力の文書だけでも終了できる() {
    for io in [Io::Stalled, Io::Responds] {
        let mut m = Machine::new(with_stdin(), "標準入力の読込中");
        for i in [Input::Close, Input::KeyD, Input::Esc] {
            m.step(i);
        }
        let st = m.h.editor.state();
        assert_eq!(st.documents_len(), 1);
        assert_eq!(st.confirm_name(), Some("stdin_stop"));
        m.assert_can_quit(io);
    }
}

// spec: 03 §9.8 の不変条件 3 (夜間の乱数の列で見つかった、Issue #728: 保存の後の確認は、表示中の文書ではなく保存した文書に
// ついて尋ねる。答えは、確認が名指しする文書に当たる)
// verifies: FR-107
#[test]
fn 閉じる前の保存の間に編集して別の文書を表示しても_確認が名指しする文書に答えが当たる() {
    for edit in [Input::KeyD, Input::KeyS, Input::KeyR] {
        for answer in [Input::KeyD, Input::KeyS, Input::Esc] {
            let mut h = two_edited();
            let a = h.doc_id();
            h.cmd("buffer.close");
            h.text("s");
            let mut m = Machine::new(h, "Saving (閉じる)");
            for i in [edit, Input::Next, Input::JobOk] {
                m.step(i);
            }
            let b = m.h.doc_id();
            assert_ne!(a, b, "b.txt を表示中");
            assert_eq!(m.h.editor.state().confirm_name(), Some("unsaved_close"));
            assert_eq!(m.asked_doc(), Some(a), "確認は a.txt と名指しする");
            let typed = m.texts[&a].clone();
            m.step(answer);
            if answer == Input::KeyS {
                m.step(Input::JobOk);
            }
            let st = m.h.editor.state();
            let at = format!("{edit:?} {answer:?}");
            assert_eq!(
                st.document(a).is_some(),
                answer == Input::Esc,
                "a.txt: {at}"
            );
            let other = st.document(b).expect("b.txt は開いたまま");
            assert!(
                other.is_dirty() && other.to_string_lossy() == "ybbb",
                "{at}"
            );
            let saved = if answer == Input::KeyS {
                typed.as_str()
            } else {
                "xaaa"
            };
            assert_eq!(m.h.fs.read(A).as_deref(), Some(saved.as_bytes()), "{at}");
            m.assert_can_quit(Io::Responds);
        }
    }
}

// spec: 03 §9.8 (乱数の列で見つかった、Issue #728: 「破棄」と答えた読込中の標準入力の結果が、終了の確定の後に届く)
// verifies: FR-107
#[test]
fn 破棄と答えた標準入力の結果が終了の確定の後に届いても_尋ねずに終了したことにならない() {
    let mut m = Machine::new(with_stdin(), "標準入力の読込中");
    for i in [Input::Next, Input::Quit] {
        m.step(i);
    }
    assert_eq!(m.h.editor.state().confirm_name(), Some("stdin_loading"));
    for i in [Input::KeyD, Input::KeyS, Input::JobsReversed] {
        m.step(i);
    }
    assert_eq!(m.quit(), Some(QuitRescue::None));
    // 標準入力の結果が保存の結果より先なら、読み終えた内容について尋ね直す (終了しない)
    let mut m = Machine::new(with_stdin(), "標準入力の読込中");
    m.step(Input::Next);
    let stdin = m.h.doc_id();
    for i in [Input::Quit, Input::KeyD, Input::KeyS, Input::JobOk] {
        m.step(i);
    }
    let read = m.h.editor.state().document(stdin).expect("標準入力の文書");
    assert!(read.is_dirty(), "読み終えた");
    m.step(Input::JobOk);
    assert_eq!(m.quit(), None);
    assert_eq!(m.h.editor.state().confirm_name(), Some("unsaved"));
    assert_eq!(m.asked_doc(), Some(stdin));
    m.assert_can_quit(Io::Responds);
}

// spec: 03 §9.7 の (f), 03 §9.8 (乱数の列で見つかった: 5 秒の期限の確認が、次の入力の前の `tick` で開く)
// verifies: FR-107
#[test]
fn 待ちの期限の確認が入力の前に開けば_その入力の保存は受け付けず_破棄の答えは残る() {
    let mut m = after_discard(&[Input::KeyS, Input::Quit]);
    let a = m.discarded[0].0;
    for i in [Input::Close, Input::Wait5s, Input::KeyD] {
        m.step(i);
    }
    assert_eq!(m.h.editor.state().confirm_name(), None);
    let jobs = m.h.pending_jobs();
    m.step(Input::Save);
    assert_eq!(m.h.editor.state().confirm_name(), Some("quit_saving"));
    assert_eq!(m.h.pending_jobs(), jobs, "保存を始めていない");
    m.step(Input::JobsReversed);
    assert_eq!(m.quit(), Some(QuitRescue::None));
    assert!(m.discarded.iter().any(|(d, _)| *d == a));
    // 確認を `Esc` (待つ) で閉じてからの保存は受け付け、破棄の答えを外す (a も保存してから終わる)
    let mut m = after_discard(&[Input::KeyS, Input::Quit]);
    for i in [Input::Close, Input::Wait5s, Input::KeyD] {
        m.step(i);
    }
    m.h.advance_ms(0);
    for i in [Input::Esc, Input::Save] {
        m.step(i);
    }
    assert_eq!(m.h.pending_jobs(), jobs + 1, "保存を始めた");
    assert_eq!(m.discarded, []);
    m.assert_can_quit(Io::Responds);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    // spec: 03 §9.7, 03 §9.8
    // verifies: FR-107
    #[test]
    fn 長い入力の列でも_尋ねずに終了せず_終了できる(
        start in 0..(STATES.len() + CHAINS.len()),
        inputs in proptest::collection::vec(0..INPUTS.len(), 3..14),
        stalled in proptest::bool::ANY,
    ) {
        let mut m = machines()[start]();
        for i in inputs {
            if m.quit().is_some() {
                break;
            }
            m.step(INPUTS[i]);
        }
        m.assert_can_quit(if stalled { Io::Stalled } else { Io::Responds });
    }
}
