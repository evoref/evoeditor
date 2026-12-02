//! 元のファイルに触れた (触れたか分からない) 失敗の後の中止は「書き換えていません」と言わない (docs/03 §9.7 の
//! 「元のファイルに触れた後の中止」、Issue #722)。

use eve_core::{
    Args, EscapeMergeAt, FsErrorDetail, FsErrorKind, FsPath, JobError, JobOutput, JobResult,
};
use eve_testkit::helpers::cell_text;
use eve_testkit::{FsOp, Harness};
use eve_view::{MessageLevel, OverlayModel};

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";
const BACKUP: &str = "/s/backup/a.bak";
const BACKUP2: &str = "/s/backup/a2.bak";
const UNCHANGED: &str = "書き換えていません";
const SUSPECT: &str = "保存を中止しました (/w/a.txt は元の状態ではない可能性があります)";
const SUSPECT_BACKUP: &str = "保存を中止しました (/w/a.txt は元の状態ではない可能性があります。書き込む前の内容: /s/backup/a.bak)";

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

fn confirm(h: &Harness) -> Option<&'static str> {
    h.editor.state().confirm_name()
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

/// 今の文書の保存を `save` で始め、直接上書きに切り替えて途中で失敗させる。
fn fail_in_place_by(h: &mut Harness, backup: Option<&str>, save: impl Fn(&mut Harness)) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::BackupFailed);
    save(h);
    h.run_jobs();
    assert_eq!(confirm(h), Some("save.overwrite_without_backup"));
    h.fs.fail_next(
        FsOp::WriteInPlace,
        FsErrorKind::InPlaceFailed {
            backup: backup.map(FsPath::new),
        },
    );
    h.answer(0);
    h.run_jobs();
    assert_eq!(confirm(h), Some("save_failed"));
}

fn fail_in_place(h: &mut Harness, backup: Option<&str>) {
    fail_in_place_by(h, backup, |h| {
        h.cmd("file.save");
    });
}

/// a.txt の直接上書きが途中で失敗し、確認を `Esc` で閉じた状態。
fn suspect() -> Harness {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.keys("esc");
    h
}

/// 今の文書の原子的保存を失敗させる (確認が出た状態)。
fn fail_atomic(h: &mut Harness, kind: FsErrorKind, detail: Option<FsErrorDetail>) {
    match detail {
        Some(d) => h.fs.fail_next_with(FsOp::WriteAtomic, kind, d),
        None => h.fs.fail_next(FsOp::WriteAtomic, kind),
    }
    h.cmd("file.save");
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog");
}

/// 実行待ちの先頭の保存の結果を `body` に替えて届ける。
fn finish_with(h: &mut Harness, body: JobResult) {
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    let mut out = h.run_one_job_held();
    assert_eq!(out.len(), 1, "保存の結果だけ");
    let job = out.remove(0).job;
    h.deliver(vec![JobOutput { job, body }]);
}

/// 中止の知らせが警告の `want` で、「書き換えていません」が履歴にも無い。
fn assert_suspect(h: &mut Harness, want: &str, at: &str) {
    assert_eq!(h.overlay(), "", "{at}");
    assert_eq!(shown(h), (MessageLevel::Warn, want.to_owned()), "{at}");
    let all = history(h);
    assert!(!all.iter().any(|l| l.contains(UNCHANGED)), "{at}: {all:?}");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」、§9.7.1 (a) の表
// verifies: AC-NFR-301-2
#[test]
fn 触れた失敗の確認を_esc_で閉じると元のファイルの状態とパスを示す() {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "InPlaceFailed (バックアップあり)");

    let mut h = edited();
    fail_in_place(&mut h, None);
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT, "InPlaceFailed (バックアップなし)");

    let mut h = edited();
    let moved = FsErrorKind::ReplacedMovedToBackup {
        backup: FsPath::new(BACKUP),
    };
    fail_atomic(&mut h, moved, None);
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "ReplacedMovedToBackup");

    let left = |in_use| FsErrorDetail::EmptyFileLeft { in_use };
    for (kind, detail) in [
        (FsErrorKind::Other, left(false)),
        (FsErrorKind::Other, left(true)),
        (FsErrorKind::Busy, FsErrorDetail::TargetUncertain),
        (
            FsErrorKind::PermissionDenied,
            FsErrorDetail::TargetUncertain,
        ),
    ] {
        let at = format!("{kind:?} {detail:?}");
        let mut h = edited();
        fail_atomic(&mut h, kind, Some(detail));
        h.keys("esc");
        assert_suspect(&mut h, SUSPECT, &at);
    }
    for err in [JobError::Panic, JobError::OutOfMemory { requested: 1 }] {
        let at = format!("{err:?}");
        let mut h = edited();
        h.cmd("file.save");
        finish_with(&mut h, JobResult::Failed { err });
        assert_eq!(confirm(&h), Some("save_failed"), "{at}");
        h.keys("esc");
        assert_suspect(&mut h, SUSPECT, &at);
    }
}

// spec: 03 §9.7 の「中止」
#[test]
fn 触れていない失敗の後の中止は今までどおり() {
    for kind in [
        FsErrorKind::Busy,
        FsErrorKind::DiskFull,
        FsErrorKind::Other,
        FsErrorKind::SourceFailed,
        FsErrorKind::AtomicUnsupported,
        FsErrorKind::BackupFailed,
    ] {
        let at = format!("{kind:?}");
        let mut h = edited();
        fail_atomic(&mut h, kind, None);
        h.keys("esc");
        let (level, text) = shown(&mut h);
        assert_eq!(level, MessageLevel::Info, "{at}");
        assert!(text.contains(UNCHANGED), "{at}: {text}");
    }
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」(別名で保存の名前の入力)
#[test]
fn 別名で保存の名前の入力の_esc_も同じ() {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.answer_key("a");
    assert_eq!(h.overlay(), "prompt");
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "名前の入力");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」: 2 回目が触れずに失敗しても戻らない
#[test]
fn 次の保存が触れずに終わっても書き換えていませんに戻らない() {
    for second in [
        FsErrorKind::Busy,
        FsErrorKind::DiskFull,
        FsErrorKind::AtomicUnsupported,
        FsErrorKind::Conflict { current: None },
    ] {
        let at = format!("{second:?}");
        let mut h = suspect();
        fail_atomic(&mut h, second, None);
        h.keys("esc");
        assert_suspect(&mut h, SUSPECT_BACKUP, &at);
    }
    // 確認の「再試行」から
    let mut h = edited();
    fail_atomic(
        &mut h,
        FsErrorKind::Busy,
        Some(FsErrorDetail::TargetUncertain),
    );
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::Busy);
    h.answer_key("t");
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog");
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT, "再試行");
    // 保存の待ちの取消し (確認を出さない)
    let mut h = suspect();
    h.cmd("file.save");
    finish_with(
        &mut h,
        JobResult::Failed {
            err: JobError::Cancelled,
        },
    );
    assert_suspect(&mut h, SUSPECT_BACKUP, "Cancelled");
    // 表現不能の確認のキャンセル
    let mut h = suspect();
    h.text("😀");
    h.cmd_with(
        "file.set_encoding",
        Args::new().with_str("encoding", "shift_jis"),
    );
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog");
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "表現不能");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」: 2 回目のバックアップは書きかけの写しのことがある
#[test]
fn 二度触れて失敗したら最初のバックアップを示す() {
    let mut h = suspect();
    fail_in_place(&mut h, Some(BACKUP2));
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "最初のバックアップ");
}

/// a.txt の失敗の確認から /w/new.txt に別名で保存し、その保存を失敗させて `Esc` で閉じる。
fn fail_alt(kind: FsErrorKind, detail: Option<FsErrorDetail>) -> Harness {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.answer_key("a");
    h.text("/w/new.txt");
    match detail {
        Some(d) => h.fs.fail_next_with(FsOp::WriteAtomic, kind, d),
        None => h.fs.fail_next(FsOp::WriteAtomic, kind),
    }
    h.keys("enter");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save_failed"));
    h.keys("esc");
    h
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」: 別名の保存先の失敗の後も、触れたファイルを示す
#[test]
fn 別名の保存先の失敗の後も元のファイルの状態を示す() {
    let mut h = fail_alt(FsErrorKind::DiskFull, None);
    assert_suspect(&mut h, SUSPECT_BACKUP, "別名は触れていない");
    // 別名の保存先にも触れた: その保存先を示し、元のファイルのパスも履歴に残る
    let mut h = fail_alt(
        FsErrorKind::Other,
        Some(FsErrorDetail::EmptyFileLeft { in_use: false }),
    );
    assert_suspect(
        &mut h,
        "保存を中止しました (/w/new.txt は元の状態ではない可能性があります)",
        "両方に触れた",
    );
    let all = history(&mut h);
    assert!(all.iter().any(|l| l.starts_with(SUSPECT_BACKUP)), "{all:?}");
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」
#[test]
fn 触れた後の確認と名前の入力が置き換わっても書き換えていませんと言わない() {
    for prompt in [true, false] {
        let mut h = suspect();
        h.open(B);
        h.run_jobs();
        h.text("y");
        h.open(A);
        if prompt {
            h.open(B);
            h.cmd("file.save");
            h.open(A);
            h.cmd("file.save_as");
            assert_eq!(h.overlay(), "prompt");
        } else {
            h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::AtomicUnsupported);
            h.cmd("file.save");
            h.open(B);
            h.cmd("file.save");
            h.run_one_job();
            assert_eq!(confirm(&h), Some("save.atomic_unsupported"));
        }
        h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
        h.run_one_job();
        assert_eq!(confirm(&h), Some("save_failed"), "b.txt の失敗");
        assert_eq!(
            shown(&mut h),
            (MessageLevel::Warn, SUSPECT_BACKUP.to_owned()),
            "prompt={prompt}"
        );
        h.keys("esc");
        let all = history(&mut h);
        let a: Vec<&String> = all
            .iter()
            .filter(|l| l.contains(A) && l.contains(UNCHANGED))
            .collect();
        assert!(a.is_empty(), "prompt={prompt}: {a:?}");
    }
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」(退避先に保存・つながりのキャンセルは、専用の知らせの前に履歴に残す)
#[test]
fn 退避先に保存した後もバックアップのパスが履歴に残る() {
    let mut h = edited();
    fail_in_place(&mut h, Some(BACKUP));
    h.answer_key("r");
    h.run_jobs();
    let (_, text) = shown(&mut h);
    assert!(text.contains("退避先"), "{text}");
    let all = history(&mut h);
    let n = all.iter().filter(|l| l.starts_with(SUSPECT_BACKUP)).count();
    assert_eq!(n, 1, "{all:?}");
    assert!(!all.iter().any(|l| l.contains(UNCHANGED)), "{all:?}");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」(後続のある保存・終了の連鎖)
#[test]
fn 後続のある保存の中止も同じ() {
    // 閉じる前の「保存」
    let mut h = edited();
    fail_in_place_by(&mut h, Some(BACKUP), |h| {
        h.cmd("buffer.close");
        h.answer(0);
    });
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "閉じる");
    // 終了の連鎖の「保存」
    let mut h = edited();
    fail_in_place_by(&mut h, Some(BACKUP), |h| {
        h.cmd("app.quit");
        h.answer(0);
    });
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "終了");
    // 外部変更の確認からの「上書き」
    let mut h = edited();
    h.fs.set_file(&FsPath::new(A), b"other");
    h.cmd("file.save");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    h.fs.fail_next(
        FsOp::WriteAtomic,
        FsErrorKind::ReplacedMovedToBackup {
            backup: FsPath::new(BACKUP),
        },
    );
    h.answer(0);
    h.run_jobs();
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "外部変更の上書き");
    // 全保存で触れて失敗し (一覧の確認)、次の単独の保存を中止
    let mut h = edited();
    h.fs.fail_next(
        FsOp::WriteAtomic,
        FsErrorKind::ReplacedMovedToBackup {
            backup: FsPath::new(BACKUP),
        },
    );
    h.cmd("file.save_all");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save_all_failed"));
    h.keys("esc");
    fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "全保存の後");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」: 保存・再読込で忘れる
#[test]
fn 成功した保存と再読込の後は今までどおり() {
    // 保存
    let mut h = suspect();
    // MemFs の元のファイルは書きかけなので、外部変更の確認が出れば上書きする
    h.cmd("file.save");
    h.run_jobs();
    if h.overlay() == "dialog" {
        h.answer(0);
        h.run_jobs();
    }
    assert!(!h.is_dirty(), "保存した");
    h.text("y");
    fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    h.keys("esc");
    let (level, text) = shown(&mut h);
    assert_eq!(level, MessageLevel::Info);
    assert!(text.contains(UNCHANGED), "保存の後: {text}");
    // 再読込
    let mut h = suspect();
    h.cmd("file.reload");
    h.run_jobs();
    if h.overlay() == "dialog" {
        h.answer(0);
        h.run_jobs();
    }
    assert!(!h.is_dirty(), "読み直した");
    h.text("y");
    fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    h.keys("esc");
    let (_, text) = shown(&mut h);
    assert!(text.contains(UNCHANGED), "再読込の後: {text}");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」: ほかの文書には及ばない
#[test]
fn ほかの文書の中止には及ばない() {
    let mut h = suspect();
    h.open(B);
    h.run_jobs();
    h.text("y");
    fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    h.keys("esc");
    let (level, text) = shown(&mut h);
    assert_eq!(level, MessageLevel::Info);
    assert_eq!(text, "保存を中止しました (/w/b.txt は書き換えていません)");
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」(つながりの確認のキャンセル)
#[test]
fn つながりの確認のキャンセルも書き換えていませんと言わずパスを残す() {
    for edit in [false, true] {
        let mut h = suspect();
        h.clear_log();
        h.cmd("file.save");
        if edit {
            h.text("z");
        }
        finish_with(
            &mut h,
            JobResult::EscapeMerge {
                total: 1,
                recorded: vec![EscapeMergeAt {
                    char_index: 1,
                    len_chars: 2,
                    decoded: "{3000}".to_owned(),
                }],
                digest: 0,
                changed_chars: 2,
                changed_lines: 1,
                to_eof: false,
            },
        );
        assert_eq!(h.overlay(), "dialog");
        h.keys("esc");
        // 編集していなければ強調の知らせが残り、編集していれば中止の知らせになる
        let (level, text) = shown(&mut h);
        if edit {
            assert_eq!((level, text.as_str()), (MessageLevel::Warn, SUSPECT_BACKUP));
        } else {
            assert!(text.contains("強調しました"), "{text}");
        }
        let all = history(&mut h);
        // 最初の失敗の中止と、今回の中止の 2 件
        let n = all.iter().filter(|l| l.starts_with(SUSPECT_BACKUP)).count();
        assert_eq!(n, 2, "edit={edit}: {all:?}");
        assert!(!all.iter().any(|l| l.contains(UNCHANGED)), "{all:?}");
    }
}

// spec: 03 §9.7 の「元のファイルに触れた後の中止」、§9.7.1 の「閉じた文書の保存と退避の失敗」
#[test]
fn 保存中に閉じて開き直された文書でも覚えている() {
    let mut h = edited();
    h.cmd("file.save");
    let doc = h.doc_id();
    h.open(B);
    h.editor.state_mut().close_document(doc);
    h.fs.fail_next(
        FsOp::WriteAtomic,
        FsErrorKind::ReplacedMovedToBackup {
            backup: FsPath::new(BACKUP),
        },
    );
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    h.run_jobs();
    h.open(A);
    assert_eq!(h.doc_text(), "xaaa", "開き直した文書");
    fail_atomic(&mut h, FsErrorKind::DiskFull, None);
    h.keys("esc");
    assert_suspect(&mut h, SUSPECT_BACKUP, "開き直した文書");
}
