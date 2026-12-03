//! 保存の連鎖の途中の終了の要求 (docs/03 §9.7 の「退避先に書く間の終了」(#683)・「待つ状態の文書の、後続のある保存」(#684)・
//! 「確認・入力の間の終了の要求」(#685)・「終了が止まるとき」(#686))。状態と入力の総当たりは `quit_matrix.rs`。

use std::sync::Arc;

use eve_core::{Args, FsErrorKind, JobOutput, JobResult, OpenOptions, StdinKind};
use eve_testkit::{FakeStdin, FsOp, Harness, StdinStep};
use eve_view::{DocumentId, Effect, JobId, OverlayModel, QuitRescue};

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";

fn disk(h: &Harness, path: &str) -> String {
    String::from_utf8(h.fs.read(path).expect("ファイルがある")).expect("UTF-8")
}

fn rescue(h: &Harness) -> Option<QuitRescue> {
    h.effects().iter().find_map(|e| match e {
        Effect::Quit { rescue, .. } => Some(*rescue),
        _ => None,
    })
}

fn confirm(h: &Harness) -> Option<&'static str> {
    h.editor.state().confirm_name()
}

/// 確認のメッセージ。
fn confirm_message(h: &mut Harness) -> String {
    let f = h.frame();
    let Some(OverlayModel::Confirm { message, .. }) = f.overlays.first() else {
        panic!("確認ダイアログではない");
    };
    message.spans.iter().map(|s| s.text.as_str()).collect()
}

/// a.txt (`aaa`) を開いて先頭に `x` を打った Harness。
fn edited() -> Harness {
    let mut h = Harness::new().with_file(A, b"aaa");
    h.open(A);
    h.run_jobs();
    h.text("x");
    h
}

/// a.txt と b.txt を開き、どちらも編集した (a.txt を表示)。
fn two_edited() -> Harness {
    let mut h = Harness::new().with_file(A, b"aaa").with_file(B, b"bbb");
    h.open(B);
    h.run_jobs();
    h.text("y");
    h.open(A);
    h.run_jobs();
    h.text("x");
    h
}

/// 表示中の b.txt を、`Shift_JIS` で表せない文字を含む保存にして、その確認を出す。
fn unmappable_b(h: &mut Harness) {
    h.text("\u{1F600}");
    h.cmd_with(
        "file.set_encoding",
        Args::new().with_str("encoding", "shift_jis"),
    );
    h.run_jobs();
    assert_eq!(h.overlay(), "dialog");
}

/// `Shift_JIS` で表せない文字の保存で「置換して保存」を選び、置換の一覧を作るジョブを待つ状態。
fn replacing() -> Harness {
    let mut h = Harness::new().with_file(A, b"a\n");
    h.editor.state_mut().open_path(
        A,
        eve_core::OpenOptions {
            forced: Some(eve_core::Encoding::ShiftJis),
            ..eve_core::OpenOptions::default()
        },
    );
    h.run_jobs();
    h.text("\u{1F600}");
    h.cmd("file.save");
    h.run_jobs();
    h.answer_key("r");
    assert_eq!(h.pending_jobs(), 1, "置換の一覧を作るジョブを待つ");
    h.clear_log();
    h
}

/// 保存が失敗して「退避先に保存」を選び、書込を待つ状態 (a.txt は dirty のまま)。
fn writing_recovery() -> Harness {
    let mut h = edited();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.cmd("file.save");
    h.run_jobs();
    h.answer_key("r");
    assert_eq!(h.pending_jobs(), 1, "退避先への書込を待つ");
    h.clear_log();
    h
}

/// 保存中に閉じた a.txt の保存が失敗し、退避先への自動の書込を待つ状態 (内容は公開物にだけある)。
fn writing_closed_recovery() -> (Harness, DocumentId) {
    let mut h = edited();
    let doc = h.doc_id();
    h.cmd("file.save");
    h.editor.state_mut().close_document(doc);
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    assert_eq!(h.pending_jobs(), 1, "退避先への書込を待つ");
    h.clear_log();
    (h, doc)
}

// ---------- #683: 退避先に書く間の終了 ----------

// spec: 03 §9.7 の「退避先に書く間の終了」、04 §15.2 の `info.quit.waiting_recovery`・`ui.confirm.quit_saving`
// verifies: FR-107
#[test]
fn 退避先に書く間の終了は_5_秒待って確認を出し_中止して終了は緊急退避で終わる() {
    let mut h = writing_recovery();
    h.cmd("app.quit");
    assert_eq!(h.messages(), ["info.quit.waiting_recovery"]);
    assert_eq!(h.overlay(), "", "すぐには確認を出さない");
    h.advance_ms(4999);
    assert_eq!(h.overlay(), "");
    h.advance_ms(1);
    assert_eq!(confirm(&h), Some("quit_saving"));
    let m = confirm_message(&mut h);
    assert!(m.contains(A), "{m}");
    h.answer(1);
    assert_eq!(rescue(&h), None, "書込の終わりを 2 秒まで待つ");
    h.advance_ms(1999);
    assert_eq!(rescue(&h), None);
    h.advance_ms(1);
    assert_eq!(
        rescue(&h),
        Some(QuitRescue::DirtyDocuments),
        "書込が終わらなくても、緊急退避で終わる"
    );
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1, "退避の書込は取り消さない");
}

// spec: 03 §9.7 の「退避先に書く間の終了」(2 回目の要求・閉じた文書の自動の退避)、07 §18.4
// verifies: FR-107
#[test]
fn 閉じた文書の退避の間も_2_回目の_app_quit_で確認をすぐ出す() {
    let (mut h, doc) = writing_closed_recovery();
    h.cmd("app.quit_with_error");
    assert_eq!(h.overlay(), "");
    h.cmd("app.quit_with_error");
    assert_eq!(confirm(&h), Some("quit_saving"));
    let m = confirm_message(&mut h);
    assert!(m.contains(A), "閉じた文書の元のファイルを示す: {m}");
    h.answer(1);
    h.advance_ms(2000);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert_eq!(h.quit_code(), Some(4));
    assert!(
        h.editor.emergency_snapshot(doc).is_some(),
        "閉じた文書の内容は緊急退避で書く"
    );
}

/// b.txt の保存 (先に投入) と、閉じた a.txt の退避先への書込 (後に投入。失敗) の結果を持ったまま「保存を中止して終了」を選ぶ。
/// (Harness, 閉じた文書, 保存の結果, 退避の結果)。
fn aborting_with_failed_recovery() -> (Harness, DocumentId, Vec<JobOutput>, Vec<JobOutput>) {
    let mut h = two_edited();
    let a = h.doc_id();
    h.open(B);
    h.cmd("file.save");
    h.open(A);
    h.cmd("file.save");
    h.editor.state_mut().close_document(a);
    let saved = h.run_one_job_held();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    let failed = h.run_one_job_held();
    h.cmd("app.quit");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.answer(1);
    assert_eq!(rescue(&h), None, "保存と退避の終わりを待つ");
    (h, a, saved, failed)
}

// spec: 03 §9.7 の「退避先に書く間の終了」(中止して終了を選んだ後に届く結果。終了が確定した後も含む)
// verifies: FR-107
#[test]
fn 中止して終了を選んだ後に閉じた文書の退避が失敗しても_緊急退避の対象に残す() {
    // 失敗が先に届く
    let (mut h, a, saved, failed) = aborting_with_failed_recovery();
    h.deliver(failed);
    assert!(h.editor.emergency_snapshot(a).is_some());
    h.deliver(saved);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(h.editor.emergency_snapshot(a).is_some());
    // 待ちを打ち切って終了が確定した後に、失敗が (同じ `step` で) 届く
    let (mut h, a, saved, failed) = aborting_with_failed_recovery();
    h.deliver(saved);
    assert_eq!(rescue(&h), None, "退避の書込は 2 秒まで待つ");
    h.advance_ms(2000);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(
        h.editor.state_dir_busy(),
        "Host は代替の退避先に先に書く (02 §11.2.1)"
    );
    h.deliver(failed);
    assert!(
        h.editor.emergency_snapshot(a).is_some(),
        "書けなかった内容を緊急退避で書く"
    );
    let quits = h
        .effects()
        .iter()
        .filter(|e| matches!(e, Effect::Quit { .. }))
        .count();
    assert_eq!(quits, 1, "終了は 1 回だけ");
}

// spec: 03 §9.7 の「退避先に書く間の終了」(答えた直後に届く結果)
// verifies: FR-107
#[test]
fn 中止して終了に答えた直後に退避の失敗が届いても_緊急退避の対象に残す() {
    let (mut h, doc) = writing_closed_recovery();
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    let failed = h.run_one_job_held();
    h.cmd("app.quit");
    h.cmd("app.quit");
    h.answer(1);
    assert_eq!(rescue(&h), None);
    h.deliver(failed);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(h.editor.emergency_snapshot(doc).is_some());
}

// spec: 03 §9.7.1 の (c) (退避の書込が応答しなければ、後ろに並ぶ保存の取消しの結果も届かない)
// verifies: FR-107
#[test]
fn 応答しない退避の書込の後に始めた保存があっても_中止して終了できる() {
    let mut h = two_edited();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.cmd("file.save");
    h.run_jobs();
    h.answer_key("r");
    // 退避の書込は終わらない。b.txt の保存はその後ろに並ぶ
    h.stall_io(true);
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.answer(1);
    h.run_jobs();
    assert_eq!(rescue(&h), None, "取消しの結果は届かない");
    h.advance_ms(2000);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
}

// spec: 03 §9.2 の閉じる手順 (a) (「退避先に保存」の書込中に閉じた文書)、03 §9.7 の「退避先に書く間の終了」
// verifies: FR-107
#[test]
fn 退避先に書く間に破棄して閉じても_書き終えるまで緊急退避の対象に残す() {
    let closing = || {
        let mut h = writing_recovery();
        let doc = h.doc_id();
        h.cmd("buffer.close");
        h.text("d");
        assert!(h.editor.state().document(doc).is_none());
        assert!(
            h.editor.emergency_snapshot(doc).is_some(),
            "写しはここにしか無い"
        );
        (h, doc)
    };
    // 書き終える前に中止して終了する
    let (mut h, doc) = closing();
    h.cmd("app.quit");
    h.cmd("app.quit");
    h.answer(1);
    h.advance_ms(2000);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(h.editor.emergency_snapshot(doc).is_some());
    // 書き終えたら手放す
    let (mut h, doc) = closing();
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert!(h.editor.emergency_snapshot(doc).is_none());
}

// spec: 03 §9.7 の `WritingRecovery` の行 (再読込・開き直しを断る)、04 §15.2 の `info.save.in_progress`
// verifies: FR-107
#[test]
fn 退避先に書く間は_再読込と開き直しを断って内容を保つ() {
    let sjis = || Args::new().with_str("encoding", "shift_jis");
    for (cmd, args) in [
        ("file.reload", Args::new()),
        ("file.reopen_with_encoding", sjis()),
    ] {
        let mut h = writing_recovery();
        h.cmd_with(cmd, args);
        if h.overlay() == "dialog" {
            h.text("d");
            if h.overlay() == "dialog" {
                h.answer(0);
            }
        }
        assert_eq!(h.pending_jobs(), 1, "{cmd}: 読み直さない");
        assert_eq!(h.doc_text(), "xaaa", "{cmd}");
        assert!(
            h.messages().iter().any(|m| m == "info.save.in_progress"),
            "{cmd}: {:?}",
            h.messages()
        );
        h.run_jobs();
        assert_eq!(h.doc_text(), "xaaa", "{cmd}");
    }
}

// spec: 03 §9.7 の「退避先に書く間の終了」(書き終えたとき)
// verifies: FR-107
#[test]
fn 退避先に書けたら終了を続け_書けなかったら終了をやめる() {
    // 書けた: 文書は dirty のままなので、未保存の確認を出す (確認なしでは終わらない)
    let mut h = writing_recovery();
    h.cmd("app.quit");
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert!(h.messages().iter().any(|m| m == "info.save.to_recovery"));
    assert_eq!(confirm(&h), Some("unsaved"));
    h.answer_key("d");
    assert_eq!(rescue(&h), Some(QuitRescue::None));
    // 書けなかった: 失敗を示し、終了はやめる
    let mut h = writing_recovery();
    h.cmd("app.quit");
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    h.run_jobs();
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("msg.save.recovery_failed")
    );
    h.advance_ms(10_000);
    assert_eq!(h.overlay(), "");
    assert_eq!(rescue(&h), None);
    // 閉じた文書の退避が書けた: 保存できずに退避したことと場所を読ませるため、終了をやめる。次の要求で終わる
    let (mut h, _) = writing_closed_recovery();
    h.cmd("app.quit");
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("info.save.to_recovery")
    );
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    h.cmd("app.quit");
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7 の「退避先に書く間の終了」(待つ間の `Esc`)、04 §7.5
#[test]
fn 退避先に書く間の終了の待ちは_esc_でやめ_書込は続ける() {
    let mut h = writing_recovery();
    h.cmd("app.quit");
    h.keys("esc");
    assert_eq!(
        h.messages().last().map(String::as_str),
        Some("info.quit.stopped")
    );
    assert_eq!(h.pending_jobs(), 1, "書込は取り消さない");
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert_eq!(h.overlay(), "", "未保存の確認を出さない");
    assert_eq!(rescue(&h), None);
}

// spec: 03 §9.7 (f) の「確認の表示中に保存ジョブの結果が届いた」
#[test]
fn 確認の表示中に待つものが無くなったら_確認を閉じてから結果を扱う() {
    let mut h = writing_recovery();
    h.cmd("app.quit");
    h.advance_ms(5000);
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    h.run_jobs();
    assert_eq!(h.overlay(), "", "待つものが無いので確認を閉じる");
    assert_eq!(rescue(&h), None);
}

// spec: 03 §9.7 (f) の「確認の表示中に保存ジョブの結果が届いた」(残りを待つ間の本文)
#[test]
fn 確認の表示中に_1_件が終わったら_本文を残りの文書に直す() {
    let mut h = two_edited();
    h.cmd("file.save");
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    h.advance_ms(5000);
    let m = confirm_message(&mut h);
    assert!(m.contains(A) && m.contains("ほか 1 件"), "{m}");
    h.run_one_job();
    assert_eq!(confirm(&h), Some("quit_saving"), "残りを待つ");
    let m = confirm_message(&mut h);
    assert!(m.contains(B) && !m.contains("ほか"), "{m}");
}

// spec: 03 §9.7 (f) 3 (オーバーレイの間は期限を載せない)
// verifies: NFR-204
#[test]
fn 保存を待つ終了の期限は_オーバーレイの間は無い() {
    let mut h = edited();
    h.cmd("file.save");
    h.cmd("app.quit");
    h.cmd("ui.palette_open");
    h.advance_ms(5001);
    assert_eq!(h.overlay(), "palette");
    let now = h.editor.state().now();
    assert!(
        h.editor.next_deadline().is_none_or(|t| t > now),
        "過ぎた期限を返し続けない (待ちが 0 になって空回りする)"
    );
    h.keys("esc");
    h.advance_ms(0);
    assert_eq!(confirm(&h), Some("quit_saving"), "閉じたら見直す");
}

// ---------- #684: 待つ状態の文書の、後続のある保存 ----------

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」
// verifies: FR-107
#[test]
fn 待つ状態の文書を閉じる確認の保存は_2_つ目の保存を始めずに無視する() {
    type Start = fn() -> Harness;
    let starts: [(&str, Start); 3] = [
        ("CheckTarget", || {
            let mut h = edited();
            h.cmd_with("file.save_as", Args::new().with_str("path", "/w/n.txt"));
            h
        }),
        ("BuildingReplacement", replacing),
        ("WritingRecovery", writing_recovery),
    ];
    for (name, start) in starts {
        let mut h = start();
        let doc = h.doc_id();
        assert_eq!(h.pending_jobs(), 1, "{name}");
        h.cmd("buffer.close");
        assert_eq!(h.overlay(), "dialog", "{name}");
        h.clear_log();
        h.text("s");
        assert_eq!(h.pending_jobs(), 1, "{name}: 2 つ目の保存を始めない");
        assert_eq!(h.messages(), ["info.save.in_progress"], "{name}");
        assert!(h.editor.state().document(doc).is_some(), "{name}: 閉じない");
        assert!(h.is_dirty(), "{name}");
        // 開き直しの確認の「保存」も同じ
        let mut h = start();
        h.cmd_with(
            "file.reopen_with_encoding",
            Args::new().with_str("encoding", "utf-8"),
        );
        if h.overlay() == "dialog" {
            h.clear_log();
            h.text("s");
        }
        assert_eq!(h.pending_jobs(), 1, "{name}: 開き直し");
        assert_eq!(h.messages(), ["info.save.in_progress"], "{name}: 開き直し");
        assert!(h.is_dirty(), "{name}: 開き直し");
    }
}

// spec: 03 §9.7 の全状態の遷移表 (`WritingRecovery` の `file.save` の列)、03 §9.8 の「全保存」
#[test]
fn 全保存は_退避先への書込を待つ文書を飛ばす() {
    let mut h = two_edited();
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.cmd("file.save");
    h.run_jobs();
    h.answer_key("r");
    h.cmd("file.save_all");
    assert_eq!(h.pending_jobs(), 2, "a.txt の 2 つ目の保存を始めない");
    h.run_jobs();
    assert_eq!((disk(&h, A), disk(&h, B)), ("aaa".into(), "ybbb".into()));
}

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」(`Saving` の文書の `app.save_and_quit`)
#[test]
fn 保存中の文書の_app_save_and_quit_は後続を付けるだけで_確認は_app_quit_で出す() {
    let mut h = edited();
    h.cmd("file.save");
    h.cmd("app.save_and_quit");
    h.advance_ms(10_000);
    assert_eq!(h.overlay(), "", "5 秒の待ちを始めない");
    h.cmd("app.quit");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.answer(0);
    h.run_jobs();
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」(`app.save_and_quit`)、07 §18.4
// verifies: FR-107
#[test]
fn 待つ状態の_app_save_and_quit_は無視し_終了コードも変えない() {
    for start in [replacing as fn() -> Harness, writing_recovery] {
        let mut h = start();
        h.cmd("app.save_and_quit");
        assert_eq!(h.pending_jobs(), 1, "2 つ目の保存を始めない");
        assert_eq!(h.messages(), ["info.save.in_progress"]);
        h.run_jobs();
        assert_eq!(rescue(&h), None, "後続を付けない");
    }
    // 退避先に書くのを待つ終了 (終了コード 4) は、無視した要求で変えない
    let mut h = writing_recovery();
    h.cmd("app.quit_with_error");
    h.cmd("app.save_and_quit");
    h.advance_ms(5000);
    h.answer(1);
    h.advance_ms(2000);
    assert_eq!(h.quit_code(), Some(4));
}

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」(ほかの文書の `WritingRecovery`)
#[test]
fn ほかの文書を退避先に書く間の_app_save_and_quit_は_保存してから書込を待つ() {
    let mut h = two_edited();
    h.cmd("file.save");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_jobs();
    h.answer_key("r");
    let recovery = h.run_one_job_held();
    h.open(B);
    h.cmd("app.save_and_quit");
    h.run_jobs();
    assert_eq!(disk(&h, B), "ybbb");
    assert_eq!((h.overlay(), rescue(&h)), ("", None), "退避の書込を待つ");
    h.deliver(recovery);
    assert_eq!(confirm(&h), Some("unsaved"), "a.txt は dirty のまま");
}

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」(`CheckingUnchanged` は照合を捨てて保存を始める)
#[test]
fn 未編集の照合を待つ間に編集した文書の後続のある保存は_照合を捨てて始める() {
    let mut h = Harness::new().with_file(A, b"aaa");
    h.open(A);
    h.run_jobs();
    h.cmd("file.save");
    assert_eq!(h.pending_jobs(), 1, "照合を待つ");
    h.text("x");
    h.cmd("buffer.close");
    h.text("s");
    assert_eq!(h.pending_jobs(), 1, "照合は捨て、保存だけ");
    h.run_jobs();
    assert_eq!(disk(&h, A), "xaaa");
    assert!(
        !h.messages().iter().any(|m| m == "info.save.aborted"),
        "捨てた照合は知らせない: {:?}",
        h.messages()
    );
}

// ---------- #685: 確認・入力の間の終了の要求 ----------

/// バイナリを開いて、開くときの確認を出した状態 (a.txt は dirty)。
fn asking_binary() -> Harness {
    let mut h = edited().with_file("/w/b.bin", b"a\0b\0c\0\x01\x02");
    h.open("/w/b.bin");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("open.binary"));
    h
}

// spec: 03 §9.7 の「置き換えると宙に浮く確認・入力」
#[test]
fn 開くときの確認や文字コードの入力がパレットに置き換わったら_開くのを中止する() {
    for encoding in [false, true] {
        let mut h = asking_binary();
        if encoding {
            h.answer_key("e");
        }
        h.clear_log();
        h.cmd("ui.palette_open");
        assert_eq!(h.overlay(), "palette", "{encoding}");
        assert_eq!(h.messages(), ["info.open.cancelled"], "{encoding}");
        h.keys("esc");
        let loading = (0..32).map(DocumentId).any(|id| {
            h.editor.state().document(id).is_some_and(|d| {
                d.path
                    .as_ref()
                    .is_some_and(|p| p.display().ends_with("b.bin"))
            })
        });
        assert!(!loading, "読込中の文書を残さない ({encoding})");
    }
}

// spec: 03 §9.7 の「確認・入力の間の終了の要求」・「終了を進める前に待つもの」(開くときの文字コードの入力)
// verifies: FR-107
#[test]
fn 保存を待つ終了の_2_回目の要求は_開くときの文字コードの入力を置き換えない() {
    let mut h = edited().with_file("/w/b.bin", b"a\0b\0c\0\x01\x02");
    h.cmd("file.save");
    let saved = h.run_one_job_held();
    h.cmd("app.quit");
    h.open("/w/b.bin");
    h.run_jobs();
    h.answer_key("e");
    assert_eq!(h.overlay(), "prompt");
    h.cmd("app.quit");
    h.advance_ms(6000);
    assert_eq!(h.overlay(), "prompt");
    h.deliver(saved);
    assert_eq!((h.overlay(), rescue(&h)), ("prompt", None), "保留する");
    h.keys("esc");
    assert_eq!((h.overlay(), rescue(&h)), ("", None), "Esc で終了もやめる");
    assert!(!h.editor.state().quit_carried());
}

// spec: 03 §9.7 の「確認・入力の間の終了の要求」(読込中の標準入力の確認)・「後続が終了の保存に、ほかの後続を付けるとき」
// verifies: FR-107
#[test]
fn 終了を待つ標準入力の読込に_閉じるの後続を付けても終了を保つ() {
    let fake = FakeStdin::new([StdinStep::Hang]);
    let mut h = Harness::builder()
        .defer_start()
        .stdin(Arc::new(fake.clone()))
        .build();
    h.editor
        .state_mut()
        .open_stdin(OpenOptions::default(), StdinKind::Stream);
    h.started();
    let job = (0..16).map(JobId).find(|j| {
        h.editor.on_job_result(JobOutput {
            job: *j,
            body: JobResult::Progress { bytes: 4, total: 0 },
        });
        h.cmd("app.quit");
        confirm(&h) == Some("stdin_loading")
    });
    assert!(job.is_some(), "標準入力の読込のジョブ");
    h.clear_log();
    h.cmd("app.quit");
    assert_eq!(h.messages(), ["info.quit.answer_first"]);
    assert_eq!(confirm(&h), Some("stdin_loading"));
    // ここまでで開く (終了) の結果を待つ間に、閉じるでも「ここまでで開く」を選ぶ
    h.answer(0);
    h.cmd("buffer.close");
    assert_eq!(confirm(&h), Some("stdin_loading"));
    h.answer(0);
    assert!(h.editor.state().quit_carried(), "終了を保つ");
}

// spec: 03 §9.7 の「確認・入力の間の終了の要求」、04 §15.2 の `info.quit.answer_first`
// verifies: FR-107
#[test]
fn 保存の連鎖の確認と入力の間の終了の要求は無視して_先に答えるよう示す() {
    type Start = fn() -> Harness;
    let starts: [(&str, Start); 10] = [
        ("AskUnsaved (終了)", || {
            let mut h = edited();
            h.cmd("app.quit_with_error");
            h
        }),
        ("AskUnsaved (閉じる)", || {
            let mut h = edited();
            h.cmd("buffer.close");
            h
        }),
        ("AskName", || {
            let mut h = edited();
            h.cmd("file.save_as");
            h.text("2");
            h
        }),
        ("ConfirmOverwrite", || {
            let mut h = edited().with_file(B, b"b");
            h.cmd_with("file.save_as", Args::new().with_str("path", B));
            h.run_jobs();
            h
        }),
        ("ConfirmReplacement", || {
            let mut h = replacing();
            h.run_jobs();
            h
        }),
        ("AfterFailure", || {
            let mut h = edited();
            h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
            h.cmd("file.save");
            h.run_jobs();
            h
        }),
        ("AskName (書式付き)", || {
            let mut h = Harness::new();
            h.run_jobs();
            h.text("x");
            let sjis = Args::new().with_str("encoding", "shift_jis");
            h.cmd_with("file.set_encoding", sjis);
            h
        }),
        ("読み取り専用を解除して保存", || {
            let mut h = Harness::new().with_file(A, b"aaa");
            h.fs.set_readonly(A, true);
            h.open(A);
            h.run_jobs();
            h.cmd("file.toggle_read_only");
            h.text("x");
            h.cmd("file.save");
            assert_eq!(confirm(&h), Some("save.read_only"));
            h
        }),
        ("開くときの確認", asking_binary),
        ("開くときの文字コードの入力", || {
            let mut h = asking_binary();
            h.answer_key("e");
            assert_eq!(h.overlay(), "prompt");
            h
        }),
    ];
    for (name, start) in starts {
        for cmd in ["app.quit", "app.quit_with_error", "app.save_and_quit"] {
            let mut h = start();
            let before = (h.overlay(), confirm(&h));
            assert_ne!(before.0, "", "{name}");
            h.clear_log();
            h.cmd(cmd);
            assert_eq!(h.messages(), ["info.quit.answer_first"], "{name} {cmd}");
            assert_eq!((h.overlay(), confirm(&h)), before, "{name} {cmd}");
            assert_eq!(rescue(&h), None, "{name} {cmd}");
            assert_eq!(h.pending_jobs(), 0, "{name} {cmd}");
        }
    }
    // 無視した要求は終了コードも変えない
    let mut h = edited();
    h.cmd("app.quit_with_error");
    h.cmd("app.quit");
    h.text("d");
    assert_eq!(h.quit_code(), Some(4));
}

// spec: 03 §9.7 の「確認・入力の間の終了の要求」(名前の入力の `Ctrl+Q`)、07 §7.1
#[test]
fn 名前の入力の間の_ctrl_q_は入力した名前を残す() {
    let mut h = Harness::new();
    h.text("x");
    h.cmd("file.save");
    h.text("/w/n.txt");
    h.keys("ctrl+q");
    assert_eq!(h.overlay(), "prompt");
    h.keys("enter");
    h.run_jobs();
    assert_eq!(disk(&h, "/w/n.txt"), "x");
    assert_eq!(rescue(&h), None);
}

// spec: 03 §9.7 の「確認・入力の間の終了の要求」(連鎖のものでないオーバーレイは素通りする)
#[test]
fn パレットの間の_app_quit_は今までどおり届く() {
    let mut h = edited();
    h.cmd("ui.palette_open");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("unsaved"));
    // 保存を待つときは待つだけで、2 回目の要求で確認に置き換える
    let mut h = edited();
    h.cmd("file.save");
    h.cmd("ui.palette_open");
    h.cmd("app.quit");
    assert_eq!(h.overlay(), "palette");
    h.advance_ms(5000);
    assert_eq!(h.overlay(), "palette", "時間では置き換えない");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("quit_saving"));
}

// ---------- #686: 終了が止まるとき ----------

/// a.txt と b.txt の保存を待って終了しようとしていて、a.txt の保存が失敗した状態 (b.txt の保存はまだ終わっていない)。
fn quitting_one_failed() -> Harness {
    let mut h = two_edited();
    h.cmd("file.save");
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    assert_eq!(h.pending_jobs(), 2);
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    assert_eq!((confirm(&h), h.pending_jobs()), (Some("save_failed"), 1));
    h
}

// spec: 03 §9.7 の「終了が止まるとき」、(f) 2 の「退避先に保存・中止を選べば終了しない」
// verifies: FR-107
#[test]
fn 終了を待つ保存の_1_件を中止したら_ほかの保存の完了で終了しない() {
    // 失敗の確認の中止
    let mut h = quitting_one_failed();
    h.keys("esc");
    h.run_jobs();
    assert_eq!(disk(&h, B), "ybbb", "ほかの保存は続ける");
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    // 退避先に保存 (終了は、書き終えても進まない)
    let mut h = quitting_one_failed();
    h.answer_key("r");
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    // 保存の取消し (`Cancelled`)
    let mut h = two_edited();
    h.cmd("file.save");
    h.cancel_jobs();
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    h.deliver_ready();
    h.run_jobs();
    assert_eq!(disk(&h, B), "ybbb");
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    // 5 秒の待ちも捨てている
    h.advance_ms(10_000);
    assert_eq!(h.overlay(), "");
}

// spec: 03 §9.7 の「終了が止まるとき」(破棄の印を含む終了の連鎖を捨てる)、§9.8 の安全の不変条件 1・2
// verifies: FR-107
#[test]
fn 中止した連鎖の破棄の印で_ほかの保存の完了が終了しない() {
    let mut h = two_edited();
    h.fs.add_file("/w/c.txt", b"ccc");
    h.open("/w/c.txt");
    h.run_jobs();
    h.text("z");
    // c.txt を破棄、b.txt を保存 (待つ)、a.txt も保存して、もう一度終了を求める
    h.cmd("app.quit");
    h.text("d");
    assert_eq!(confirm(&h), Some("unsaved"));
    h.text("s");
    h.open(A);
    h.cmd("file.save");
    h.cmd("app.quit");
    assert_eq!(h.pending_jobs(), 2);
    // 先の保存 (b.txt) が失敗し、その確認を中止する → a.txt の保存の完了で終了しない
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    assert_eq!(confirm(&h), Some("save_failed"));
    h.keys("esc");
    h.run_jobs();
    assert_eq!(disk(&h, A), "xaaa");
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    // 次の終了では、破棄と答えた c.txt も尋ね直す
    h.cmd("app.quit");
    h.text("d");
    assert_eq!(rescue(&h), None);
    h.text("d");
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7 の「終了が止まるとき」(全保存の 1 件の失敗)
// verifies: FR-107
#[test]
fn 全保存の_1_件が失敗したら_終了をやめて一覧を示す() {
    let mut h = two_edited();
    h.cmd("file.save_all");
    h.cmd("app.quit");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save_all_failed"));
    h.keys("esc");
    h.advance_ms(10_000);
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
    assert!(h.editor.state().quit_state_consistent());
}

// spec: 03 §9.7 の「終了が止まるとき」(終了を運ぶ入力が、終了を運ばないオーバーレイに置き換えられた)
#[test]
fn 終了の前の名前の入力をパレットで置き換えたら_終了をやめる() {
    let mut h = Harness::new();
    h.text("x");
    h.cmd("app.quit");
    h.text("s");
    assert_eq!(h.overlay(), "prompt");
    h.cmd("ui.palette_open");
    assert!(!h.editor.state().quit_carried());
    h.keys("esc");
    assert_eq!((h.overlay(), rescue(&h)), ("", None));
}

// spec: 03 §9.7 の「終了を進める前に待つもの」(1)・(2)
// verifies: FR-107
#[test]
fn 終了が進むとき_ほかの確認や入力を未保存の確認で置き換えない() {
    // 保存を待つ間に開いた名前の入力 (b.txt) は残し、閉じた後に終了を進める
    let mut h = two_edited();
    h.cmd("file.save");
    h.cmd("app.quit");
    h.open(B);
    h.cmd("file.save_as");
    h.text("2");
    h.run_jobs();
    assert_eq!(disk(&h, A), "xaaa");
    assert_eq!(h.overlay(), "prompt", "入力を置き換えない");
    h.keys("enter");
    h.run_jobs();
    assert_eq!(
        (h.overlay(), rescue(&h)),
        ("", Some(QuitRescue::None)),
        "答えて保存が終わったので終了を進める"
    );
    // 連鎖の中の保存が終わっても、ほかの保存が残っていれば待つ
    let mut h = two_edited();
    h.cmd("app.quit");
    h.text("s");
    h.open(B);
    h.cmd("file.save");
    h.run_one_job();
    assert_eq!((h.overlay(), rescue(&h)), ("", None), "b.txt の保存を待つ");
    h.run_jobs();
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7 の「待つ間の `Esc` と終了」(進めるのを保留した終了)、04 §7.5、04 §15.2 の `info.quit.stopped`
// verifies: FR-107
#[test]
fn 進めるのを保留した終了は_ほかの確認や入力を_esc_で閉じたらやめる() {
    // 名前の入力・パレットに替えた後・確認のキャンセルを `Enter` で選ぶ・照合・置換の一覧を作る間と一覧の `Esc`
    type Wait = fn(&mut Harness);
    let waits: [(&str, Wait); 7] = [
        ("名前の入力", |h| {
            h.cmd("file.save_as");
        }),
        ("パレット", |h| {
            h.cmd("file.save_as");
            h.cmd("ui.palette_open");
        }),
        ("閉じる確認", |h| {
            h.cmd("buffer.close");
        }),
        ("閉じる確認のキャンセルを Enter", |h| {
            h.cmd("buffer.close");
            h.keys("tab tab");
        }),
        ("照合", |h| {
            h.cmd_with("file.save_as", Args::new().with_str("path", "/w/n.txt"));
        }),
        ("置換の一覧を作る間", |h| {
            unmappable_b(h);
            h.answer_key("r");
            assert_eq!((h.overlay(), h.pending_jobs()), ("", 1));
        }),
        ("置換の一覧", |h| {
            unmappable_b(h);
            h.answer_key("r");
            h.run_jobs();
            assert_eq!(confirm(h), Some("save.unmappable_replace"));
        }),
    ];
    for (name, wait) in waits {
        let mut h = two_edited();
        h.cmd("file.save");
        h.cmd("app.quit");
        let saved = h.run_one_job_held();
        h.open(B);
        if name == "パレット" {
            h.cmd("file.save_as");
            h.deliver(saved);
            h.cmd("ui.palette_open");
        } else {
            wait(&mut h);
            h.deliver(saved);
        }
        assert!(h.editor.state().quit_carried(), "{name}: 保留している");
        assert_eq!(rescue(&h), None, "{name}");
        h.clear_log();
        h.keys(if name.ends_with("Enter") {
            "enter"
        } else {
            "esc"
        });
        assert!(
            h.messages().iter().any(|m| m == "info.quit.stopped"),
            "{name}: {:?}",
            h.messages()
        );
        assert!(!h.editor.state().quit_carried(), "{name}");
        h.run_jobs();
        assert_eq!(rescue(&h), None, "{name}");
        assert_ne!(confirm(&h), Some("unsaved"), "{name}");
    }
}

/// b.txt を「破棄」と答えた後、a.txt を保存して (待つ) 、b.txt の保存を求め直す。
fn saving_a_after_discarding_b() -> Harness {
    let mut h = two_edited();
    h.open(B);
    h.cmd("app.quit");
    h.text("d");
    assert_eq!(confirm(&h), Some("unsaved"));
    h.text("s");
    assert_eq!(h.pending_jobs(), 1);
    h.open(B);
    h
}

// spec: 03 §9.8 の「破棄」(保存を求めた時点で印を外す)、§9.8 の安全の不変条件 1・2
// verifies: FR-107
#[test]
fn 破棄と答えた文書の保存を求めたら_失敗や中止の後に尋ねずに終了しない() {
    // (a) 失敗の確認の `Esc`
    let mut h = saving_a_after_discarding_b();
    let saved = h.run_one_job_held();
    h.cmd("file.save");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    h.keys("esc");
    h.deliver(saved);
    assert_ne!(rescue(&h), Some(QuitRescue::None), "(a)");
    // (b) 失敗の確認の置き換え (パレット)
    let mut h = saving_a_after_discarding_b();
    let saved = h.run_one_job_held();
    h.cmd("file.save");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    h.cmd("ui.palette_open");
    h.deliver(saved);
    assert_ne!(rescue(&h), Some(QuitRescue::None), "(b)");
    // (c) 名前の入力の `Esc` (終了はまだ進んでいる)
    let mut h = saving_a_after_discarding_b();
    let saved = h.run_one_job_held();
    h.cmd("file.save_as");
    h.keys("esc");
    h.deliver(saved);
    assert_eq!(rescue(&h), None, "(c)");
    assert_eq!(confirm(&h), Some("unsaved"), "(c) 尋ね直す");
    // (d) 全保存 (保存の取消し)
    let mut h = saving_a_after_discarding_b();
    h.cmd("file.save_all");
    h.cancel_jobs();
    h.deliver_ready();
    h.run_jobs();
    assert_ne!(rescue(&h), Some(QuitRescue::None), "(d)");
    // (e) 全保存で飛ばす無題の文書の印も外す
    let mut h = edited();
    h.cmd("file.new");
    h.text("u");
    h.cmd("app.quit");
    h.text("d");
    h.text("s");
    assert_eq!(h.pending_jobs(), 1, "a.txt の保存を待つ");
    h.cmd("file.save_all");
    h.run_jobs();
    assert_eq!(disk(&h, A), "xaaa");
    assert_ne!(rescue(&h), Some(QuitRescue::None), "(e)");
}

// spec: 03 §9.7 の「終了が止まるとき」(その保存の文書の確認が終了を引き継いだか)
// verifies: FR-107
#[test]
fn 保存の取消しは_ほかの文書の終了を運ぶ確認が出ていても終了を止める() {
    let mut h = two_edited();
    h.cmd("file.save");
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    // a.txt の保存が失敗して、終了を運ぶ確認が出る
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    assert!(h.editor.state().overlay_carries_quit());
    // b.txt の保存は取り消された
    h.cancel_jobs();
    h.deliver_ready();
    h.run_jobs();
    assert!(!h.editor.state().quit_carried(), "終了は止まる");
    assert_eq!(confirm(&h), Some("save_failed"), "a.txt の確認は残す");
}

// spec: 03 §9.7 の「終了が止まるとき」(終了を運ぶ確認が、ほかの文書の終了を運ぶ確認に置き換わる)
// verifies: FR-107
#[test]
fn 終了を運ぶ確認がほかの文書の確認に置き換わったら_終了の連鎖で尋ね直す() {
    let mut h = two_edited();
    h.cmd("file.save");
    h.open(B);
    h.cmd("file.save");
    h.cmd("app.quit");
    for _ in 0..2 {
        h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
        h.run_one_job();
        assert_eq!(confirm(&h), Some("save_failed"));
    }
    let m = confirm_message(&mut h);
    assert!(m.contains(B), "後の失敗の確認: {m}");
    assert!(h.editor.state().quit_carried());
    // b.txt を別名で保存すると、置き換わった a.txt を尋ね直す
    h.answer_key("a");
    h.text("/w/n.txt");
    h.keys("enter");
    h.run_jobs();
    assert_eq!((confirm(&h), rescue(&h)), (Some("unsaved"), None));
    assert_eq!(h.doc_path().as_deref(), Some(A));
}
