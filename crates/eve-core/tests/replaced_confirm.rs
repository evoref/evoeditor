//! 答えずに別のオーバーレイに置き換わった確認・入力の内容を残す (docs/03 §9.7 の「置き換わった確認・入力で残すもの」、
//! Issue #719)。

use eve_core::{
    Args, FileTime, FsErrorKind, FsPath, InflightRecord, SaveMethod, SwapBody, SwapEntry, SwapOwner,
};
use eve_testkit::helpers::cell_text;
use eve_testkit::{FsOp, Harness};
use eve_text::LineEnding;
use eve_view::{MessageLevel, OverlayModel};

const A: &str = "/w/a.txt";
const B: &str = "/w/b.txt";
const C: &str = "/w/c.txt";
const BACKUP: &str = "/s/backup/a.txt.1";

fn confirm(h: &Harness) -> Option<&'static str> {
    h.editor.state().confirm_name()
}

/// 表示中のメッセージ (レベル, 本文)。
fn shown(h: &mut Harness) -> Option<(MessageLevel, String)> {
    let m = h.frame().messages.current?;
    Some((m.level, cell_text(&m.text)))
}

/// 何も開いていない状態で、メッセージ履歴の「レベル 本文」の列 (時刻は除く)。
fn history(h: &mut Harness) -> Vec<String> {
    h.cmd("ui.message_history");
    let f = h.frame();
    let Some(OverlayModel::Help { lines, .. }) = f.overlays.into_iter().next() else {
        panic!("履歴が出ていない")
    };
    h.keys("esc");
    lines
        .iter()
        .filter_map(|l| {
            let key = cell_text(l.key.as_ref()?);
            let level = key.split_once(' ')?.1.to_owned();
            Some(format!("{level} {}", cell_text(&l.text)))
        })
        .collect()
}

/// `needle` を含む履歴の行の数。
fn count(h: &mut Harness, needle: &str) -> usize {
    history(h).iter().filter(|l| l.contains(needle)).count()
}

/// a.txt・b.txt・c.txt を編集した状態 (a.txt を表示中)。
fn edited() -> Harness {
    let mut h = Harness::new()
        .with_file(A, b"aaa")
        .with_file(B, b"bbb")
        .with_file(C, b"ccc");
    for p in [C, B, A] {
        h.open(p);
        h.run_jobs();
        h.text("x");
    }
    h.clear_log();
    h
}

/// `path` の文書の保存を始める (ジョブは走らせない)。
fn save(h: &mut Harness, path: &str) {
    h.open(path);
    h.cmd("file.save");
}

/// 先頭の保存を `kind` で失敗させる。
fn fail(h: &mut Harness, kind: FsErrorKind) {
    h.fs.fail_next(FsOp::WriteAtomic, kind);
    h.run_one_job();
}

/// a.txt の失敗の確認が、b.txt の失敗の確認に置き換わった状態。
fn a_replaced_by_b(kind: FsErrorKind) -> Harness {
    let mut h = edited();
    save(&mut h, A);
    save(&mut h, B);
    fail(&mut h, kind);
    assert_eq!(confirm(&h), Some("save_failed"));
    let m = shown(&mut h);
    assert!(
        m.as_ref().is_none_or(|(l, _)| *l == MessageLevel::Info),
        "確認が出ている間は二重に知らせない: {m:?}"
    );
    fail(&mut h, FsErrorKind::DiskFull);
    assert_eq!(confirm(&h), Some("save_failed"));
    h
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」
// verifies: NFR-602
#[test]
fn 続けて失敗した_2_つの保存は_前の失敗をエラーと履歴に_1_回だけ残す() {
    let mut h = a_replaced_by_b(FsErrorKind::PermissionDenied);
    let (level, text) = shown(&mut h).expect("a.txt の失敗を示す");
    assert_eq!(level, MessageLevel::Error);
    assert!(text.contains(A) && text.contains("権限"), "{text}");
    h.keys("esc");
    assert_eq!(h.overlay(), "");
    assert_eq!(count(&mut h, "エラー /w/a.txt に書き込む権限"), 1);
    // b.txt は自分で答えた: 失敗は確認で読んだので、今までどおり中止だけを示す
    let b: Vec<String> = history(&mut h)
        .into_iter()
        .filter(|l| l.contains(B))
        .collect();
    assert_eq!(b.len(), 1, "{b:?}");
    assert!(b[0].contains("保存を中止しました"), "{b:?}");
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」、§9.7 (e) の `InPlaceFailed`・`ReplacedMovedToBackup`
// verifies: AC-NFR-301-2
#[test]
fn 置き換わった失敗の退避とバックアップのパスが残る() {
    // 直接上書きの途中の失敗
    let mut h = edited();
    save(&mut h, A);
    fail(&mut h, FsErrorKind::BackupFailed);
    assert_eq!(confirm(&h), Some("save.overwrite_without_backup"));
    h.fs.fail_next(
        FsOp::WriteInPlace,
        FsErrorKind::InPlaceFailed {
            backup: Some(FsPath::new(BACKUP)),
        },
    );
    h.answer(0);
    save(&mut h, B);
    h.run_one_job();
    assert_eq!(confirm(&h), Some("save_failed"));
    fail(&mut h, FsErrorKind::DiskFull);
    let (level, text) = shown(&mut h).expect("a.txt の失敗を示す");
    assert_eq!(level, MessageLevel::Error);
    assert!(text.contains(A) && text.contains(BACKUP), "{text}");
    h.keys("esc");
    assert_eq!(count(&mut h, BACKUP), 1);
    // 元のファイルが退避名に移った失敗
    let mut h = a_replaced_by_b(FsErrorKind::ReplacedMovedToBackup {
        backup: FsPath::new(BACKUP),
    });
    h.keys("esc");
    assert_eq!(count(&mut h, BACKUP), 1);
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」、04 §8.9
#[test]
fn 読まれていない警告を置き換えず_履歴と未読の件数に残す() {
    let mut h = edited();
    for p in [A, B, C] {
        save(&mut h, p);
    }
    h.editor
        .state_mut()
        .show_message(MessageLevel::Warn, "info.save.unchanged", &[("path", "w")]);
    let (before, unread) = (shown(&mut h), h.frame().messages.unread);
    for _ in 0..3 {
        fail(&mut h, FsErrorKind::DiskFull);
    }
    assert_eq!(shown(&mut h), before, "表示中の警告を残す");
    assert_eq!(
        h.frame().messages.unread,
        unread + 2,
        "a.txt と b.txt の失敗"
    );
    h.keys("esc");
    assert_eq!(count(&mut h, "エラー ディスクの空きが足りない"), 2);
}

// spec: 03 §9.8 の全保存の「完了」、§9.7 の「置き換わった確認・入力で残すもの」
// verifies: AC-FR-104-1
#[test]
fn 置き換わった全保存の失敗の一覧は_1_件ずつ残る() {
    let mut h = edited();
    // c.txt の文書は全保存の対象から外し、後から単独で保存する
    h.open(C);
    h.cmd("edit.undo");
    h.open(A);
    h.cmd("file.save_all");
    assert_eq!(h.pending_jobs(), 2);
    h.open(C);
    h.text("y");
    h.cmd("file.save");
    // 保存は文書の順 (a.txt が後)
    fail(&mut h, FsErrorKind::PermissionDenied);
    fail(
        &mut h,
        FsErrorKind::ReplacedMovedToBackup {
            backup: FsPath::new(BACKUP),
        },
    );
    assert_eq!(confirm(&h), Some("save_all_failed"));
    fail(&mut h, FsErrorKind::DiskFull);
    assert_eq!(confirm(&h), Some("save_failed"), "一覧が置き換わった");
    let (level, text) = shown(&mut h).expect("一覧の件数を示す");
    assert_eq!(level, MessageLevel::Error);
    assert!(
        text.starts_with("2 件の文書を保存できませんでした"),
        "{text}"
    );
    h.keys("esc");
    assert_eq!(count(&mut h, "エラー 2 件の文書を保存できませんでした"), 1);
    assert_eq!(count(&mut h, "エラー /w/b.txt: "), 1);
    assert_eq!(count(&mut h, "エラー /w/a.txt: "), 1);
    assert_eq!(count(&mut h, BACKUP), 1);
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(終了を運ぶ確認に置き換わる)
// verifies: FR-107
#[test]
fn 終了を引き継いでも失敗は残し_中止は履歴にだけ残す() {
    let mut h = edited();
    save(&mut h, A);
    save(&mut h, B);
    h.cmd("app.quit");
    h.clear_log();
    fail(&mut h, FsErrorKind::PermissionDenied);
    fail(&mut h, FsErrorKind::DiskFull);
    assert!(h.editor.state().quit_carried(), "終了は続く");
    assert!(shown(&mut h).is_some_and(|(_, t)| t.contains(A)));
    h.keys("esc");
    assert_eq!(count(&mut h, "エラー /w/a.txt に書き込む権限"), 1);
    assert_eq!(count(&mut h, "保存を中止しました (/w/a.txt"), 0);
    // 何も書いていない確認 (外部の変更): 終了の連鎖の次で尋ね直すので、中止は表示しない。終了をやめたときのために履歴に残す
    let mut h = edited();
    save(&mut h, A);
    save(&mut h, B);
    h.cmd("app.quit");
    h.fs.add_file(A, b"external");
    h.run_one_job();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    h.clear_log();
    fail(&mut h, FsErrorKind::DiskFull);
    assert_eq!(confirm(&h), Some("save_failed"));
    assert_eq!(h.messages(), [""; 0]);
    h.keys("esc");
    assert_eq!(count(&mut h, "保存を中止しました (/w/a.txt"), 1);
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(何も書いていない確認と名前の入力)
#[test]
fn 書く前の確認と名前の入力が置き換わったら_中止と同じ知らせを残す() {
    // 外部の変更の確認
    let mut h = edited();
    save(&mut h, A);
    save(&mut h, B);
    h.fs.add_file(A, b"external");
    h.run_one_job();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    fail(&mut h, FsErrorKind::DiskFull);
    assert_eq!(confirm(&h), Some("save_failed"));
    let (level, text) = shown(&mut h).expect("a.txt の中止を示す");
    assert_eq!(level, MessageLevel::Info);
    assert!(text.starts_with("保存を中止しました (/w/a.txt"), "{text}");
    // 名前の入力
    let mut h = edited();
    save(&mut h, B);
    h.open(A);
    h.cmd("file.save_as");
    assert_eq!(h.overlay(), "prompt");
    fail(&mut h, FsErrorKind::DiskFull);
    assert_eq!(confirm(&h), Some("save_failed"));
    h.keys("esc");
    assert_eq!(count(&mut h, "保存を中止しました (/w/a.txt"), 1);
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(同じ文書の確認・入力)
#[test]
fn 名前の入力が同じ文書の失敗の確認に置き換わっても_中止とは言わない() {
    let mut h = edited();
    save(&mut h, A);
    h.cmd("file.save_as");
    assert_eq!(h.overlay(), "prompt");
    h.clear_log();
    fail(
        &mut h,
        FsErrorKind::InPlaceFailed {
            backup: Some(FsPath::new(BACKUP)),
        },
    );
    assert_eq!(confirm(&h), Some("save_failed"));
    assert_eq!(
        h.messages(),
        [""; 0],
        "書きかけのファイルを「書き換えていません」と言わない"
    );
}

// spec: 03 §9.7 の「中止」の行 (利用者が答えた確認は今までどおり)
#[test]
fn 自分で答えた確認は_今までどおりで二重に知らせない() {
    for (key, want) in [("esc", "info.save.aborted"), ("r", "info.save.to_recovery")] {
        let mut h = edited();
        save(&mut h, A);
        fail(&mut h, FsErrorKind::PermissionDenied);
        h.clear_log();
        if key == "esc" {
            h.keys(key);
        } else {
            h.answer_key(key);
        }
        h.run_jobs();
        assert_eq!(h.messages(), [want], "{key}");
        assert_eq!(count(&mut h, "書き込む権限"), 0, "{key}");
    }
    // 「別名で保存」は名前の入力に替わるだけ
    let mut h = edited();
    save(&mut h, A);
    fail(&mut h, FsErrorKind::PermissionDenied);
    h.clear_log();
    h.answer_key("a");
    assert_eq!(h.overlay(), "prompt");
    assert_eq!(h.messages(), [""; 0]);
    // 全保存の一覧を閉じる
    let mut h = edited();
    h.cmd("file.save_all");
    h.fs.fail_next(FsOp::WriteAtomic, FsErrorKind::DiskFull);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save_all_failed"));
    h.keys("esc");
    assert_eq!(count(&mut h, "エラー"), 0);
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(開くときの確認)
#[test]
fn 置き換わった開くときの確認の知らせは_表示中の警告を置き換えない() {
    let mut h = edited().with_file("/w/b.bin", b"a\0b\0c\0\x01\x02");
    h.open("/w/b.bin");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("open.binary"));
    h.editor
        .state_mut()
        .show_message(MessageLevel::Warn, "info.save.unchanged", &[("path", "w")]);
    let before = shown(&mut h);
    h.cmd("ui.palette_open");
    assert_eq!(shown(&mut h), before);
    h.keys("esc");
    assert_eq!(count(&mut h, "/w/b.bin"), 1, "履歴に残る");
}

fn stale_swap(path: &str) -> (SwapEntry, Option<SwapBody>) {
    let entry = SwapEntry {
        dir: FsPath::from("/s/swap/a-1.swp"),
        path: Some(FsPath::from(path)),
        untitled_name: None,
        revision: 7,
        len: 12,
        pid: 4242,
        owner: SwapOwner::Stale,
        sensitive: false,
        modified: Some(FileTime {
            secs: 4_000_000_000,
            nanos: 0,
        }),
        readable: true,
        encoding: None,
    };
    let body = SwapBody {
        text: "recovered".to_owned(),
        encoding: eve_core::Encoding::Utf8,
        has_bom: false,
        default_eol: LineEnding::Lf,
        pua_escaped: false,
    };
    (entry, Some(body))
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(復旧の提案)、§10.3
// verifies: FR-118
#[test]
fn 答えていない復旧の提案は_置き換わったら出し直す() {
    let mut h = Harness::new()
        .with_file(A, b"old")
        .with_file("/w/b.bin", b"a\0b\0c\0\x01\x02");
    let (entry, body) = stale_swap(A);
    h.fs.add_swap_entry(entry, body);
    h.open(A);
    // ほかのファイルを読み込んでいる間に提案が出て、答える前に、開くときの確認が置き換える
    h.open("/w/b.bin");
    while confirm(&h).is_none() {
        assert!(h.run_one_job(), "提案が出る");
        h.advance_ms(0);
    }
    assert_eq!(confirm(&h), Some("swap_recovery"));
    h.run_jobs();
    assert_eq!(confirm(&h), Some("open.binary"));
    h.keys("esc");
    h.advance_ms(0);
    assert_eq!(confirm(&h), Some("swap_recovery"), "出し直す");
    h.answer(0);
    h.run_jobs();
    assert_eq!(h.doc_text(), "recovered");
}

// spec: 03 §9.7 の「置き換わった確認・入力で残すもの」(置換途中の痕跡の提案)、05 §4.6
#[test]
fn 答えていない痕跡の提案は_置き換わったら出し直す() {
    let mut h = Harness::new();
    h.fs.add_inflight(InflightRecord {
        target: FsPath::from(A),
        pid: 100,
        started_at: Some(FileTime { secs: 10, nanos: 0 }),
        method: SaveMethod::Atomic,
        tmp: None,
        backup: Some(FsPath::from("/w/a.txt.eve-bak-1")),
        backup_recorded: false,
        backup_complete: false,
        flag: FsPath::from("/s/inflight/1.toml"),
        malformed: false,
    });
    h.fs.add_file("/w/a.txt.eve-bak-1", b"original");
    h.run_jobs();
    h.advance_ms(0);
    assert_eq!(confirm(&h), Some("leftover_bak"));
    h.cmd_with("ui.palette_open", Args::new());
    assert_eq!(h.overlay(), "palette");
    h.advance_ms(0);
    assert_eq!(h.overlay(), "palette", "閉じるまで待つ");
    h.keys("esc");
    h.advance_ms(0);
    assert_eq!(confirm(&h), Some("leftover_bak"), "出し直す");
    h.answer(0);
    h.run_jobs();
    assert!(h.fs.exists(A));
}
