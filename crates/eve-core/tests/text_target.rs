//! 文字の行き先の表 (docs/02 §7.2、03 §8.3.1、04 §6.6・§8.3.1)。
//!
//! 文字が届く 4 つの経路 (`Text`・割当の無い文字の `Key`・`Paste`・`ClipboardContent`) と、入力の状態の組ごとに、
//! 届いた文字がどこへ入るかを 1 つの表で固定する。行き先を決めるのは `editor/text_target.rs` の `text_target`。
//!
//! 行き先を変えるときは、仕様 (貼り付けは 04 §6.6) を先に直し、この表を改める。

use eve_testkit::Harness;
use eve_view::{BarFocus, Effect, InputFieldModel, OverlayModel, StatusKind};

/// 届く文字。`s` は未保存の確認のアクセラレータ (保存)。
const ROUTES: [(&str, Route); 9] = [
    ("Text 1 文字", Route::Text("s")),
    ("Text 2 文字", Route::Text("st")),
    ("Key s", Route::Key("s")),
    ("Key shift+s", Route::Key("shift+s")),
    ("Key alt+s", Route::Key("alt+s")),
    ("Paste 1 文字", Route::Paste("s")),
    ("Paste 2 行", Route::Paste("s\nt")),
    ("ClipboardContent 2 行", Route::Clipboard(Some("s\nt"))),
    ("ClipboardContent 読めない", Route::Clipboard(None)),
];

#[derive(Clone, Copy)]
enum Route {
    Text(&'static str),
    /// 設定の表記 (07 §7.2)。
    Key(&'static str),
    Paste(&'static str),
    Clipboard(Option<&'static str>),
}

/// `ROUTES` の順の、届いて変わったもの (本文・面 (オーバーレイ・確認)・保留・欄) と出たメッセージのキー。無ければ `-`。
/// 本文の改行は `/`。
type Row = [&'static str; ROUTES.len()];

/// 本文へ入る。`Key` は修飾の無いものだけ。
const BODY: Row = [
    "本文=xsa/b/",
    "本文=xsta/b/",
    "本文=xsa/b/",
    "-",
    "-",
    "本文=xsa/b/",
    "本文=xs/ta/b/",
    "本文=xs/ta/b/",
    "本文=xxa/b/ msg.clipboard.fallback",
];

/// 各カーソルへ入る。貼り付けの 2 行は 1 行ずつ分ける (03 §4.5.3 の MCUR-10)。
const BODY_MULTI: Row = [
    "本文=xsa/bs/",
    "本文=xsta/bst/",
    "本文=xsa/bs/",
    "-",
    "-",
    "本文=xsa/bs/",
    "本文=xsa/bt/",
    "本文=xsa/bt/",
    "本文=xxa/bx/ msg.clipboard.fallback",
];

/// 本文へは入らない。どの経路も理由を知らせる (04 §6.6)。
const BODY_READ_ONLY: Row = [
    "msg.edit.read_only",
    "msg.edit.read_only",
    "msg.edit.read_only",
    "-",
    "-",
    "msg.edit.read_only",
    "msg.edit.read_only",
    "msg.edit.read_only",
    "msg.edit.read_only",
];

/// 読込中 (`file.reload`) も同じ。
const BODY_LOADING: Row = [
    "msg.edit.read_only_loading",
    "msg.edit.read_only_loading",
    "msg.edit.read_only_loading",
    "-",
    "-",
    "msg.edit.read_only_loading",
    "msg.edit.read_only_loading",
    "msg.edit.read_only_loading",
    "msg.edit.read_only_loading",
];

/// 保留の続き (`ctrl+k s` = 名前を付けて保存) が文字の行き先より先 (02 §7.2 の K1 / K2)。`Paste` は保留を破棄して入る。
const CHORD: Row = [
    "面=prompt 保留=false 欄=/w/a.txt",
    "面=prompt 保留=false 欄=/w/a.txt",
    "面=prompt 保留=false 欄=/w/a.txt",
    "保留=false",
    "保留=false",
    "本文=xsa/b/ 保留=false",
    "本文=xs/ta/b/ 保留=false",
    "本文=xs/ta/b/",
    "本文=xxa/b/ msg.clipboard.fallback",
];

/// 1 文字だけがアクセラレータ (`s` = 保存) になり (02 §7.2 の K1)、貼り付けは本文へも入れずに捨てて知らせる (04 §6.6)。
const DIALOG: Row = [
    "面=",
    "-",
    "面=",
    "面=",
    "-",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
];

/// 待ちの間はアクセラレータも捨てる (04 §8.3.1 の CFW-3)。
const DIALOG_WAITING: Row = [
    "-",
    "-",
    "-",
    "-",
    "-",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
];

/// 入力欄へ入る。貼り付けは最初の行だけで、捨てた行があれば知らせる (04 §6.6)。
const FIELD: Row = [
    "欄=s",
    "欄=st",
    "欄=s",
    "-",
    "-",
    "欄=s",
    "欄=s info.paste.first_line_only",
    "欄=s info.paste.first_line_only",
    "欄=x msg.clipboard.fallback",
];

/// オーバーレイか検索バーにフォーカスがあるが、入力欄が無い。`Text` と `Key` は捨て、貼り付けは本文へ入れずに捨てて知らせる
/// (04 §6.6 の「行き先の無いペースト」)。
const NO_FIELD: Row = [
    "-",
    "-",
    "-",
    "-",
    "-",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
    "info.paste.discarded",
];

/// `FIELD` と同じで、検索欄へ入る。
const SEARCH_FIELD: Row = [
    "検索欄=s",
    "検索欄=st",
    "検索欄=s",
    "-",
    "-",
    "検索欄=s",
    "検索欄=s info.paste.first_line_only",
    "検索欄=s info.paste.first_line_only",
    "検索欄=x msg.clipboard.fallback",
];

/// `FIELD` と同じで、置換欄へ入る。
const REPLACE_FIELD: Row = [
    "置換欄=s",
    "置換欄=st",
    "置換欄=s",
    "-",
    "-",
    "置換欄=s",
    "置換欄=s info.paste.first_line_only",
    "置換欄=s info.paste.first_line_only",
    "置換欄=x msg.clipboard.fallback",
];

/// `start` の状態から、届く前の状態にする操作。
type Enter = fn(&mut Harness);

/// 届く前の状態と、期待する行。`start` の状態 (`/w/a.txt` の先頭に `x` を足して dirty・カーソルは `x` の後) から、それぞれの
/// 操作で作る。
const STATES: [(&str, Enter, Row); 19] = [
    ("編集面", |_| {}, BODY),
    (
        "編集面 (複数カーソル)",
        |h| {
            h.cmd("select.add_cursor_below");
        },
        BODY_MULTI,
    ),
    (
        "編集面 (読み取り専用)",
        |h| {
            h.cmd("file.toggle_read_only");
        },
        BODY_READ_ONLY,
    ),
    (
        "編集面 (読込中)",
        |h| {
            h.cmd("file.save");
            h.run_jobs();
            h.cmd("file.reload");
        },
        BODY_LOADING,
    ),
    (
        "編集面 (チョードの保留中)",
        |h| {
            h.keys("ctrl+k");
        },
        CHORD,
    ),
    (
        "確認 (操作に応えて開いた)",
        |h| {
            h.keys("ctrl+q");
            assert_eq!(h.editor.state().confirm_name(), Some("unsaved"));
        },
        DIALOG,
    ),
    (
        "確認 (非同期に開いた。待ちの間)",
        |h| {
            async_confirm(h);
        },
        DIALOG_WAITING,
    ),
    (
        "確認 (非同期に開いた。待ちの後)",
        |h| {
            async_confirm(h);
            h.settle_confirm();
        },
        DIALOG,
    ),
    (
        "プロンプト",
        |h| {
            h.keys("ctrl+g");
            assert_eq!(h.overlay(), "prompt");
        },
        FIELD,
    ),
    (
        "パレット",
        |h| {
            h.cmd("ui.palette_open");
            assert_eq!(h.overlay(), "palette");
        },
        FIELD,
    ),
    (
        "バッファ一覧",
        |h| {
            h.cmd("buffer.list");
            assert_eq!(h.overlay(), "buffer_list");
        },
        FIELD,
    ),
    (
        "設定の一覧",
        |h| {
            h.cmd("config.show");
            assert_eq!(h.overlay(), "config_show");
        },
        FIELD,
    ),
    (
        "ファインダ",
        |h| {
            h.keys("ctrl+o");
            h.run_jobs();
            assert_eq!(h.overlay(), "finder");
        },
        FIELD,
    ),
    (
        "横断検索",
        |h| {
            h.keys("ctrl+shift+f");
            assert_eq!(h.overlay(), "workspace_search");
        },
        FIELD,
    ),
    (
        "ヘルプ",
        |h| {
            h.cmd("help.open");
            assert_eq!(h.overlay(), "help");
        },
        NO_FIELD,
    ),
    (
        "検索バー (検索欄)",
        |h| {
            h.keys("ctrl+f");
            assert_eq!(bar_focus(h), Some(BarFocus::Search));
        },
        SEARCH_FIELD,
    ),
    (
        "検索バー (置換欄)",
        |h| {
            h.keys("ctrl+r tab");
            assert_eq!(bar_focus(h), Some(BarFocus::Replace));
        },
        REPLACE_FIELD,
    ),
    (
        "検索バー (ボタン)",
        |h| {
            h.keys("ctrl+r tab tab");
            assert_eq!(bar_focus(h), Some(BarFocus::Button));
        },
        NO_FIELD,
    ),
    (
        "検索バーの上のパレット",
        |h| {
            h.keys("ctrl+f");
            h.cmd("ui.palette_open");
            assert_eq!(h.overlay(), "palette");
        },
        FIELD,
    ),
];

/// 終了の連鎖で 1 つ目の文書を保存し、その結果で 2 つ目の未保存の確認が開いた状態 (利用者の操作の外で開く。04 §8.3.1)。
fn async_confirm(h: &mut Harness) {
    h.open("/w/b.txt");
    h.run_jobs();
    h.text("x");
    h.keys("ctrl+q");
    h.text("s");
    h.run_jobs();
    assert_eq!(h.editor.state().confirm_name(), Some("unsaved"));
}

fn start() -> Harness {
    let mut h = Harness::new()
        .with_file("/w/a.txt", b"a\nb\n")
        .with_file("/w/b.txt", b"c\n");
    h.open("/w/a.txt");
    h.run_jobs();
    h.text("x");
    // 内部レジスタ (クリップボードを読めないときに使う) に `x` を入れる。カーソルは `x` の後に戻る
    h.keys("shift+left ctrl+c right");
    h
}

fn bar_focus(h: &mut Harness) -> Option<BarFocus> {
    h.frame().search.map(|b| b.focus)
}

fn cells(f: &InputFieldModel) -> String {
    f.cells.iter().map(|s| s.text.as_str()).collect()
}

/// 見える所の全部: 表示中の文書の本文・チョードの保留の有無・オーバーレイと確認の名前・入力欄の文字列。
fn look(h: &mut Harness) -> Vec<String> {
    let overlay = match h.editor.state().confirm_name() {
        Some(n) => format!("確認:{n}"),
        None => h.overlay().to_owned(),
    };
    let f = h.frame();
    let mut fields = vec![];
    for o in &f.overlays {
        match o {
            OverlayModel::Prompt { input, .. } | OverlayModel::List { input, .. } => {
                fields.push(format!("欄={}", cells(input)));
            }
            _ => {}
        }
    }
    if let Some(b) = &f.search {
        fields.push(format!("検索欄={}", cells(&b.input)));
        if let Some(r) = &b.replace {
            fields.push(format!("置換欄={}", cells(&r.input)));
        }
    }
    let pending = f.status.items.iter().any(|i| i.kind == StatusKind::Chord);
    let mut out = vec![
        format!("本文={}", h.doc_text().replace('\n', "/")),
        format!("面={overlay}"),
        format!("保留={pending}"),
    ];
    out.extend(fields);
    out
}

/// 状態 `enter` に、経路 `route` で文字が届いたときに変わったもの (変わらなければ `-`) と、出たメッセージ。
fn outcome(enter: Enter, route: Route) -> String {
    let mut h = start();
    // 貼り付けの応答は、状態に入る前に要求しておく (確認・ヘルプの間は要求できない)
    h.cmd("edit.paste");
    let token = h
        .effects()
        .iter()
        .rev()
        .find_map(|e| match e {
            Effect::RequestClipboard { token, .. } => Some(*token),
            _ => None,
        })
        .expect("編集できる文書の `edit.paste` は読み取りを要求する");
    enter(&mut h);
    let before = look(&mut h);
    h.clear_log();
    match route {
        Route::Text(s) => h.text(s),
        Route::Key(k) => h.keys(k),
        Route::Paste(s) => h.paste(s),
        Route::Clipboard(s) => h.clipboard_content(token, s),
    }
    let after = look(&mut h);
    let mut out: Vec<String> = after.into_iter().filter(|s| !before.contains(s)).collect();
    out.extend(h.messages());
    if out.is_empty() {
        "-".to_owned()
    } else {
        out.join(" ")
    }
}

#[test]
fn 経路と状態の組ごとの文字の行き先() {
    let mut wrong = String::new();
    for (state, enter, want) in &STATES {
        for ((route, r), want) in ROUTES.iter().zip(want) {
            let got = outcome(*enter, *r);
            if got != *want {
                wrong.push_str(&format!("{state} / {route}: {got:?} (期待 {want:?})\n"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}
