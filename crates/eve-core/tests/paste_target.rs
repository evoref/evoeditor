//! 入力欄への貼り付けの最初の行と、行き先の無い貼り付け (docs/04 §6.6、Issue #726)。
//!
//! 経路と状態の組の全体は `text_target.rs` の表。ここでは、改行の形・知らせの有無と優先を確かめる。

use eve_core::Args;
use eve_testkit::Harness;
use eve_testkit::helpers::cell_text;
use eve_view::{ClipboardToken, Effect, MessageLevel, OverlayModel};

const FIRST_LINE: &str = "info.paste.first_line_only";
const DISCARDED: &str = "info.paste.discarded";

/// `x` を打った無題の文書 (dirty)。
fn start() -> Harness {
    let mut h = Harness::new();
    h.text("x");
    h
}

/// `edit.paste` を実行し、要求の token を返す。
fn request(h: &mut Harness) -> ClipboardToken {
    h.cmd("edit.paste");
    h.effects()
        .iter()
        .rev()
        .find_map(|e| match e {
            Effect::RequestClipboard { token, .. } => Some(*token),
            _ => None,
        })
        .expect("`edit.paste` は読み取りを要求する")
}

/// パレットの入力欄の文字列。
fn field(h: &mut Harness) -> String {
    match h.frame().overlays.first() {
        Some(OverlayModel::List { input, .. }) => {
            input.cells.iter().map(|s| s.text.as_str()).collect()
        }
        o => panic!("パレットが無い: {o:?}"),
    }
}

/// 表示中のメッセージの (レベル, 本文) と未読の件数。
fn shown(h: &mut Harness) -> (Option<(MessageLevel, String)>, u16) {
    let m = h.frame().messages;
    (m.current.map(|c| (c.level, cell_text(&c.text))), m.unread)
}

/// 届いた文字列と、欄に入る文字列・知らせの有無。
const FIELD_CASES: [(&str, &str, bool); 14] = [
    ("", "", false),
    ("ab", "ab", false),
    // 末尾の改行だけを捨てた: 知らせない
    ("ab\n", "ab", false),
    ("ab\r\n", "ab", false),
    ("ab\r", "ab", false),
    ("ab\n\r\n\r", "ab", false),
    ("ab\ncd", "ab", true),
    ("ab\r\ncd\r\n", "ab", true),
    ("ab\rcd", "ab", true),
    ("ab\n\ncd", "ab", true),
    // 空白も文字として数える
    ("ab\n ", "ab", true),
    // 先頭の改行: 最初の行は空
    ("\n", "", false),
    ("\nab", "", true),
    ("\r\nab\n", "", true),
];

#[test]
fn 入力欄への貼り付けは最初の改行の手前までで_捨てた文字があれば知らせる() {
    for (arrived, want, notice) in FIELD_CASES {
        for terminal in [true, false] {
            let mut h = start();
            h.cmd("ui.palette_open");
            let token = request(&mut h);
            h.clear_log();
            if terminal {
                h.paste(arrived);
            } else {
                h.clipboard_content(token, Some(arrived));
            }
            assert_eq!(field(&mut h), want, "{arrived:?} 端末={terminal}");
            let want = if notice { vec![FIRST_LINE] } else { vec![] };
            assert_eq!(h.messages(), want, "{arrived:?} 端末={terminal}");
            assert_eq!(h.doc_text(), "x", "{arrived:?} 端末={terminal}");
        }
    }
}

#[test]
fn 最初の行が空の貼り付けは欄を変えず_欄内全選択も解かない() {
    for arrived in ["", "\n", "\nnew"] {
        let mut h = start();
        h.cmd("ui.palette_open");
        h.text("old");
        h.keys("ctrl+a");
        h.paste(arrived);
        assert_eq!(field(&mut h), "old", "{arrived:?}");
        h.text("z");
        assert_eq!(field(&mut h), "z", "{arrived:?}: 全選択のまま");
    }
}

#[test]
fn 読めない応答は内部レジスタの最初の行を欄に入れ_読み取りの失敗を先に知らせる() {
    let mut h = Harness::new();
    h.text("ab\ncd");
    h.keys("ctrl+a ctrl+c");
    h.cmd("ui.palette_open");
    let token = request(&mut h);
    h.clear_log();
    h.clipboard_content(token, None);
    assert_eq!(field(&mut h), "ab");
    assert_eq!(h.messages(), ["msg.clipboard.fallback", FIRST_LINE]);
}

/// 行き先の無い面を開く操作。
type Enter = fn(&mut Harness);

const NO_TARGET: [(&str, Enter); 4] = [
    ("確認", |h| {
        h.keys("ctrl+q");
        assert_eq!(h.editor.state().confirm_name(), Some("unsaved"));
    }),
    ("ヘルプ", |h| {
        h.cmd("help.open");
    }),
    ("メッセージ履歴", |h| {
        h.cmd("ui.message_history");
        assert_eq!(h.overlay(), "help");
    }),
    ("検索バーのボタン", |h| h.keys("ctrl+r tab tab")),
];

#[test]
fn 行き先の無い貼り付けは捨てて_貼り付けごとに_1_回知らせる() {
    for (name, enter) in NO_TARGET {
        let mut h = start();
        let token = request(&mut h);
        enter(&mut h);
        h.clear_log();
        h.paste("a\nb");
        assert_eq!(h.messages(), [DISCARDED], "{name}");
        h.paste("");
        assert_eq!(h.messages(), [DISCARDED], "{name}: 空は知らせない");
        h.clipboard_content(token, Some("a\nb"));
        assert_eq!(h.messages(), [DISCARDED, DISCARDED], "{name}");
        // 同じ応答は 1 度だけ。閉じた後にも入らない
        h.clipboard_content(token, Some("a\nb"));
        h.keys("esc");
        h.clipboard_content(token, Some("a\nb"));
        assert_eq!(h.messages(), [DISCARDED, DISCARDED], "{name}");
        assert_eq!(h.doc_text(), "x", "{name}");
        assert_eq!(h.overlay(), "", "{name}");
        h.text("y");
        assert_eq!(h.doc_text(), "xy", "{name}: 閉じれば打てる");
    }
}

#[test]
fn 捨てた貼り付けでは_読み取りの失敗の知らせを使わない() {
    // 内部レジスタが空: 捨てたものが無い
    let mut h = start();
    let token = request(&mut h);
    h.cmd("help.open");
    h.clear_log();
    h.clipboard_content(token, None);
    assert_eq!(h.messages(), Vec::<String>::new());
    h.keys("esc shift+left ctrl+c right");
    let token = request(&mut h);
    h.cmd("help.open");
    h.clear_log();
    h.clipboard_content(token, None);
    assert_eq!(h.messages(), [DISCARDED]);
    h.keys("esc");
    let token = request(&mut h);
    h.clear_log();
    h.clipboard_content(token, None);
    assert_eq!(
        h.messages(),
        ["msg.clipboard.fallback"],
        "次の貼り付けで知らせる"
    );
    assert_eq!(h.doc_text(), "xx");
}

#[test]
fn 捨てた知らせは表示中のエラーと警告を置き換えない() {
    for level in [MessageLevel::Error, MessageLevel::Warn] {
        for (name, enter, key) in [
            ("確認", NO_TARGET[0].1, DISCARDED),
            ("検索バーのボタン", NO_TARGET[3].1, DISCARDED),
            (
                "入力欄",
                (|h| {
                    h.keys("ctrl+g");
                }) as Enter,
                FIRST_LINE,
            ),
        ] {
            for terminal in [true, false] {
                let mut h = start();
                let token = request(&mut h);
                enter(&mut h);
                h.editor
                    .state_mut()
                    .show_message(level, "info.undo.history_trimmed", &[]);
                let before = shown(&mut h);
                let confirm = h.editor.state().confirm_name();
                let overlays = h.frame().overlays;
                h.clear_log();
                if terminal {
                    h.paste("1\n2");
                } else {
                    h.clipboard_content(token, Some("1\n2"));
                }
                let after = shown(&mut h);
                let at = format!("{name} {level:?} 端末={terminal}");
                assert_eq!(after.0, before.0, "{at}: 置き換えない");
                assert_eq!(after.1, before.1 + 1, "{at}: 未読に数える");
                assert!(!h.messages().iter().any(|k| k == key), "{at}: 表示しない");
                if confirm.is_some() {
                    assert_eq!(h.frame().overlays, overlays, "{at}: 確認は変わらない");
                }
                // 履歴では読める
                let text = h.editor.state().catalog().render(key, &[], &|_| None);
                h.keys("esc");
                h.keys("esc");
                h.cmd_with("ui.message_history", Args::new());
                let f = h.frame();
                let Some(OverlayModel::Help { lines, .. }) = f.overlays.first() else {
                    panic!("{at}: 履歴が開かない");
                };
                assert!(
                    lines.iter().any(|l| cell_text(&l.text).contains(&text)),
                    "{at}: 履歴に残る"
                );
            }
        }
    }
}

#[test]
fn 本文への貼り付けは表示中のエラーを消す() {
    let mut h = start();
    h.editor
        .state_mut()
        .show_message(MessageLevel::Error, "info.undo.history_trimmed", &[]);
    h.paste("1\n2");
    assert_eq!(shown(&mut h).0, None);
    assert_eq!(h.doc_text(), "x1\n2");
}
