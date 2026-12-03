//! 元のファイルが無傷と言えない保存の失敗は、「変更していません」と言い切らず、元のファイルの状態を示す (docs/03 §9.7 の
//! 「元のファイルが無傷と言えない失敗の文」、Issue #732)。

use eve_core::{
    Args, Encoding, FsError, FsErrorDetail, FsErrorKind, FsPath, JobError, JobOutput, JobResult,
};
use eve_testkit::helpers::cell_text;
use eve_testkit::{FsOp, Harness};
use eve_view::{Effect, MessageLevel, OverlayModel};

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";
const BACKUP: &str = "/s/backup/a.bak";
const BACKUP2: &str = "/s/backup/a2.bak";
/// 無傷を言い切る文 (ja と en)。
const CLAIMS: [&str; 3] = ["変更していません", "書き換えていません", "not changed"];
const SUSPECT: &str = "(/w/a.txt は元の状態ではない可能性があります)";
const SUSPECT_BACKUP: &str = "(/w/a.txt は元の状態ではない可能性があります。前に失敗した保存が書き込む前の内容: /s/backup/a.bak)";
const TMP: &str = ".eve-tmp-";

fn uncertain() -> Option<FsErrorDetail> {
    Some(FsErrorDetail::TargetUncertain)
}

/// 確認の本文と一覧。
fn dialog(h: &mut Harness) -> (String, Vec<String>) {
    let f = h.frame();
    let Some(OverlayModel::Confirm {
        message, details, ..
    }) = f.overlays.first()
    else {
        panic!("確認が出ていない")
    };
    (
        cell_text(message),
        details.iter().flatten().map(cell_text).collect(),
    )
}

/// 表示中のメッセージ (レベル, 本文)。
fn shown(h: &mut Harness) -> (MessageLevel, String) {
    let m = h.frame().messages.current.expect("メッセージが出る");
    (m.level, cell_text(&m.text))
}

/// メッセージ履歴の本文。
fn history(h: &mut Harness) -> Vec<String> {
    h.cmd("ui.message_history");
    let f = h.frame();
    let Some(OverlayModel::Help { lines, .. }) = f.overlays.into_iter().next() else {
        panic!("履歴が出ていない")
    };
    h.keys("esc");
    lines.iter().map(|l| cell_text(&l.text)).collect()
}

fn no_claim(text: &str) -> bool {
    !CLAIMS.iter().any(|c| text.contains(c))
}

/// a.txt を編集した状態。
fn edited() -> Harness {
    let mut h = Harness::new().with_file(A, b"aaa").with_file(B, b"bbb");
    h.open(A);
    h.run_jobs();
    h.text("x");
    h.clear_log();
    h
}

fn arm(h: &Harness, op: FsOp, kind: FsErrorKind, detail: Option<FsErrorDetail>) {
    match detail {
        Some(d) => h.fs.fail_next_with(op, kind, d),
        None => h.fs.fail_next(op, kind),
    }
}

/// 今の文書の原子的保存を失敗させ、失敗の確認の本文を返す。
fn fail_atomic(h: &mut Harness, kind: FsErrorKind, detail: Option<FsErrorDetail>) -> String {
    arm(h, FsOp::WriteAtomic, kind, detail);
    h.cmd("file.save");
    h.run_jobs();
    assert_eq!(h.editor.state().confirm_name(), Some("save_failed"));
    dialog(h).0
}

/// 今の文書の保存を直接上書きに切り替えて途中で失敗させ、失敗の確認の本文を返す。
fn fail_in_place(h: &mut Harness, backup: Option<&str>) -> String {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::BackupFailed);
    h.cmd("file.save");
    h.run_jobs();
    let kind = FsErrorKind::InPlaceFailed {
        backup: backup.map(FsPath::new),
    };
    h.fs.fail_next(FsOp::WriteInPlace, kind);
    h.answer(0);
    h.run_jobs();
    assert_eq!(h.editor.state().confirm_name(), Some("save_failed"));
    dialog(h).0
}

/// 実行待ちの先頭の保存の結果を `err` に替えて届ける。
fn finish_with(h: &mut Harness, err: JobError) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    let mut out = h.run_one_job_held();
    assert_eq!(out.len(), 1, "保存の結果だけ");
    let job = out.remove(0).job;
    h.deliver(vec![JobOutput {
        job,
        body: JobResult::Failed { err },
    }]);
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」、§9.7.1 (a) の表の `TargetUncertain`
// verifies: AC-NFR-301-2, NFR-602
#[test]
fn 無傷と確かめられない失敗は_変更していませんと言わず元のファイルの状態を示す() {
    for (kind, reason) in [
        (FsErrorKind::Busy, "使用中"),
        (FsErrorKind::DiskFull, "空きが足りない"),
        (FsErrorKind::Other, "other"),
        (FsErrorKind::PermissionDenied, "権限"),
        (FsErrorKind::ReadOnlyFs, "読み取り専用"),
        (FsErrorKind::NotFound, "notfound"),
    ] {
        let at = format!("{kind:?}");
        // 触れたか分からない: 種類の文に、状態と一時ファイルを付記する
        let text = fail_atomic(&mut edited(), kind.clone(), uncertain());
        assert!(text.contains(reason), "{at}: {text}");
        assert!(no_claim(&text), "{at}: {text}");
        assert!(text.contains(SUSPECT) && text.contains(TMP), "{at}: {text}");
        // 触れていない: 今までどおり
        let text = fail_atomic(&mut edited(), kind.clone(), None);
        assert!(text.contains(reason), "{at}: {text}");
        assert!(
            !text.contains("元の状態") && !text.contains(TMP),
            "{at}: {text}"
        );
        assert_eq!(no_claim(&text), kind != FsErrorKind::DiskFull, "{at}");
    }
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」、§9.7.1 (a) の表 (Port を経ない失敗)
// verifies: AC-NFR-301-2
#[test]
fn ワーカーの失敗も元のファイルの状態を示す() {
    for err in [JobError::Panic, JobError::OutOfMemory { requested: 1 }] {
        let at = format!("{err:?}");
        let mut h = edited();
        h.cmd("file.save");
        finish_with(&mut h, err);
        let (text, _) = dialog(&mut h);
        assert!(text.contains(SUSPECT), "{at}: {text}");
        // 一時ファイルを残したとは Port が言っていない
        assert!(!text.contains(TMP), "{at}: {text}");
    }
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」: 前の保存が触れて失敗した後の、触れない失敗
// verifies: AC-NFR-301-2
#[test]
fn 前の保存が触れて失敗していれば_触れない失敗でも言い切らない() {
    for kind in [
        FsErrorKind::Busy,
        FsErrorKind::DiskFull,
        FsErrorKind::Other,
        FsErrorKind::PermissionDenied,
    ] {
        let at = format!("{kind:?}");
        let mut h = edited();
        fail_in_place(&mut h, Some(BACKUP));
        h.keys("esc");
        let text = fail_atomic(&mut h, kind.clone(), None);
        assert!(no_claim(&text), "{at}: {text}");
        assert!(text.contains(SUSPECT_BACKUP), "{at}: {text}");
        assert!(!text.contains(TMP), "{at}: {text}");
        // 置換の失敗 (無傷と確かめられない) の後も同じ
        let mut h = edited();
        fail_atomic(&mut h, FsErrorKind::Busy, uncertain());
        h.keys("esc");
        let text = fail_atomic(&mut h, kind, None);
        assert!(no_claim(&text) && text.contains(SUSPECT), "{at}: {text}");
    }
    // 保存の確かめの不一致も「ファイルは変更していません」と言い切る文を持つ
    let mut h = edited();
    h.cmd("file.save");
    finish_with(&mut h, JobError::VerifyFailed);
    assert!(!no_claim(&dialog(&mut h).0), "触れていなければ今までどおり");
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.keys("esc");
    h.cmd("file.save");
    finish_with(&mut h, JobError::VerifyFailed);
    let (text, _) = dialog(&mut h);
    assert!(no_claim(&text) && text.contains(SUSPECT_BACKUP), "{text}");
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」: 確認の「再試行」と、別名の保存先の失敗
#[test]
fn 再試行と別名の保存先の失敗でも元のファイルの状態を示す() {
    let mut h = edited();
    fail_atomic(&mut h, FsErrorKind::Busy, uncertain());
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.answer_key("t");
    h.run_jobs();
    let (text, _) = dialog(&mut h);
    assert!(no_claim(&text) && text.contains(SUSPECT), "{text}");

    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.answer_key("a");
    h.text("/w/new.txt");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.keys("enter");
    h.run_jobs();
    let (text, _) = dialog(&mut h);
    assert!(text.contains("/w/new.txt を保存できません"), "{text}");
    assert!(no_claim(&text) && text.contains(SUSPECT_BACKUP), "{text}");
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」: 専用の文には、同じことを重ねない
#[test]
fn 専用の文がある失敗には_前の失敗のバックアップだけを足す() {
    let mut h = edited();
    let first = fail_in_place(&mut h, Some(BACKUP));
    assert!(first.contains("壊れている可能性"), "{first}");
    assert!(!first.contains("元の状態"), "重ねない: {first}");
    h.keys("esc");
    // 2 回目のバックアップは書きかけの内容の写しのことがある: 最初のものも示す
    let second = fail_in_place(&mut h, Some(BACKUP2));
    assert!(second.contains(BACKUP2), "{second}");
    assert!(second.contains(SUSPECT_BACKUP), "{second}");
    h.keys("esc");
    let third = fail_in_place(&mut h, None);
    assert!(third.contains("バックアップはありません"), "{third}");
    assert!(third.contains(SUSPECT_BACKUP), "{third}");

    let left = FsErrorDetail::EmptyFileLeft { in_use: true };
    let text = fail_atomic(&mut edited(), FsErrorKind::Other, Some(left));
    assert!(!text.contains("元の状態"), "重ねない: {text}");
}

// spec: 03 §9.8 (全保存の一覧)、§9.7 の「元のファイルが無傷と言えない失敗の文」
#[test]
fn 全保存の一覧にも元のファイルの状態を示す() {
    let mut h = edited();
    arm(&h, FsOp::WriteAtomic, FsErrorKind::Busy, uncertain());
    h.cmd("file.save_all");
    h.run_jobs();
    let (_, details) = dialog(&mut h);
    assert_eq!(details.len(), 1, "{details:?}");
    assert!(details[0].contains(SUSPECT), "{details:?}");
    assert!(details[0].contains(TMP), "{details:?}");
    h.keys("esc");
    // 次の触れない失敗でも示す
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.cmd("file.save_all");
    h.run_jobs();
    let (_, details) = dialog(&mut h);
    assert!(details[0].contains(SUSPECT), "{details:?}");
    assert!(!details[0].contains(TMP), "{details:?}");
    // 触れていない失敗には付けない
    let mut h = edited();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.cmd("file.save_all");
    h.run_jobs();
    assert!(!dialog(&mut h).1[0].contains("元の状態"));
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(Issue #719)
#[test]
fn 置き換わった失敗の確認の知らせも言い切らない() {
    let mut h = edited();
    h.open(B);
    h.run_jobs();
    h.text("y");
    h.open(A);
    h.cmd("file.save");
    h.open(B);
    h.cmd("file.save");
    arm(&h, FsOp::WriteAtomic, FsErrorKind::DiskFull, uncertain());
    h.run_one_job();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::Busy);
    h.run_one_job();
    let (level, text) = shown(&mut h);
    assert_eq!(level, MessageLevel::Error);
    assert!(text.contains(SUSPECT) && text.contains(TMP), "{text}");
    h.keys("esc");
    let all = history(&mut h);
    let a: Vec<_> = all.iter().filter(|l| l.contains(A)).collect();
    assert!(!a.is_empty() && a.iter().all(|l| no_claim(l)), "{a:?}");
}

// spec: 03 §9.7.1 (閉じた文書の保存の失敗は、確認ではなくメッセージで示す)、§9.7 の「元のファイルが無傷と言えない失敗の文」
#[test]
fn 閉じた文書の保存の失敗と終了の連鎖でも同じ() {
    let mut h = edited();
    let doc = h.doc_id();
    arm(&h, FsOp::WriteAtomic, FsErrorKind::DiskFull, uncertain());
    h.cmd("file.save");
    h.editor.state_mut().close_document(doc);
    h.run_jobs();
    let all = history(&mut h);
    let failed: Vec<_> = all
        .iter()
        .filter(|l| l.contains("空きが足りない"))
        .collect();
    assert_eq!(failed.len(), 1, "{all:?}");
    assert!(no_claim(failed[0]), "{failed:?}");
    assert!(failed[0].contains(SUSPECT), "{failed:?}");
    assert!(failed[0].contains(TMP), "{failed:?}");

    // 閉じる前・終了の前の「保存」
    for command in ["buffer.close", "app.quit"] {
        let mut h = edited();
        arm(&h, FsOp::WriteAtomic, FsErrorKind::DiskFull, uncertain());
        h.cmd(command);
        h.answer(0);
        h.run_jobs();
        let (text, _) = dialog(&mut h);
        assert!(no_claim(&text), "{command}: {text}");
        assert!(text.contains(SUSPECT), "{command}: {text}");
    }
}

// spec: 03 §9.7 (f)、04 §15.2 の `stderr.quit_abort.save_failed`
#[test]
fn 保存を中止して終了の標準エラー出力にも元のファイルの状態を出す() {
    let stderr = |err: JobError| {
        let mut h = edited();
        let eve_core::CommandResult::Pending(job) = h.cmd("file.save") else {
            panic!("保存のジョブを投入する")
        };
        h.cmd("app.quit");
        h.advance_ms(5000);
        h.answer(1);
        h.editor.on_job_result(JobOutput {
            job,
            body: JobResult::Failed { err },
        });
        h.run_jobs();
        h.advance_ms(0);
        h.effects()
            .iter()
            .find_map(|e| match e {
                Effect::Quit { stderr, .. } => Some(format!("{stderr:?}")),
                _ => None,
            })
            .expect("終了する")
    };
    let want = "may not be in its original state";
    let e = FsError::with_detail(FsErrorKind::Busy, FsErrorDetail::TargetUncertain);
    let lines = stderr(JobError::Fs(e));
    assert!(lines.contains("Busy") && lines.contains(want), "{lines}");
    let lines = stderr(JobError::Panic);
    assert!(lines.contains("panic") && lines.contains(want), "{lines}");
    let lines = stderr(JobError::Fs(FsError::new(FsErrorKind::Busy)));
    assert!(!lines.contains(want), "{lines}");
}

// spec: 03 §9.7 の「元のファイルが無傷と言えない失敗の文」(書かずに断る保存: 「何も書き込んでいません」はこの保存のこと)
#[test]
fn 書かずに断った保存にも前の失敗を付記する() {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.keys("esc");
    let doc = h.doc_id();
    let d = h.editor.state_mut().document_mut(doc).expect("a.txt");
    d.format.encoding = Encoding::Iso2022Jp;
    d.format.invalid_bytes = 1;
    h.cmd("file.save");
    let (level, text) = shown(&mut h);
    assert_eq!(level, MessageLevel::Error);
    assert!(text.contains("ISO-2022-JP"), "{text}");
    assert!(text.contains(SUSPECT_BACKUP), "{text}");
    h.cmd("file.save_all");
    h.run_jobs();
    let (_, details) = dialog(&mut h);
    assert!(details[0].contains("ISO-2022-JP"), "{details:?}");
    assert!(details[0].contains(SUSPECT_BACKUP), "{details:?}");
}

// spec: 04 §15.2 (en の文言)
#[test]
fn 英語の文言でも言い切らない() {
    let en = || edited().with_locale(eve_config::Locale::En);
    let text = fail_atomic(&mut en(), FsErrorKind::DiskFull, None);
    assert!(text.contains("was not changed"), "{text}");
    let text = fail_atomic(&mut en(), FsErrorKind::DiskFull, uncertain());
    assert!(no_claim(&text), "{text}");
    assert!(
        text.contains("may not be in its original state") && text.contains(TMP),
        "{text}"
    );
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」の「忘れるとき」
#[test]
fn 保存に成功した後の失敗は今までどおり() {
    let mut h = edited();
    fail_atomic(&mut h, FsErrorKind::Busy, uncertain());
    h.answer_key("t");
    h.run_jobs();
    // MemFs の元のファイルは無くなっているので、外部変更の確認が出れば上書きする
    if h.overlay() == "dialog" {
        h.answer(0);
        h.run_jobs();
    }
    assert!(!h.is_dirty(), "保存した");
    h.text("y");
    let text = fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    assert!(text.contains(CLAIMS[0]), "{text}");
    assert!(!text.contains("元の状態"), "{text}");
    // 引数つきのコマンドからの保存も同じ入口を通る
    h.keys("esc");
    arm(&h, FsOp::WriteAtomic, FsErrorKind::DiskFull, uncertain());
    h.cmd_with(
        "file.set_encoding",
        Args::new().with_str("encoding", "shift_jis"),
    );
    h.run_jobs();
    let (text, _) = dialog(&mut h);
    assert!(no_claim(&text) && text.contains(SUSPECT), "{text}");
}
