//! 保存の連鎖の途中の終了の要求 (docs/03 §9.7 の「退避先に書く間の終了」(#683)・「待つ状態の文書の、後続のある保存」(#684)・
//! 「確認・入力の間の終了の要求」(#685)・「終了が止まるとき」(#686))。状態と入力の総当たりは `quit_matrix.rs`。

use eve_core::{Args, FsErrorKind};
use eve_testkit::{FsOp, Harness};
use eve_view::{DocumentId, Effect, OverlayModel, QuitRescue};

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
    h.text("r");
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
    h.text("r");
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

// spec: 03 §9.7 の「退避先に書く間の終了」、04 §15.2 の `info.save.in_progress`・`ui.confirm.quit_saving`
// verifies: FR-107
#[test]
fn 退避先に書く間の終了は_5_秒待って確認を出し_中止して終了は緊急退避で終わる() {
    let mut h = writing_recovery();
    h.cmd("app.quit");
    assert_eq!(h.messages(), ["info.save.in_progress"]);
    assert_eq!(h.overlay(), "", "すぐには確認を出さない");
    h.advance_ms(4999);
    assert_eq!(h.overlay(), "");
    h.advance_ms(1);
    assert_eq!(confirm(&h), Some("quit_saving"));
    let m = confirm_message(&mut h);
    assert!(m.contains(A), "{m}");
    h.answer(1);
    assert_eq!(
        rescue(&h),
        Some(QuitRescue::DirtyDocuments),
        "書込の終わりを待たず、緊急退避で終わる"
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
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert_eq!(h.quit_code(), Some(4));
    assert!(
        h.editor.emergency_snapshot(doc).is_some(),
        "閉じた文書の内容は緊急退避で書く"
    );
}

// spec: 03 §9.7 の「退避先に書く間の終了」(中止して終了の最中の、閉じた文書の退避の失敗)
// verifies: FR-107
#[test]
fn 中止して終了の最中に閉じた文書の退避が失敗しても_緊急退避の対象に残す() {
    let mut h = two_edited();
    let a = h.doc_id();
    h.cmd("file.save");
    h.editor.state_mut().close_document(a);
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_one_job();
    // 退避の書込の失敗の結果は、まだ届いていない
    h.fs.fail_next(FsOp::WriteRecovery, FsErrorKind::DiskFull);
    let failed = h.run_one_job_held();
    // b.txt の保存は、取消しが間に合わずに終わりを待つ
    assert_eq!(h.overlay(), "");
    h.cmd("file.save");
    h.cmd("app.quit");
    h.cmd("app.quit");
    assert_eq!(confirm(&h), Some("quit_saving"));
    let saved = h.run_one_job_held();
    h.answer(1);
    assert_eq!(rescue(&h), None, "保存の終わりを待つ");
    h.deliver(failed);
    h.deliver(saved);
    assert_eq!(rescue(&h), Some(QuitRescue::DirtyDocuments));
    assert!(
        h.editor.emergency_snapshot(a).is_some(),
        "書けなかった内容を緊急退避で書く"
    );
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
    h.text("d");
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
    // 閉じた文書の退避が書けた: ほかに dirty な文書が無ければ終了する
    let (mut h, _) = writing_closed_recovery();
    h.cmd("app.quit");
    h.run_jobs();
    assert_eq!(h.fs.recovery_written().len(), 1);
    assert_eq!(rescue(&h), Some(QuitRescue::None));
}

// spec: 03 §9.7 の「退避先に書く間の終了」(待つ間の `Esc`)、04 §7.5
#[test]
fn 退避先に書く間の終了の待ちは_esc_でやめ_書込は続ける() {
    let mut h = writing_recovery();
    h.cmd("app.quit");
    h.keys("esc");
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
    }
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
    assert_eq!(h.quit_code(), Some(4));
}

// spec: 03 §9.7 の「待つ状態の文書の、後続のある保存」(ほかの文書の `WritingRecovery`)
#[test]
fn ほかの文書を退避先に書く間の_app_save_and_quit_は_保存してから書込を待つ() {
    let mut h = two_edited();
    h.cmd("file.save");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_jobs();
    h.text("r");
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

// spec: 03 §9.7 の「確認・入力の間の終了の要求」、04 §15.2 の `info.quit.answer_first`
// verifies: FR-107
#[test]
fn 保存の連鎖の確認と入力の間の終了の要求は無視して_先に答えるよう示す() {
    type Start = fn() -> Harness;
    let starts: [(&str, Start); 6] = [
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
    h.text("r");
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
    h.keys("esc");
    assert_eq!(confirm(&h), Some("unsaved"), "片付いたので終了を進める");
    h.text("d");
    assert_eq!(rescue(&h), Some(QuitRescue::None));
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
