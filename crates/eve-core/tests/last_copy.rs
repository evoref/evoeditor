//! 未保存の内容の写しを失わない規則と、応答しない状態ディレクトリ (docs/03 §9.7.1、Issue #708・#709・#710)。

use eve_core::{Args, FsErrorDetail, FsErrorKind, FsPath, JobError, JobResult, LoadState};
use eve_testkit::{FsOp, Harness};
use eve_view::{DocumentId, Effect, QuitRescue};

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";
const TEXT: &str = "あいう\n";
/// `TEXT` の `Shift_JIS`。
const SJIS_TEXT: &[u8] = b"\x82\xa0\x82\xa2\x82\xa4\n";

fn rescue(h: &Harness) -> Option<QuitRescue> {
    h.effects().iter().find_map(|e| match e {
        Effect::Quit { rescue, .. } => Some(*rescue),
        _ => None,
    })
}

fn confirm(h: &Harness) -> Option<&'static str> {
    h.editor.state().confirm_name()
}

fn dirty(h: &Harness, doc: DocumentId) -> bool {
    h.editor.state().document(doc).is_some_and(|d| d.is_dirty())
}

fn snapshot(h: &Harness, doc: DocumentId) -> Option<String> {
    h.editor
        .emergency_snapshot(doc)
        .map(|s| String::from_utf8(s.to_vec()).expect("UTF-8"))
}

/// a.txt を開いた (編集していない)。
fn opened() -> Harness {
    let mut h = Harness::new().with_file(A, TEXT.as_bytes());
    h.open(A);
    h.run_jobs();
    h
}

/// `save` の保存を直接上書きにして、書込の結果を `kind` にする (事前バックアップの失敗 → 「バックアップなしで上書き」)。
fn save_in_place(h: &mut Harness, save: impl Fn(&mut Harness), kind: FsErrorKind) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::BackupFailed);
    save(h);
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog", "上書きの確認");
    h.fs.fail_next(FsOp::WriteInPlace, kind);
    h.answer(0);
}

fn set_sjis(h: &mut Harness) {
    h.cmd_with(
        "file.set_encoding",
        Args::new().with_str("encoding", "shift_jis"),
    );
}

fn save(h: &mut Harness) {
    h.cmd("file.save");
}

fn quit(h: &mut Harness) {
    h.cmd("app.quit");
}

/// 編集していない文書の直接上書きが途中で失敗し、失敗の確認が出た状態 (元のファイルは前半だけ)。
fn clean_in_place_failed() -> (Harness, DocumentId) {
    let mut h = opened();
    let doc = h.doc_id();
    assert!(!h.is_dirty());
    save_in_place(
        &mut h,
        set_sjis,
        FsErrorKind::InPlaceFailed { backup: None },
    );
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save_failed"));
    assert_ne!(h.fs_read(A).as_deref(), Some(TEXT.as_bytes()), "壊れている");
    h.clear_log();
    (h, doc)
}

// ---------- #709: 保存の失敗の種類と「変更あり」 ----------

// spec: 03 §9.7.1 の (a)
// verifies: FR-107
#[test]
fn 直接上書きの途中で失敗したら_編集していない文書も変更ありにする() {
    // `Esc` → 終了: 未保存の確認で止まる
    let (mut h, doc) = clean_in_place_failed();
    assert!(dirty(&h, doc));
    h.keys("esc");
    quit(&mut h);
    assert_eq!((confirm(&h), rescue(&h)), (Some("unsaved"), None));
    // 「退避先に保存」の書込中に閉じる: 確認を出す
    let (mut h, _) = clean_in_place_failed();
    h.answer_key("r");
    h.cmd("buffer.close");
    assert_eq!(confirm(&h), Some("unsaved_close"));
    // 「退避先に保存」の書込中に「中止して終了」: 緊急退避の対象になる
    let (mut h, doc) = clean_in_place_failed();
    h.answer_key("r");
    quit(&mut h);
    quit(&mut h);
    h.answer(1);
    h.advance_ms(2000);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert_eq!(snapshot(&h, doc).as_deref(), Some(TEXT));
    // 「退避先に保存」の書込中に終了: 書けても、場所を読む前に終わらない
    let (mut h, _) = clean_in_place_failed();
    h.answer_key("r");
    quit(&mut h);
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert_eq!((confirm(&h), rescue(&h)), (Some("unsaved"), None));
}

// spec: 03 §9.7.1 の (a) (Undo / Redo で変更なしに戻らない。次の保存で変更なしになる)
// verifies: FR-107
#[test]
fn 途中で失敗した保存の後は_undo_でも変更なしに戻らず_次の保存で戻る() {
    let mut h = opened();
    let doc = h.doc_id();
    h.text("x");
    save_in_place(&mut h, save, FsErrorKind::InPlaceFailed { backup: None });
    h.run_jobs();
    h.keys("esc");
    h.cmd("edit.undo");
    assert_eq!(h.doc_text(), TEXT, "開いたときの内容");
    assert!(dirty(&h, doc), "元のファイルは開いたときの内容ではない");
    h.cmd("edit.redo");
    assert!(dirty(&h, doc));
    h.cmd("edit.undo");
    // 照合で外部の変更と同じ扱いになり、確認を経て保存する
    save(&mut h);
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog", "外部変更の確認");
    h.answer_key("o");
    h.run_jobs();
    assert_eq!(h.fs_read(A).as_deref(), Some(TEXT.as_bytes()));
    assert!(!dirty(&h, doc), "保存できたら変更なし");
}

/// 保存の失敗。
#[derive(Debug)]
struct Failure {
    op: FsOp,
    kind: FsErrorKind,
    detail: Option<FsErrorDetail>,
    /// 変更なしの文書を変更ありにするか。
    suspect: bool,
}

/// 保存の失敗の種類 (03 §9.7.1 の (a) の表)。
fn failures() -> Vec<Failure> {
    let backup = || FsPath::from("/w/a.txt.evo-old");
    let new = |op, kind, suspect| Failure {
        op,
        kind,
        detail: None,
        suspect,
    };
    let mut v = vec![
        new(
            FsOp::WriteInPlace,
            FsErrorKind::InPlaceFailed { backup: None },
            true,
        ),
        new(
            FsOp::WriteInPlace,
            FsErrorKind::InPlaceFailed {
                backup: Some(backup()),
            },
            true,
        ),
        new(
            FsOp::WriteAtomic,
            FsErrorKind::ReplacedMovedToBackup { backup: backup() },
            true,
        ),
        new(
            FsOp::WriteAtomic,
            FsErrorKind::Conflict { current: None },
            false,
        ),
    ];
    // 置換に失敗し、元のファイルが無傷と確かめられない (Unix の rename)
    // と、新規ファイルの第 3 の退路の失敗 (空のファイルが残った・他のプログラムが開いている見込み)
    let uncertain = FsErrorDetail::TargetUncertain;
    for (kind, detail) in [
        (FsErrorKind::Other, uncertain.clone()),
        (FsErrorKind::PermissionDenied, uncertain.clone()),
        (FsErrorKind::Busy, uncertain),
        (
            FsErrorKind::Other,
            FsErrorDetail::EmptyFileLeft { in_use: false },
        ),
        (
            FsErrorKind::Other,
            FsErrorDetail::EmptyFileLeft { in_use: true },
        ),
    ] {
        v.push(Failure {
            op: FsOp::WriteAtomic,
            kind,
            detail: Some(detail),
            suspect: true,
        });
    }
    v.push(Failure {
        op: FsOp::WriteAtomic,
        kind: FsErrorKind::Other,
        detail: Some(FsErrorDetail::NewFileUnsupported),
        suspect: false,
    });
    for kind in [
        FsErrorKind::SourceFailed,
        FsErrorKind::DiskFull,
        FsErrorKind::PermissionDenied,
        FsErrorKind::BackupFailed,
        FsErrorKind::NotFound,
    ] {
        v.push(new(FsOp::WriteInPlace, kind.clone(), false));
        v.push(new(FsOp::WriteAtomic, kind, false));
    }
    v
}

/// `f` の失敗で `save` を始める (結果は届いていない)。
fn start_failing(h: &mut Harness, f: &Failure, save: impl Fn(&mut Harness)) {
    if f.op == FsOp::WriteInPlace {
        save_in_place(h, save, f.kind.clone());
        return;
    }
    match &f.detail {
        Some(d) => h.fs.fail_next_with(f.op, f.kind.clone(), d.clone()),
        None => h.fs.fail_next(f.op, f.kind.clone()),
    }
    save(h);
}

/// 実行待ちの先頭の保存を失敗させ、届く結果を `err` にする (Port が返さない失敗)。
fn finish_with(h: &mut Harness, err: JobError) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    let mut out = h.run_one_job_held();
    assert_eq!(out.len(), 1, "保存の結果だけ");
    for o in &mut out {
        assert!(matches!(o.body, JobResult::Failed { .. }));
    }
    let job = out.remove(0).job;
    h.deliver(vec![eve_core::JobOutput {
        job,
        body: JobResult::Failed { err },
    }]);
}

type Err = fn() -> JobError;

/// Port を経ない保存の失敗と、変更なしの文書を変更ありにするか。
const JOB_FAILURES: &[(&str, Err, bool)] = &[
    ("Panic", || JobError::Panic, true),
    (
        "OutOfMemory",
        || JobError::OutOfMemory { requested: 1 },
        true,
    ),
    ("VerifyFailed", || JobError::VerifyFailed, false),
    ("Cancelled", || JobError::Cancelled, false),
];

// spec: 03 §9.7.1 の (a) の表
// verifies: FR-107
#[test]
fn 保存の失敗の種類ごとに_変更ありにするかが表のとおり() {
    for f in failures() {
        let mut h = opened();
        let doc = h.doc_id();
        start_failing(&mut h, &f, set_sjis);
        h.run_jobs();
        assert_eq!(dirty(&h, doc), f.suspect, "{f:?}");
    }
    for (name, err, suspect) in JOB_FAILURES {
        let mut h = opened();
        let doc = h.doc_id();
        set_sjis(&mut h);
        finish_with(&mut h, err());
        assert_eq!(dirty(&h, doc), *suspect, "{name}");
        h.run_jobs();
        assert_eq!(h.doc_text(), TEXT, "{name}: 内容は変えない");
    }
}

// spec: 03 §9.7.1 の (a) の表 (閉じた文書・「保存を中止して終了」でも同じ)
// verifies: FR-107
#[test]
fn ワーカーの失敗でも_閉じた文書と中止して終了で_元のファイルを信じない() {
    for (name, err, suspect) in JOB_FAILURES {
        let mut h = opened();
        set_sjis(&mut h);
        let doc = h.doc_id();
        h.editor.state_mut().close_document(doc);
        finish_with(&mut h, err());
        h.run_jobs();
        let written = h.fs.recovery_written();
        assert_eq!(!written.is_empty(), *suspect, "{name}: 退避先に書く");
        assert!(h.editor.state().closing_consistent(), "{name}");

        let mut h = opened();
        let doc = h.doc_id();
        set_sjis(&mut h);
        quit(&mut h);
        quit(&mut h);
        h.answer(1);
        // 取消しの結果の代わりに、この失敗が届く
        let job = match h.run_one_job_held().first() {
            Some(o) => o.job,
            None => panic!("{name}: 保存の結果"),
        };
        h.deliver(vec![eve_core::JobOutput {
            job,
            body: JobResult::Failed { err: err() },
        }]);
        assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments), "{name}");
        assert_eq!(snapshot(&h, doc).is_some(), *suspect, "{name}: 緊急退避");
    }
}

// spec: 03 §9.7.1 の (a) の表の `TargetUncertain`、05 §4.1 手順 8 (取消しより優先して返す)
// verifies: FR-107
#[test]
fn 置換に失敗して無傷と確かめられなければ_取消しを送った後でも変更ありにする() {
    let mut h = opened();
    let doc = h.doc_id();
    let failure =
        || eve_core::FsError::with_detail(FsErrorKind::Other, FsErrorDetail::TargetUncertain);
    assert!(failure().target_suspect());
    assert!(!eve_core::FsError::new(FsErrorKind::Other).target_suspect());
    set_sjis(&mut h);
    quit(&mut h);
    quit(&mut h);
    h.answer(1);
    let job = h.run_one_job_held()[0].job;
    h.deliver(vec![eve_core::JobOutput {
        job,
        body: JobResult::Failed {
            err: JobError::Fs(failure()),
        },
    }]);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert_eq!(snapshot(&h, doc).as_deref(), Some(TEXT));
}

// spec: 03 §9.7.1 の (a) の「直接上書きの書込中」
// verifies: FR-107
#[test]
fn 直接上書きの書込中は_変更なしの文書も緊急退避の対象にする() {
    let mut h = opened();
    let doc = h.doc_id();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::BackupFailed);
    set_sjis(&mut h);
    assert_eq!(
        snapshot(&h, doc),
        None,
        "原子的置換の間は元のファイルがある"
    );
    h.run_jobs();
    h.editor.take_snapshot_updates();
    h.answer(0);
    assert!(h.editor.take_snapshot_updates().contains(&doc));
    assert_eq!(snapshot(&h, doc).as_deref(), Some(TEXT));
    h.run_jobs();
    assert_eq!(snapshot(&h, doc), None, "書けたら外す");
    assert!(h.editor.take_snapshot_updates().contains(&doc));
}

// spec: 03 §9.7.1 の (a) の「変更なしの文書の「退避先に保存」」
// verifies: FR-107
#[test]
fn 変更なしに戻した文書を退避先に書けても_終了をやめて場所を読ませる() {
    let mut h = opened();
    h.text("x");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    save(&mut h);
    h.run_jobs();
    h.answer_key("r");
    h.cmd("edit.undo");
    assert!(!h.is_dirty());
    quit(&mut h);
    h.run_jobs();
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("info.save.to_recovery")
    );
    assert_eq!(rescue(&h), None, "読む前に終わらない");
    quit(&mut h);
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7.1 の (a) の「拒否された保存の要求」、03 §9.8 の「破棄」
// verifies: FR-107
#[test]
fn 読み取り専用で拒否された保存の要求も_破棄の答えを取り消す() {
    for command in ["file.save", "file.save_all"] {
        let mut h = Harness::new().with_file(A, b"aaa").with_file(B, b"bbb");
        h.open(A);
        h.run_jobs();
        h.text("x");
        h.open(B);
        h.run_jobs();
        h.text("y");
        h.cmd("file.toggle_read_only");
        quit(&mut h);
        h.text("d");
        assert_eq!(confirm(&h), Some("unsaved"), "a.txt の確認");
        h.text("s");
        h.open(B);
        h.cmd(command);
        h.run_jobs();
        assert_ne!(rescue(&h), Some(QuitRescue::None), "{command}");
    }
}

// ---------- 写しの性質 (失敗の種類 × 経路 × 終わり方) ----------

/// 内容 `text` の写しがどこかにあるか。退避を伴わずに終了したなら、公開物とスワップは数えない (書かれない・消される)。
fn has_copy(h: &Harness, text: &str) -> bool {
    let same = |b: &[u8]| b == text.as_bytes() || (text == TEXT && b == SJIS_TEXT);
    let on_disk = |p: &String| h.fs.read(p).is_some_and(|b| same(&b));
    if h.fs.paths().iter().any(on_disk) || h.fs.recovery_written().iter().any(|b| same(b)) {
        return true;
    }
    rescue(h) != Some(QuitRescue::None)
        && (0..32).map(DocumentId).any(|d| {
            h.fs.swap_of(d).is_some_and(|b| same(&b)) || snapshot(h, d).is_some_and(|s| s == text)
        })
}

type Step = fn(&mut Harness);

fn esc(h: &mut Harness) {
    h.keys("esc");
}

/// 「退避先に保存」のキー (確認が出ていなければ、文字として入る)。
fn to_recovery(h: &mut Harness) {
    if confirm(h).is_some() {
        h.settle_confirm();
    }
    h.text("r");
}

/// 「保存を中止して終了」を選ぶ (その確認が出ているとき)。
fn abort(h: &mut Harness) {
    if confirm(h) == Some("quit_saving") {
        h.answer(1);
    }
}

/// 終わり方 (どれも「破棄」と答えない)。
const ENDINGS: &[(&str, &[Step])] = &[
    ("Esc → 終了", &[esc, quit, Harness::run_jobs]),
    (
        "退避先に保存 → 終了",
        &[to_recovery, quit, Harness::run_jobs],
    ),
    (
        "退避先に保存 → 閉じる → 終了",
        &[
            to_recovery,
            |h| {
                h.cmd("buffer.close");
            },
            Harness::run_jobs,
            esc,
            quit,
            Harness::run_jobs,
        ],
    ),
    (
        "退避先にも書けない → 終了",
        &[
            |h| {
                h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
                to_recovery(h);
            },
            Harness::run_jobs,
            quit,
            Harness::run_jobs,
        ],
    ),
    (
        "退避先が応答しない → 中止して終了",
        &[
            |h| {
                h.stall_io(true);
                to_recovery(h);
            },
            quit,
            quit,
            abort,
            |h| h.advance_ms(2000),
        ],
    ),
    (
        "保存し直して応答しない → 中止して終了",
        &[
            esc,
            |h| h.stall_io(true),
            save,
            quit,
            quit,
            abort,
            |h| h.advance_ms(2000),
        ],
    ),
];

/// 保存の経路と、その前に編集するか (しなければ、元のファイルだけが写し)。
const ROUTES: &[(&str, bool, Step)] = &[
    ("編集していない文書の set_encoding", false, set_sjis),
    ("編集した文書の保存", true, save),
    ("全保存", true, |h| {
        h.cmd("file.save_all");
    }),
    ("終了の連鎖の保存", true, |h| {
        h.cmd("app.quit");
        h.text("s");
    }),
];

// spec: 03 §9.7.1 の「規則」
// verifies: FR-107
#[test]
fn どの失敗とどの終わり方でも_破棄と答えない限り写しが残る() {
    for f in failures() {
        for (route, edit, start) in ROUTES {
            // 全保存は直接上書きの確認を出さない (失敗の一覧に載る)
            if *route == "全保存" && f.op == FsOp::WriteInPlace {
                continue;
            }
            for (ending, steps) in ENDINGS {
                let name = format!("{f:?} / {route} / {ending}");
                let mut h = opened();
                if *edit {
                    h.text("x");
                }
                let text = h.doc_text();
                start_failing(&mut h, &f, start);
                h.run_jobs();
                assert!(has_copy(&h, &text), "{name}: 失敗の直後");
                for (i, step) in steps.iter().enumerate() {
                    // 終了した後に続きは無い
                    if rescue(&h).is_some() {
                        break;
                    }
                    // 確認の出ていない経路では、`r` などが文書への入力になる: 残るべき内容も変わる
                    let before = (h.doc_id(), h.doc_text());
                    step(&mut h);
                    let typed = h.doc_id() == before.0 && h.doc_text() != before.1;
                    assert!(
                        typed || has_copy(&h, &text),
                        "{name}: {i} {:?}",
                        h.messages()
                    );
                    if typed {
                        break;
                    }
                }
            }
        }
    }
}

// spec: 03 §9.7.1 (閉じた文書。変更なしで閉じても、途中の失敗なら写しを残す)
// verifies: FR-107
#[test]
fn 閉じた文書の保存がどの種類で失敗しても_退避も失敗しても写しが残る() {
    for f in failures() {
        for edit in [false, true] {
            for recovery_fails in [false, true] {
                let name = format!("{f:?} edit={edit} recovery_fails={recovery_fails}");
                let mut h = opened();
                let doc = h.doc_id();
                if edit {
                    h.text("x");
                }
                let text = h.doc_text();
                start_failing(&mut h, &f, if edit { save } else { set_sjis });
                h.editor.state_mut().close_document(doc);
                if recovery_fails {
                    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
                }
                h.run_jobs();
                assert!(has_copy(&h, &text), "{name}: 失敗の後");
                quit(&mut h);
                h.run_jobs();
                assert!(has_copy(&h, &text), "{name}: 終了の要求の後");
            }
        }
    }
}

// ---------- #708: 閉じた文書の保存と退避の失敗 ----------

/// 保存中に閉じた a.txt の保存も、自動の退避も失敗した。`between` は、保存の失敗と退避の失敗の間の操作。
fn closed_and_both_failed(between: impl Fn(&mut Harness)) -> (Harness, DocumentId) {
    let mut h = opened();
    h.text("x");
    let doc = h.doc_id();
    save(&mut h);
    h.editor.state_mut().close_document(doc);
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    h.run_one_job();
    between(&mut h);
    h.run_jobs();
    (h, doc)
}

// spec: 03 §9.7.1 の「閉じた文書の保存と退避の失敗」、03 §9.8 の不変条件 4、04 §15.2 の `msg.save.recovery_failed_reopened`
// verifies: FR-107
#[test]
fn 閉じた文書の保存も退避も失敗したら_変更ありの文書として開き直す() {
    let (mut h, doc) = closed_and_both_failed(|_| {});
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("msg.save.recovery_failed_reopened")
    );
    assert!(dirty(&h, doc), "同じ ID の変更ありの文書");
    assert_ne!(h.doc_id(), doc, "表示は切り替えない");
    assert_eq!(snapshot(&h, doc).as_deref(), Some("xあいう\n"));
    // 終了の確認・スワップ・保存がそのまま効く
    quit(&mut h);
    assert_eq!((confirm(&h), rescue(&h)), (Some("unsaved"), None));
    h.keys("esc");
    h.advance_ms(0);
    h.advance_ms(10_000);
    h.run_jobs();
    assert!(h.fs.swap_of(doc).is_some());
    h.open(A);
    h.run_jobs();
    assert_eq!(h.doc_id(), doc);
    h.cmd("edit.undo");
    assert_eq!(h.doc_text(), TEXT, "Undo 履歴も残る");
    h.cmd("edit.redo");
    save(&mut h);
    h.run_jobs();
    assert_eq!(h.fs_read(A).as_deref(), Some("xあいう\n".as_bytes()));
    assert!(!dirty(&h, doc));
}

// spec: 03 §9.7.1 (終了を求められていたら、終了をやめる)
// verifies: FR-107
#[test]
fn 開き直すときに終了を求められていたら_終了をやめる() {
    let (mut h, doc) = closed_and_both_failed(quit);
    assert!(dirty(&h, doc));
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    quit(&mut h);
    assert_eq!((confirm(&h), rescue(&h)), (Some("unsaved"), None));
}

// spec: 03 §9.7.1 (同じファイルの文書を既に開き直していたら、元のパスを外した無題の文書にする)、03 §9.8
// verifies: FR-107
#[test]
fn 同じファイルを既に開き直していたら_無題の文書として戻す() {
    let (h, doc) = closed_and_both_failed(|h| {
        h.open(A);
    });
    let d = h.editor.state().document(doc).expect("開き直した");
    assert!(d.path.is_none(), "同じファイルを二重に開かない");
    assert!(d.is_dirty());
    assert_eq!(snapshot(&h, doc).as_deref(), Some("xあいう\n"));
    assert_ne!(h.doc_id(), doc);
    assert_eq!(h.doc_path().as_deref(), Some(A));
    assert_eq!(h.doc_text(), TEXT);
}

// spec: 03 §9.7.1 (秘密ファイルだったことを覚える)、07 §5.12.2
#[test]
fn 無題の文書として戻しても_秘密ファイルの扱いを保つ() {
    let path = "/w/.env";
    let mut h = Harness::new().with_file(path, b"KEY=1\n");
    h.open(path);
    h.run_jobs();
    h.text("x");
    let doc = h.doc_id();
    save(&mut h);
    h.editor.state_mut().close_document(doc);
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    h.run_one_job();
    h.open(path);
    h.run_jobs();
    let d = h.editor.state().document(doc).expect("開き直した");
    assert!(d.path.is_none());
    assert!(h.editor.emergency_snapshot(doc).expect("公開物").sensitive);
    h.advance_ms(0);
    h.advance_ms(10_000);
    h.run_jobs();
    assert!(h.fs.swap_of(doc).is_none(), "スワップに書かない");
}

// ---------- #710: 応答しない状態ディレクトリ ----------

/// 終わらないジョブを先頭に作る手順と、その名前 (`io` は応答しない)。終わると、a.txt は変更あり。
const STALLS: &[(&str, Step)] = &[
    ("スワップの書込", |h| {
        h.text("y");
        h.advance_ms(0);
        h.advance_ms(2000);
    }),
    ("スワップの削除", |h| {
        h.stall_io(false);
        h.text("y");
        h.advance_ms(0);
        h.advance_ms(2000);
        h.run_jobs();
        h.stall_io(true);
        h.cmd("edit.undo");
        h.advance_ms(0);
        h.text("z");
    }),
    ("別のファイルを開く読込", |h| {
        let a = h.doc_id();
        h.text("y");
        h.open(B);
        let args = Args::new().with_str("path", A);
        h.cmd_with("file.open", args);
        assert_eq!(h.doc_id(), a);
    }),
    ("退避先への書込", |h| {
        h.stall_io(false);
        h.text("y");
        h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
        h.cmd("file.save");
        h.run_jobs();
        h.stall_io(true);
        h.answer_key("r");
    }),
];

// spec: 03 §9.7.1 の (b)・(c)、02 §11.2.1 の「応答しない退避先」
// verifies: FR-107
#[test]
fn 状態ディレクトリのどのジョブが応答しなくても_保存を中止して終了で抜けられる() {
    for (name, stall) in STALLS {
        // 応答しないのが 1 件目だけのときも、後ろに別の文書の保存があるときも抜けられる
        let mut h = opened().with_file(B, b"bbb").with_file("/w/c.txt", b"ccc");
        h.open("/w/c.txt");
        h.run_jobs();
        h.text("c");
        h.advance_ms(0);
        h.advance_ms(2000);
        h.run_jobs();
        h.open(A);
        h.stall_io(true);
        stall(&mut h);
        assert_eq!(h.pending_jobs(), 1, "{name}");
        assert!(h.editor.state_dir_busy(), "{name}");
        let doc = h.doc_id();
        let text = h.doc_text();
        assert!(h.is_dirty(), "{name}");
        h.open("/w/c.txt");
        save(&mut h);
        quit(&mut h);
        quit(&mut h);
        assert_eq!(confirm(&h), Some("quit_saving"), "{name}");
        h.answer(1);
        h.run_jobs();
        assert_eq!(rescue(&h), None, "{name}: 取消しの結果は届かない");
        let now = h.editor.state().now();
        assert!(
            h.editor
                .next_deadline()
                .is_some_and(|t| t > now && t <= now + eve_core::Millis(2000)),
            "{name}: Host が起きる期限"
        );
        h.advance_ms(1999);
        assert_eq!(rescue(&h), None, "{name}");
        h.advance_ms(1);
        assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments), "{name}");
        assert!(h.editor.state_dir_busy(), "{name}: 代替の退避先に先に書く");
        assert_eq!(snapshot(&h, doc).as_deref(), Some(text.as_str()), "{name}");
        assert!(
            h.replacing.guard(A).is_none(),
            "{name}: 応答が戻っても、元のファイルを置き換えられない"
        );
    }
}

// spec: 03 §9.7.1 の (c) (置き換えている最中は、今までどおり待つ)
// verifies: FR-107
#[test]
fn 元のファイルを置き換えている最中は_2_秒を過ぎても終わるまで待つ() {
    let mut h = opened();
    h.text("x");
    h.stall_io(true);
    save(&mut h);
    let guard = h.replacing.guard(A).expect("門は開いている");
    quit(&mut h);
    quit(&mut h);
    h.answer(1);
    for _ in 0..100 {
        h.advance_ms(1000);
        assert_eq!(rescue(&h), None);
        let now = h.editor.state().now();
        assert!(
            h.editor.next_deadline().is_some_and(|t| t > now),
            "過ぎた期限を返し続けない (NFR-204)"
        );
    }
    // 置換が終わり、結果が届く前: 次の見直しで終わる
    drop(guard);
    h.advance_ms(100);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
}

// spec: 03 §9.7.1 の (c) (保存が終わって結果が届けば、その結果を採る)
// verifies: FR-107
#[test]
fn 待つ間に保存が終われば_2_秒を待たずに終了する() {
    let mut h = opened();
    h.text("x");
    save(&mut h);
    let saved = h.run_one_job_held();
    quit(&mut h);
    quit(&mut h);
    h.answer(1);
    assert_eq!(rescue(&h), None);
    h.deliver(saved);
    assert!(!h.is_dirty());
    assert!(rescue(&h).is_some());
    assert!(
        h.replacing.guard(A).is_none(),
        "待ちを打ち切らずに確定しても、門は閉じる"
    );
}

// spec: 03 §9.7.1 の (c) (確定のときは常に門を閉じ、待つ間は新しい保存を始めない)
// verifies: FR-107, NFR-301
#[test]
fn 保存を中止して終了の間は新しい保存を始めず_確定したら置き換えられない() {
    type Save = fn(&mut Harness);
    let saves: &[(&str, Save)] = &[
        ("file.save", save),
        ("file.save_all", |h| {
            h.cmd("file.save_all");
        }),
        ("file.set_encoding", set_sjis),
        ("名前を付けて保存の確かめの後", |h| {
            h.cmd_with("file.save_as", Args::new().with_str("path", "/w/n.txt"));
        }),
    ];
    for (name, start) in saves {
        let mut h = opened().with_file(B, b"bbb");
        h.open(B);
        h.run_jobs();
        h.text("y");
        h.open(A);
        h.text("x");
        save(&mut h);
        quit(&mut h);
        quit(&mut h);
        h.answer(1);
        h.open(B);
        let b = h.doc_id();
        start(&mut h);
        h.run_jobs();
        assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments), "{name}");
        assert_eq!(h.fs_read(B).as_deref(), Some(&b"bbb"[..]), "{name}");
        assert_eq!(snapshot(&h, b).as_deref(), Some("ybbb"), "{name}");
        assert_eq!(h.fs_read("/w/n.txt"), None, "{name}");
        assert!(h.replacing.guard(B).is_none(), "{name}: 門");
    }
}

// spec: 03 §9.7.1 の (c) (待つジョブが無くても、置換中なら確定しない)
#[test]
fn 待つジョブが無くても_置換中の計数が残る間は確定しない() {
    let mut h = opened();
    h.text("x");
    save(&mut h);
    let saved = h.run_one_job_held();
    quit(&mut h);
    quit(&mut h);
    h.answer(1);
    let guard = h.replacing.guard(A).expect("門は開いている");
    h.deliver(saved);
    assert_eq!(rescue(&h), None);
    let now = h.editor.state().now();
    assert!(h.editor.next_deadline().is_some_and(|t| t > now));
    drop(guard);
    h.advance_ms(100);
    assert!(rescue(&h).is_some());
}

// ---------- 再読込と保存・閉じる (控えの不変条件) ----------

/// 外部の変更の確認 (コマンド) の後ろに、`save` の保存を並べた。スワップがある。
fn check_then_save(edit: bool) -> (Harness, DocumentId) {
    let mut h = opened();
    let doc = h.doc_id();
    if edit {
        h.text("x");
        h.advance_ms(0);
        h.advance_ms(2000);
        h.run_jobs();
        assert_eq!(h.fs.swap_count(), 1);
    }
    h.fs.set_file(&FsPath::from(A), b"external");
    h.cmd("file.check_external_changes");
    if edit {
        save(&mut h);
    } else {
        set_sjis(&mut h);
    }
    assert_eq!(h.pending_jobs(), 2);
    h.clear_log();
    (h, doc)
}

// spec: 03 §9.5 の「保存中の外部変更の確認」、03 §9.7.1 の「控えの不変条件」
// verifies: FR-107, FR-117
#[test]
fn 保存中に届いた外部変更の確認は_再読込も確認もしない() {
    for edit in [false, true] {
        let (mut h, doc) = check_then_save(edit);
        let text = h.doc_text();
        h.run_one_job();
        assert_eq!(confirm(&h), None, "edit={edit}");
        assert_eq!(h.messages(), ["info.save.in_progress"], "edit={edit}");
        let st = h.editor.state().document(doc).map(|d| d.load_state);
        assert_eq!(st, Some(LoadState::Ready), "edit={edit}: 読み直さない");
        // 保存自身が照合して、外部の変更を黙って上書きしない
        h.run_jobs();
        assert_eq!(h.fs_read(A).as_deref(), Some(&b"external"[..]));
        assert!(confirm(&h).is_some(), "edit={edit}: 競合の確認");
        assert_eq!(h.doc_text(), text);
    }
}

// spec: 03 §9.5 の「保存中の外部変更の確認」(確認を出している間に保存が始まったとき)
// verifies: FR-107, FR-117
#[test]
fn 保存中は再読込を始めない() {
    let mut h = opened();
    let doc = h.doc_id();
    h.text("x");
    h.fs.set_file(&FsPath::from(A), b"external");
    h.cmd("file.check_external_changes");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("external_modified"));
    // `when` を経ない保存 (確認の間はコマンドでは始まらない)
    h.editor.state_mut().request_save();
    assert_eq!(h.pending_jobs(), 1, "保存");
    h.answer(0);
    assert_eq!(h.pending_jobs(), 1, "再読込は始めない");
    let st = h.editor.state().document(doc).map(|d| d.load_state);
    assert_eq!(st, Some(LoadState::Ready));
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("info.save.in_progress")
    );
}

// spec: 03 §9.5 の「保存中の外部変更の確認」(フォーカス復帰は保存の後に確かめ直す)
// verifies: FR-117
#[test]
fn 保存中に届いたフォーカス復帰の確認は_保存が終わってから確かめ直す() {
    let mut h = opened();
    h.text("x");
    h.focus(false);
    h.focus(true);
    save(&mut h);
    assert_eq!(h.pending_jobs(), 2);
    h.run_one_job();
    assert_eq!(confirm(&h), None);
    // 保存が終わった後、確かめ直す前に外部で変わった
    h.run_one_job();
    assert!(!h.is_dirty());
    h.fs.set_file(&FsPath::from(A), b"external");
    h.advance_ms(0);
    h.run_jobs();
    assert_eq!(h.doc_text(), "external", "確かめ直して読み直す");
}

// spec: 03 §9.7.1 の「控えの不変条件」の (2)
// verifies: FR-107
#[test]
fn 再読込中の文書を閉じて控えても_保存の失敗で退避し_控えとスワップを残さない() {
    let mut h = opened();
    let doc = h.doc_id();
    h.text("x");
    h.advance_ms(0);
    h.advance_ms(2000);
    h.run_jobs();
    save(&mut h);
    // 入口は塞いであるので、状態を直に作る (控えの受け止めの確かめ)
    let d = h.editor.state_mut().document_mut(doc).expect("文書");
    d.load_state = LoadState::Loading;
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.editor.state_mut().close_document(doc);
    assert_eq!(snapshot(&h, doc).as_deref(), Some("xあいう\n"));
    h.run_one_job();
    assert!(h.editor.state().closing_consistent());
    h.run_jobs();
    assert_eq!(h.fs.recovery_written(), ["xあいう\n".as_bytes()]);
    h.advance_ms(10_000);
    h.run_jobs();
    assert_eq!(h.fs.swap_count(), 0);
}

// spec: 03 §9.7.1 の (b) の「触れないもの」
#[test]
fn 状態ディレクトリに触れないジョブだけなら_応答しないとみなさない() {
    let mut h = opened();
    assert!(!h.editor.state_dir_busy());
    h.text("x");
    h.cmd_with("file.save_as", Args::new().with_str("path", "/w/n.txt"));
    assert_eq!(h.pending_jobs(), 1, "保存先の確かめ (metadata)");
    assert!(!h.editor.state_dir_busy());
}

/// 起動時の痕跡の走査が途中 (記録 2 件) で、変更ありの a.txt の保存が待ち、「保存を中止して終了」を選んだ状態。`stalled` なら、
/// 走査が `io` を占めたまま応答しない。
fn aborting_during_leftover_scan(stalled: bool) -> Harness {
    let mut h = Harness::builder()
        .defer_start()
        .file(A, TEXT.as_bytes())
        .build();
    h.serial_io();
    for i in 1..=2 {
        let target = format!("/mnt/x/{i}.txt");
        h.fs.add_inflight(eve_core::InflightRecord {
            tmp: Some(FsPath::from(format!("{target}.eve-tmp").as_str())),
            target: FsPath::from(target.as_str()),
            pid: 100,
            started_at: None,
            method: eve_core::SaveMethod::Atomic,
            backup: None,
            backup_recorded: false,
            backup_complete: false,
            flag: FsPath::from(format!("/s/inflight/{i}.toml").as_str()),
            malformed: false,
        });
    }
    h.editor.open_initial(Some(A), false);
    while h.pending_jobs() > 1 {
        assert!(h.run_one_job());
    }
    assert!(h.run_one_job(), "記録の列挙");
    assert_eq!(h.pending_jobs(), 1, "走査の続き");
    assert!(h.editor.state_dir_busy(), "区切って譲る間も、終わるまで真");
    h.text("x");
    h.stall_io(stalled);
    save(&mut h);
    quit(&mut h);
    quit(&mut h);
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.answer(1);
    assert_eq!(rescue(&h), None, "保存の取消しの結果を待つ");
    h
}

// 走査は利用者のボリュームも調べる。応答していれば次の区切りで終わらせ、残りの T を待たず、代替の退避先にも回さない
// spec: 03 §9.7.1 の (b)・(c)
// verifies: FR-107
#[test]
fn 痕跡の走査の途中で中止して終了すると_次の区切りで走査をやめて終わる() {
    let mut h = aborting_during_leftover_scan(false);
    assert_eq!(h.pending_jobs(), 2, "走査の続きと保存");
    assert!(h.run_one_job());
    assert!(h.run_one_job());
    assert_eq!(h.pending_jobs(), 0, "走査の続きを積まない");
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(!h.editor.state_dir_busy(), "状態ディレクトリに退避する");
    assert_eq!(h.fs.inflight_records().len(), 2, "次の起動でまた調べる");
}

// spec: 03 §9.7.1 の (b)・(c)
// verifies: FR-107
#[test]
fn 痕跡の走査が応答しないまま中止して終了しても_2_秒で抜けて代替の退避先に回る() {
    let mut h = aborting_during_leftover_scan(true);
    h.run_jobs();
    h.advance_ms(1999);
    assert_eq!(rescue(&h), None);
    h.advance_ms(1);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(h.editor.state_dir_busy());
}
