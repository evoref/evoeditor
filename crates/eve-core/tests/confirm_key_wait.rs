//! 非同期に開いた確認の、1 文字のキーを受けない待ち (docs/04 §8.3.1、Issue #626)。

use eve_core::{
    CONFIRM_KEY_WAIT_MS, Encoding, FileTime, FsPath, InflightRecord, SaveMethod, SwapBody,
    SwapEntry, SwapOwner,
};
use eve_testkit::Harness;
use eve_text::LineEnding;
use eve_view::{InputEvent, KeyCode, KeyEvent, KeyKind, Modifiers};

const WAIT: u64 = CONFIRM_KEY_WAIT_MS.0;

/// 編集中の文書のファイルを外で書き換え、フォーカスの復帰で外部変更の確認が開いた状態 (開いた時刻が今)。
fn external_modified() -> Harness {
    let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.fs.add_file("/w/a.txt", b"changed\n");
    h.advance_ms(10_000);
    h.focus(false);
    h.focus(true);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("external_modified"));
    h
}

/// 編集中の 2 つの文書を終了の連鎖で尋ね、1 つ目の保存が済んで 2 つ目の未保存の確認 (既定は保存) が開いた状態。
fn second_unsaved() -> Harness {
    let mut h = Harness::new()
        .with_file("/w/a.txt", b"aaa\n")
        .with_file("/w/b.txt", b"bbb\n");
    for p in ["/w/a.txt", "/w/b.txt"] {
        h.open(p);
        h.run_jobs();
        h.text("x");
    }
    h.keys("ctrl+q");
    assert_eq!(confirm(&h), Some("unsaved"));
    h.text("s");
    assert_eq!(confirm(&h), None, "利用者の操作で開いた確認は待たない");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("unsaved"));
    h
}

fn confirm(h: &Harness) -> Option<&'static str> {
    h.editor.state().confirm_name()
}

fn repeat(h: &mut Harness, code: KeyCode, kind: KeyKind) {
    let window = h.window();
    let mut k = KeyEvent::press(code, Modifiers::NONE);
    k.kind = kind;
    h.editor.handle_input(window, InputEvent::Key(k));
}

// Issue #626 の再現: 打鍵の途中に確認が開き、続けて打った `hello` の `l` が「再読込 (自分の変更を破棄)」に当たる。
// verifies: FR-117
#[test]
fn 打鍵の途中に開いた確認に_続けて打った文字が当たらない() {
    let mut h = external_modified();
    for c in ["h", "e", "l", "l", "o"] {
        h.text(c);
        h.advance_ms(80);
    }
    h.run_jobs();
    assert_eq!(confirm(&h), Some("external_modified"), "確認は残る");
    h.keys("esc");
    assert_eq!(
        h.doc_text(),
        "xabc\n",
        "再読込せず、捨てた文字は本文に入らない"
    );
    assert!(h.is_dirty());
}

#[test]
fn 開いてから_299_ms_は受けず_300_ms_から受ける() {
    let mut h = external_modified();
    h.advance_ms(WAIT - 1);
    h.text("l");
    assert_eq!(confirm(&h), Some("external_modified"));

    let mut h = external_modified();
    h.advance_ms(WAIT);
    h.text("l");
    assert_eq!(confirm(&h), None);
    h.run_jobs();
    assert_eq!(h.doc_text(), "changed\n");
}

#[test]
fn 最後の打鍵から_299_ms_は受けず_300_ms_から受ける() {
    for (gap, accepted) in [(WAIT - 1, false), (WAIT, true)] {
        let mut h = external_modified();
        h.advance_ms(WAIT - 10);
        // 捨てた打鍵も数える
        h.text("l");
        h.advance_ms(gap);
        h.text("i");
        assert_eq!(confirm(&h).is_none(), accepted, "{gap} ms");
    }
}

#[test]
fn 打ち続けている間は明けず_明けた後の続きの文字も受けない() {
    let mut h = external_modified();
    // 3 秒打ち続ける (自動反復を含む)
    for i in 0..30 {
        match i % 3 {
            0 => h.text("l"),
            1 => repeat(&mut h, KeyCode::Char('l'), KeyKind::Repeat),
            _ => h.text("loading"),
        }
        h.advance_ms(100);
    }
    assert_eq!(confirm(&h), Some("external_modified"));
    // 手を止めて明けた後に打ち直した続き: 1 文字目は選択肢に無く、2 文字目は最後の打鍵から 300 ms の中
    h.advance_ms(1_000);
    h.text("a");
    h.advance_ms(100);
    h.text("l");
    assert_eq!(confirm(&h), Some("external_modified"));
}

#[test]
fn キーを離す知らせは打鍵に数えない() {
    let mut h = external_modified();
    h.advance_ms(WAIT - 1);
    repeat(&mut h, KeyCode::Char('o'), KeyKind::Release);
    h.advance_ms(1);
    h.text("i");
    assert_eq!(confirm(&h), None);
}

#[test]
fn 貼り付けと移動も最後の打鍵に数える() {
    for step in 0..2 {
        let mut h = external_modified();
        h.advance_ms(WAIT);
        if step == 0 {
            h.paste("l");
        } else {
            h.keys("right");
        }
        h.advance_ms(WAIT - 1);
        h.text("l");
        assert_eq!(confirm(&h), Some("external_modified"), "{step}");
        h.advance_ms(WAIT);
        h.text("l");
        assert_eq!(confirm(&h), None, "{step}");
    }
}

#[test]
fn 利用者の操作で開いた確認は待たない() {
    // キーの割当・コマンドの直接の実行のどちらでも
    for by_key in [true, false] {
        let mut h = Harness::new();
        h.text("x");
        if by_key {
            h.keys("ctrl+q");
        } else {
            h.cmd("app.quit");
        }
        assert_eq!(confirm(&h), Some("unsaved"));
        h.text("d");
        assert_eq!(h.quit_code(), Some(0));
    }
    // 既定が安全側でない確認の `Enter` もすぐに受ける
    let mut h = Harness::new().with_file("/w/a.txt", b"a\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.keys("ctrl+w enter");
    h.run_jobs();
    assert_eq!(h.fs_read("/w/a.txt").unwrap(), b"xa\n");
}

#[test]
fn 明示のコマンドでも_結果を待って開いた確認は待つ() {
    let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.fs.add_file("/w/a.txt", b"changed\n");
    // 保存の競合 ([O] 上書き)
    h.keys("ctrl+s");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    h.text("o");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    assert_eq!(h.fs_read("/w/a.txt").unwrap(), b"changed\n");
    h.answer_key("o");
    h.run_jobs();
    assert_eq!(h.fs_read("/w/a.txt").unwrap(), b"xabc\n");
}

#[test]
fn 待ちの間の_enter_は安全側の既定だけ受ける() {
    // 既定が「無視」: 受ける
    let mut h = external_modified();
    h.keys("enter");
    assert_eq!(confirm(&h), None);
    assert_eq!(h.doc_text(), "xabc\n");

    // 既定が「保存」: 受けない。手を止めれば受ける
    let mut h = second_unsaved();
    h.keys("enter");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("unsaved"));
    assert_eq!(h.quit_code(), None, "終了しない");
    h.advance_ms(WAIT);
    h.keys("enter");
    h.run_jobs();
    assert_eq!(h.quit_code(), Some(0));

    // 既定が「別名で保存」(名前の入力が開く): 受けない
    let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.fs.add_file("/w/a.txt", b"changed\n");
    h.keys("ctrl+s");
    h.run_jobs();
    h.keys("enter");
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
}

#[test]
fn 待ちの間も_移動の直後の_enter_と_esc_は受ける() {
    // `Tab` → `Enter` で「破棄」を選ぶ (打ち続けていても残る道)。開いてから 300 ms の間の移動は数えない
    let mut h = second_unsaved();
    h.advance_ms(WAIT - 1);
    h.keys("tab enter");
    assert_eq!(confirm(&h), Some("unsaved"), "カーソル移動と改行のつもり");
    h.advance_ms(1);
    h.keys("enter");
    assert_eq!(confirm(&h), Some("unsaved"));
    h.keys("tab shift+tab enter");
    assert_eq!(h.quit_code(), Some(0), "手を止めずに選べる");

    // 移動の後に文字を挟んだ `Enter` (字下げした行の改行) は受けない
    let mut h = second_unsaved();
    h.advance_ms(WAIT);
    h.keys("tab");
    h.text("z");
    h.keys("enter");
    assert_eq!(confirm(&h), Some("unsaved"));
    assert_eq!(h.quit_code(), None);

    // `Esc` はいつでも受ける (終了をやめる)
    let mut h = second_unsaved();
    h.keys("esc");
    assert_eq!(confirm(&h), None);
    assert_eq!(h.quit_code(), None);

    // 空白は何も選ばない
    let mut h = second_unsaved();
    h.text(" ");
    assert_eq!(confirm(&h), Some("unsaved"));
}

#[test]
fn 別の確認に置き換わったら新しい確認で決め直す() {
    // 非同期 → 利用者の操作: 1 つ目の答えの続きで開く未保存の確認は待たない (前の待ちを引き継がない)
    let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.fs.remove(&"/w/a.txt".into());
    h.focus(true);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("external_deleted"));
    h.advance_ms(WAIT);
    h.text("c");
    assert_eq!(confirm(&h), Some("unsaved_close"));
    h.text("d");
    assert_eq!(confirm(&h), None, "すぐに受ける");

    // 利用者の操作 → 非同期: 保存を待つ確認 (2 回目の `app.quit`) が、保存の結果の確認に置き換わると待つ
    let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    h.fs.add_file("/w/a.txt", b"changed\n");
    h.keys("ctrl+s ctrl+q ctrl+q");
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.advance_ms(10 * WAIT);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    h.text("o");
    assert_eq!(confirm(&h), Some("save.conflict_changed"));
    h.answer_key("o");
    assert_eq!(confirm(&h), None);
}

#[test]
fn 期限で開いた保存中の終了の確認は待ち_2_回目の_app_quit_で開いたものは待たない() {
    let saving = || {
        let mut h = Harness::new().with_file("/w/a.txt", b"abc\n");
        h.open("/w/a.txt");
        h.run_jobs();
        h.text("x");
        h.keys("ctrl+s ctrl+q");
        h
    };
    let mut h = saving();
    h.advance_ms(5_000);
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.text("q");
    assert_eq!(confirm(&h), Some("quit_saving"), "中止して終了に当たらない");
    h.keys("enter");
    assert_eq!(confirm(&h), None, "「待つ」は安全側");

    let mut h = saving();
    h.keys("ctrl+q");
    assert_eq!(confirm(&h), Some("quit_saving"));
    h.text("q");
    assert_eq!(confirm(&h), None);
}

// 保留した終了は、ほかのオーバーレイを閉じた打鍵の処理の後に進む。その打鍵に直接応えた確認ではないので待つ (CFW-1)
#[test]
fn 保留していた終了の続きで開いた確認は待つ() {
    let mut h = Harness::new()
        .with_file("/w/a.txt", b"aaa\n")
        .with_file("/w/b.txt", b"bbb\n");
    for p in ["/w/a.txt", "/w/b.txt"] {
        h.open(p);
        h.run_jobs();
        h.text("x");
    }
    // 保存を待って終了する間に、名前を付けて保存の入力を開く → 保存が済んでも終了は保留される
    h.keys("ctrl+s ctrl+q");
    h.cmd("file.save_as");
    assert_eq!(h.overlay(), "prompt");
    h.run_jobs();
    assert_eq!(h.overlay(), "prompt", "終了は入力を待つ");
    // 入力を確定すると (保存先は今の文書のまま・未編集なので何も書かない)、残りの文書の確認へ進む
    h.keys("enter");
    h.run_jobs();
    assert_eq!(confirm(&h), Some("unsaved"));
    h.text("d");
    assert_eq!(confirm(&h), Some("unsaved"));
    assert_eq!(h.quit_code(), None);
}

#[test]
fn 待ちは期限を増やさず_描き直しも要らない() {
    let mut h = external_modified();
    // スワップなどの期限が済んでから見る
    h.advance_ms(60_000);
    h.run_jobs();
    h.keys("esc");
    h.focus(false);
    h.focus(true);
    h.run_jobs();
    assert_eq!(confirm(&h), Some("external_modified"));
    let _ = h.frame();
    assert_eq!(h.editor.next_deadline(), None, "待ちのために起きない");
    h.advance_ms(WAIT);
    assert!(!h.editor.needs_render(), "明けても描き直さない");
    assert_eq!(h.editor.next_deadline(), None);
}

/// 起動時の走査の結果が遅れて届き、打っている途中に置換途中の痕跡の提案が開いた状態。
fn leftover(files: &[&str]) -> Harness {
    let mut h = Harness::new();
    h.fs.add_inflight(InflightRecord {
        target: FsPath::from("/w/a.txt"),
        pid: 100,
        started_at: Some(FileTime { secs: 10, nanos: 0 }),
        method: SaveMethod::Atomic,
        tmp: Some(FsPath::from("/w/a.txt.eve-tmp-1")),
        backup: Some(FsPath::from("/w/a.txt.eve-bak-1")),
        backup_recorded: false,
        backup_complete: false,
        flag: FsPath::from("/s/inflight/1.toml"),
        malformed: false,
    });
    for f in files {
        h.fs.add_file(f, f.as_bytes());
    }
    h.text("x");
    h.run_jobs();
    h.advance_ms(0);
    h
}

// 保存しようとした内容 (一時ファイル) と置換前の内容 (退避名) は、打っていた文字でも改行でも消えない
// verifies: FR-118
#[test]
fn 痕跡の提案に_打っていた文字と改行が当たらない() {
    const T: &str = "/w/a.txt";
    const TMP: &str = "/w/a.txt.eve-tmp-1";
    const BAK: &str = "/w/a.txt.eve-bak-1";
    for (files, name) in [
        (&[TMP][..], "leftover_tmp"),
        (&[T, BAK], "leftover_stale"),
        (&[BAK], "leftover_bak"),
        (&[BAK, TMP], "leftover_both"),
    ] {
        for key in [
            "b", "d", "o", "r", "
", "right
",
        ] {
            let mut h = leftover(files);
            assert_eq!(confirm(&h), Some(name));
            match key {
                "
" => h.keys("enter"),
                "right
" => h.keys("right enter"),
                _ => h.text(key),
            }
            h.run_jobs();
            for f in files {
                assert!(h.fs.exists(f), "{name} {key:?}: {f} が残る");
            }
            assert_eq!(
                h.fs.exists(T),
                files.contains(&T),
                "{name} {key:?}: 戻さない"
            );
            assert_eq!(h.doc_text(), "x", "{name} {key:?}: 別の文書を開かない");
        }
    }
    // 削除だけの提案の既定は「キャンセル」: 待ちが明けた後の `Enter` でも消さない (04 §8.3)
    let mut h = leftover(&[T, BAK]);
    h.settle_confirm();
    h.keys("enter");
    h.run_jobs();
    assert_eq!(confirm(&h), None);
    assert!(h.fs.exists(BAK));
    let mut h = leftover(&[T, BAK]);
    h.answer_key("d");
    h.run_jobs();
    assert!(!h.fs.exists(BAK), "見て選べば消す");
}

// verifies: FR-118
#[test]
fn スワップの復旧の提案に_打っていた文字と改行が当たらない() {
    for key in ["a", "d", "enter"] {
        let mut h = Harness::new();
        let dir = "/s/swap/1";
        let entry = SwapEntry {
            dir: FsPath::from(dir),
            path: None,
            untitled_name: Some("無題".to_owned()),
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
            text: "復旧
"
            .to_owned(),
            encoding: Encoding::Utf8,
            has_bom: false,
            default_eol: LineEnding::Lf,
            pua_escaped: false,
        };
        h.fs.add_swap_entry(entry, Some(body));
        h.run_jobs();
        h.advance_ms(0);
        assert_eq!(confirm(&h), Some("swap_recovery"));
        h.keys(key);
        h.run_jobs();
        assert_eq!(confirm(&h), Some("swap_recovery"), "{key}");
        assert_eq!(h.doc_text(), "", "{key}");
    }
}
