//! 検索バー (docs/04 §8.4、01 FR-401〜404): 開閉・入力による検索・確定・大小の切替・強調。

use eve_testkit::Harness;
use eve_testkit::helpers::cell_text;
use eve_view::{Answer, CaseMode, FocusTarget, Frame, Query, StyleMods};

fn bar(h: &mut Harness) -> eve_view::SearchBarModel {
    h.frame().search.expect("検索バーが開いている")
}

/// 描かれた行の中で、`mods` を持つセルの文字列。
fn marked(f: &Frame, mods: StyleMods) -> String {
    let mut out = String::new();
    for row in &f.panes[0].rows {
        for sp in &row.spans {
            if sp.style.mods.contains(mods) {
                out.push_str(&sp.text);
            }
        }
        out.push('|');
    }
    out
}

#[test]
fn ctrl_f_で開き_編集面が_1_行縮み_esc_で戻る() {
    let mut h = Harness::new().with_size(40, 10);
    let rows = h.frame().size.rows;
    assert!(h.frame().search.is_none());
    h.keys("ctrl+f");
    let f = h.frame();
    assert!(f.search.is_some());
    assert_eq!(f.size.rows, rows - 1);
    assert_eq!(f.focus, FocusTarget::SearchBar);
    assert!(f.primary_cursor.is_none(), "カーソルは検索バーにある");
    assert_eq!(cell_text(&f.search.unwrap().label), "検索:");
    h.keys("esc");
    let f = h.frame();
    assert!(f.search.is_none());
    assert_eq!(f.size.rows, rows);
    assert!(matches!(f.focus, FocusTarget::Pane(_)));
}

/// `Query::Windows` の focus。
fn window_focus(h: &Harness) -> FocusTarget {
    let Ok(Answer::Windows(ws)) = h.query(&Query::Windows) else {
        panic!("Window の一覧");
    };
    ws[0].focus
}

// Issue #717: 問い合わせの focus は Frame.focus と同じ (オーバーレイ > 検索バー > ペイン)
// spec: 02 §8.2, 02 §10.1
#[test]
fn 問い合わせの_focus_は_frame_の_focus_と同じ() {
    let mut h = Harness::new().with_size(40, 10);
    let pane = h.frame().focus;
    assert!(matches!(pane, FocusTarget::Pane(_)), "{pane:?}");
    assert_eq!(window_focus(&h), pane);
    h.keys("ctrl+f");
    assert_eq!(h.frame().focus, FocusTarget::SearchBar);
    assert_eq!(window_focus(&h), FocusTarget::SearchBar);
    // 検索バーを開いたままパレットを重ねると、オーバーレイが先
    h.keys("f1");
    assert_eq!(h.frame().focus, FocusTarget::Overlay(0));
    assert_eq!(window_focus(&h), FocusTarget::Overlay(0));
    h.keys("esc");
    assert_eq!(window_focus(&h), h.frame().focus);
    h.keys("esc");
    assert_eq!(h.frame().focus, pane);
    assert_eq!(window_focus(&h), pane);
}

// verifies: AC-FR-401-1
#[test]
fn 入力すると件数が出て_現在の一致は強調するだけで_選択しない() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar foo");
    h.keys("ctrl+home");
    let before = h.selection_range();
    h.keys("ctrl+f");
    h.text("foo");
    h.run_jobs();
    assert_eq!(h.selection_range(), before, "入力では選択しない");
    let f = h.frame();
    let b = f.search.clone().unwrap();
    assert_eq!(
        cell_text(
            &b.input
                .cells
                .iter()
                .fold(eve_view::CellText::default(), |mut a, s| {
                    a.spans.push(s.clone());
                    a
                })
        ),
        "foo"
    );
    assert_eq!(cell_text(&b.count_text.unwrap()), "1/2");
    // 一致は下線、現在の一致は下線 + 太字 (色の段。無色の段は反転 + 下線、07 §8.2)
    assert_eq!(
        marked(&f, StyleMods::UNDERLINE)
            .trim_end_matches('|')
            .split('|')
            .next()
            .unwrap(),
        "foofoo"
    );
    let cur = marked(&f, StyleMods::UNDERLINE | StyleMods::BOLD);
    assert!(cur.starts_with("foo"), "{cur}");
}

// verifies: AC-FR-401-2
#[test]
fn enter_で現在の一致を選択し_次の_enter_で次へ_esc_で選択は残る() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar foo");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.text("foo");
    h.run_jobs();
    h.keys("enter");
    assert_eq!(
        h.selection_range(),
        (0, 3),
        "最初の Enter は強調中の一致を確定する"
    );
    h.keys("enter");
    assert_eq!(h.selection_range(), (8, 11));
    h.keys("up");
    assert_eq!(h.selection_range(), (0, 3));
    h.keys("f3");
    assert_eq!(h.selection_range(), (8, 11));
    h.keys("esc");
    assert_eq!(h.selection_range(), (8, 11), "確定した選択は残る");
}

#[test]
fn esc_で閉じると未確定の一致は選択に残らない() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar foo");
    h.keys("ctrl+home");
    let before = h.selection_range();
    h.keys("ctrl+f");
    h.text("bar");
    h.run_jobs();
    h.keys("esc");
    assert_eq!(h.selection_range(), before);
}

// verifies: AC-FR-402-4
#[test]
fn alt_c_で大小の区別が巡回し_再検索する() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("Foo foo");
    h.keys("ctrl+home ctrl+f");
    h.text("foo");
    h.run_jobs();
    let b = bar(&mut h);
    assert_eq!((b.case, b.case_on), (CaseMode::Smart, false));
    assert_eq!(cell_text(&b.count_text.unwrap()), "1/2");
    h.keys("alt+c");
    h.run_jobs();
    let b = bar(&mut h);
    assert_eq!((b.case, b.case_on), (CaseMode::Sensitive, true));
    assert_eq!(cell_text(&b.count_text.unwrap()), "1/1");
    h.keys("alt+c");
    assert_eq!(bar(&mut h).case, CaseMode::Insensitive);
    h.keys("alt+c");
    assert_eq!(bar(&mut h).case, CaseMode::Smart);
}

#[test]
fn smart_で検索語に大文字があれば_区別を示す() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("Foo foo");
    h.keys("ctrl+f");
    h.text("Foo");
    assert!(bar(&mut h).case_on);
}

// verifies: AC-FR-401-3
#[test]
fn 一致が無ければ_0_件で_欄を消すと件数も消える() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("abc");
    h.keys("ctrl+f");
    h.text("zzz");
    h.run_jobs();
    assert_eq!(cell_text(&bar(&mut h).count_text.unwrap()), "0 件");
    h.keys("backspace backspace backspace");
    assert!(bar(&mut h).count_text.is_none());
}

#[test]
fn 日本語を入力して検索できる() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("日本語の文書、日本");
    h.keys("ctrl+home ctrl+f");
    h.text("日本");
    h.run_jobs();
    assert_eq!(cell_text(&bar(&mut h).count_text.unwrap()), "1/2");
    h.keys("enter");
    assert_eq!(h.selection_range(), (0, 6));
}

#[test]
fn 検索バーが開いていても保存などのキーは効く() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("x");
    h.keys("ctrl+f");
    h.keys("ctrl+shift+s");
    assert_eq!(h.overlay(), "prompt", "名前を付けて保存の入力が開く");
}

#[test]
fn 検索を開いたまま編集面の行数に合わせて強調する範囲は可視行だけ() {
    let mut h = Harness::new().with_size(40, 6);
    let doc: String = (0..100).map(|i| format!("line{i} foo\n")).collect();
    h.paste(&doc);
    h.keys("ctrl+home ctrl+f");
    h.text("foo");
    h.run_jobs();
    let f = h.frame();
    let n = marked(&f, StyleMods::UNDERLINE)
        .split('|')
        .filter(|s| s.contains("foo"))
        .count();
    assert!(n <= f.size.rows as usize, "{n}");
    assert!(n >= 1);
}

fn paste_into_field(h: &mut Harness, content: &str) {
    h.keys("ctrl+v");
    let token = h
        .effects()
        .iter()
        .rev()
        .find_map(|e| match e {
            eve_view::Effect::RequestClipboard { token, .. } => Some(*token),
            _ => None,
        })
        .expect("RequestClipboard");
    h.clipboard_content(token, Some(content));
}

#[test]
fn クリップボードの最初の行を検索欄へ貼り付ける() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar");
    h.keys("ctrl+home ctrl+f");
    paste_into_field(&mut h, "bar\nignored");
    h.run_jobs();
    let b = bar(&mut h);
    assert_eq!(cell_text(&b.count_text.unwrap()), "1/1");
    assert_eq!(h.doc_text(), "foo bar", "文書には貼り付けない");
}

#[test]
fn プロンプトにも貼り付けられる() {
    let mut h = Harness::new().with_size(40, 10);
    h.cmd("file.open");
    paste_into_field(&mut h, "/w/x.txt");
    let f = h.frame();
    let eve_view::OverlayModel::Prompt { input, .. } = &f.overlays[0] else {
        panic!()
    };
    let s: String = input.cells.iter().map(|c| c.text.to_string()).collect();
    assert_eq!(s, "/w/x.txt");
}

// verifies: AC-FR-404-4
#[test]
fn 編集で結果が無効になっても_300_ms_待って自動で再検索する() {
    use eve_core::{Origin, Tick, Transaction};
    use eve_text::{ByteOff, ByteRange, ChangeSet, Edit};
    let mut h = Harness::new().with_size(40, 10);
    // 期限は再検索のものだけを見る (dirty な文書にはスワップの期限もある)
    h.editor.state_mut().set_config(eve_config::Config {
        swap_enabled: false,
        ..eve_config::Config::default()
    });
    h.text("ab");
    h.keys("ctrl+home ctrl+f");
    h.text("ab");
    h.run_jobs();
    assert_eq!(cell_text(&bar(&mut h).count_text.unwrap()), "1/1");
    // 検索バーを通さずに文書を変える
    let doc = h.doc_id();
    let cs = {
        let t = h.editor.state().document(doc).unwrap().text();
        ChangeSet::from_sorted_edits(
            t,
            [Edit {
                range: ByteRange::new(ByteOff(0), ByteOff(0)),
                insert: "ab ".into(),
            }],
        )
        .unwrap()
    };
    h.editor
        .state_mut()
        .apply_transaction(doc, Transaction::new(cs, Origin::User, Tick(0)))
        .unwrap();
    h.advance_ms(1);
    assert!(
        cell_text(&bar(&mut h).count_text.unwrap()).starts_with('約'),
        "約表示"
    );
    assert!(h.editor.next_deadline().is_some(), "期限を Host に知らせる");
    h.advance_ms(299);
    assert!(cell_text(&bar(&mut h).count_text.unwrap()).starts_with('約'));
    h.advance_ms(1);
    h.run_jobs();
    assert_eq!(cell_text(&bar(&mut h).count_text.unwrap()), "1/2");
    assert!(h.editor.next_deadline().is_none());
}

// verifies: AC-FR-404-2
#[test]
fn 一致が_100_万件を超えると件数は上限以上で打ち切る() {
    // 1,000,001 行の "a" (約 2 MB)。数えるのは 1,000,000 件まで (03 §12.2)
    let doc = "a\n".repeat(1_000_001);
    let mut h = Harness::new()
        .with_size(40, 10)
        .with_file("/big.txt", doc.as_bytes());
    h.open("/big.txt");
    h.run_jobs();
    h.keys("ctrl+f");
    h.text("a");
    h.run_jobs();
    let count = cell_text(&bar(&mut h).count_text.unwrap());
    assert!(
        count.contains("1000000") || count.contains("1,000,000"),
        "{count}"
    );
    assert!(count.contains('+') || count.contains("以上"), "{count}");
}

fn total(h: &mut Harness) -> String {
    h.run_jobs();
    cell_text(&bar(h).count_text.expect("件数がある"))
}

#[test]
fn alt_r_で正規表現に切り替わり_再検索する() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("a1 b22 c333");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.text(r"\d+");
    assert_eq!(total(&mut h), "0 件", "リテラルでは見つからない");
    assert!(!bar(&mut h).regex);
    h.keys("alt+r");
    assert!(bar(&mut h).regex);
    assert_eq!(total(&mut h), "1/3");
    h.keys("alt+r");
    assert!(!bar(&mut h).regex, "もう一度で戻る");
    assert_eq!(total(&mut h), "0 件");
    h.keys("ctrl+k");
    h.text("x");
    assert!(bar(&mut h).regex, "代替キー ctrl+k x");
}

#[test]
fn 正規表現の構文エラーは件数の代わりに理由を示し_検索しない() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("a(b(c");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text("(");
    let b = bar(&mut h);
    let e = cell_text(&b.error.expect("構文エラー"));
    assert!(e.starts_with("✖ 正規表現が不正: "), "{e}");
    assert_eq!(h.selection_range(), (0, 0), "一致へ移らない");
    // 直すと検索が始まる
    h.keys("backspace");
    h.text(r"\(");
    assert!(bar(&mut h).error.is_none());
    assert_eq!(total(&mut h), "1/2");
    // リテラルに戻せば '(' は普通の文字
    h.keys("backspace");
    h.keys("backspace");
    h.text("(");
    assert!(bar(&mut h).error.is_some());
    h.keys("alt+r");
    assert!(
        bar(&mut h).error.is_none(),
        "リテラルでは構文エラーにならない"
    );
    assert_eq!(total(&mut h), "1/2");
}

// v0.3 までは「改行を含むパターンは未対応」と示した。v0.4 の M24 の (4) で行をまたいで探す (03 §12.3.1)
// verifies: AC-FR-402-5
#[test]
fn 改行を含むパターンは行をまたいで探す() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("a\nb a\nb");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text(r"a\nb");
    assert_eq!(total(&mut h), "1/2");
    assert!(bar(&mut h).error.is_none());
}

// 行の終端を符号位置で書いた検索語 (`\x0A`) も、`\n` と同じく行の終端に一致する (03 §12.3.1。M24 の (1)〜(3) の間は未対応)
// verifies: AC-FR-402-7
#[test]
fn 行の終端を符号位置で書いたパターンも行をまたいで探し_否定のクラスは_1_行の中() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("ab\ncd");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text(r"b\x0Ac");
    assert_eq!(total(&mut h), "1/1");
    assert!(bar(&mut h).error.is_none());
    for _ in 0..r"b\x0Ac".len() {
        h.keys("backspace");
    }
    // `[^\n]` は 1 行の中で一致する (行の終端に一致しない書き方)
    h.text(r"[^\n]+");
    assert!(bar(&mut h).error.is_none());
    assert_eq!(total(&mut h), "1/2");
}

// 正規表現のコンパイルは検索のジョブで行う。強調と現在の一致は、最初のジョブの結果が届くまで出ない (03 §12.3.1)
#[test]
fn 正規表現の強調は検索のジョブの結果が届いてから出る() {
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar foo");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text("fo+");
    let f = h.frame();
    assert_eq!(
        marked(&f, StyleMods::UNDERLINE).replace('|', ""),
        "",
        "照合器ができるまで強調しない"
    );
    h.run_jobs();
    let f = h.frame();
    assert_eq!(marked(&f, StyleMods::UNDERLINE).replace('|', ""), "foofoo");
    let cur = marked(&f, StyleMods::UNDERLINE | StyleMods::BOLD);
    assert!(cur.starts_with("foo"), "現在の一致も強調する: {cur}");
    h.keys("enter");
    assert_eq!(h.selection_range(), (0, 3), "Enter で現在の一致を確定する");
    // memmem の経路のリテラルは、今どおり入力の時点で強調する
    let mut h = Harness::new().with_size(40, 10);
    h.text("foo bar foo");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.text("foo");
    let f = h.frame();
    assert_eq!(marked(&f, StyleMods::UNDERLINE).replace('|', ""), "foofoo");
}

// コンパイル後の大きさの上限の超過は、構文は正しいのでジョブのコンパイルで分かる (03 §12.3.1)
#[test]
fn 大きすぎる正規表現はジョブのコンパイルで分かり_検索バーに理由を示す() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("abc");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text("(?:[a-z]{1000}){1000}");
    assert!(
        bar(&mut h).error.is_none(),
        "メインスレッドの解析では分からない"
    );
    h.run_jobs();
    let b = bar(&mut h);
    let e = cell_text(&b.error.expect("大きすぎる"));
    assert!(e.contains("pattern too large"), "{e}");
    assert!(b.count_text.is_none(), "件数は出さない");
}

// 照合器ができる前に `Enter` で単発のジョブへ移っても、ジョブのコンパイルで分かった誤りは検索バーに示す
// (0 件と出さない。03 §12.3.1 の「メインスレッドでのコンパイル」)
#[test]
fn 大きすぎる正規表現を_enter_の後に知っても_検索バーに理由を示す() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("abc");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text("(?:[a-z]{1000}){1000}");
    h.keys("enter");
    h.run_jobs();
    let b = bar(&mut h);
    let e = cell_text(&b.error.expect("大きすぎる"));
    assert!(e.contains("pattern too large"), "{e}");
    assert!(b.count_text.is_none(), "件数 (0 件) は出さない");
    assert_eq!(h.selection_range(), (3, 3), "移らない");
}

// 照合器ができる前の `Enter` (`search.next`) は、同期検索をせずに単発のジョブで探し、届いたら移る (03 §12.3.1)
#[test]
fn 照合器ができる前の_enter_は単発のジョブで移る() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("xx foo bar foo");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.text("fo+");
    h.keys("enter");
    assert_eq!(
        h.selection_range(),
        (0, 0),
        "ジョブの結果が届くまで移らない"
    );
    h.run_jobs();
    assert_eq!(h.selection_range(), (3, 6));
    h.keys("enter");
    h.run_jobs();
    assert_eq!(h.selection_range(), (11, 14), "照合器ができた後は今どおり");
}

#[test]
fn alt_w_で単語単位に切り替わり_再検索する() {
    let mut h = Harness::new().with_size(60, 10);
    h.text("foo foobar barfoo foo");
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h.text("foo");
    assert_eq!(total(&mut h), "1/4");
    h.keys("alt+w");
    assert!(bar(&mut h).whole_word);
    assert_eq!(total(&mut h), "1/2");
    h.keys("alt+w");
    assert_eq!(total(&mut h), "1/4");
    h.keys("ctrl+k");
    h.text("b");
    assert!(bar(&mut h).whole_word, "代替キー ctrl+k b");
}

#[test]
fn トグルはバーを開き直すと既定に戻る() {
    let mut h = Harness::new().with_size(60, 10);
    h.keys("ctrl+f");
    h.keys("alt+r");
    h.keys("alt+w");
    h.keys("esc");
    h.keys("ctrl+f");
    let b = bar(&mut h);
    assert!(!b.regex && !b.whole_word);
}

// 検索バーは search → prompt → global (07 §7.1): `prompt` の欄内の単語の移動・削除・全選択が検索欄に効き、文書は動かない
#[test]
fn 検索欄でも単語の移動と削除と全選択が効き_文書は動かない() {
    let mut h = Harness::new();
    h.paste("one two three");
    h.keys("ctrl+home ctrl+f");
    h.text("abc def");
    h.keys("ctrl+left");
    assert_eq!(bar(&mut h).input.cursor, 4);
    h.keys("ctrl+backspace");
    let b = bar(&mut h);
    let typed: String = b.input.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!((typed.as_str(), b.input.cursor), ("def", 0));
    h.keys("ctrl+a");
    assert_eq!(bar(&mut h).input.selection, Some(0..3));
    h.text("two");
    let b = bar(&mut h);
    let typed: String = b.input.cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!((typed.as_str(), b.input.selection), ("two", None));
    assert_eq!(h.doc_text(), "one two three", "文書は編集されない");
}

/// `toml` を設定として読んでから、`doc` を開いて検索バーを開く (設定を渡さないときは既定)。
fn open_with(doc: &str, toml: Option<&str>) -> Harness {
    let mut h = Harness::new()
        .with_size(60, 10)
        .with_file("/w/a.txt", doc.as_bytes());
    if let Some(src) = toml {
        let loaded = eve_config::load_str(src);
        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        h.editor.configure(eve_core::StartupConfig {
            config: Some(loaded.config),
            ..Default::default()
        });
    }
    h.open("/w/a.txt");
    h.run_jobs();
    h.keys("ctrl+home");
    h.keys("ctrl+f");
    h
}

fn count_of(h: &mut Harness) -> String {
    h.run_jobs();
    cell_text(&bar(h).count_text.expect("件数がある"))
}

// verifies: FR-402
#[test]
fn 設定_search_case_は未設定で_smart_で_検索バーを開いたときの初期値になる() {
    let search = |toml: Option<&str>| {
        let mut h = open_with("abc Abc ABC", toml);
        h.text("abc");
        count_of(&mut h)
    };
    assert_eq!(
        search(None),
        "1/3",
        "既定は smart (小文字だけの検索語は区別しない)"
    );
    assert_eq!(search(Some("[search]\ncase = \"smart\"\n")), "1/3");
    assert_eq!(search(Some("[search]\ncase = \"sensitive\"\n")), "1/1");
    assert_eq!(search(Some("[search]\ncase = \"insensitive\"\n")), "1/3");
    // 大文字を含む検索語は smart では区別し、insensitive では区別しない
    let mut h = open_with("abc Abc ABC", Some("[search]\ncase = \"insensitive\"\n"));
    h.text("Abc");
    assert_eq!(count_of(&mut h), "1/3");
    let mut h = open_with("abc Abc ABC", None);
    h.text("Abc");
    assert_eq!(count_of(&mut h), "1/1");
    // 巡回は設定の値から始まる: sensitive → insensitive → smart
    let mut h = open_with("abc Abc ABC", Some("[search]\ncase = \"sensitive\"\n"));
    h.text("abc");
    assert_eq!(count_of(&mut h), "1/1");
    h.keys("alt+c");
    assert_eq!(count_of(&mut h), "1/3", "sensitive の次は insensitive");
}

// verifies: FR-402
#[test]
fn 設定_search_regex_default_は未設定で_false_で_検索バーを開いたときの初期値になる() {
    let search = |toml: Option<&str>| {
        let mut h = open_with("a1 b22 c333", toml);
        h.text(r"\d+");
        count_of(&mut h)
    };
    assert_eq!(search(None), "0 件", "既定は文字どおりの検索");
    assert_eq!(search(Some("[search]\nregex_default = false\n")), "0 件");
    assert_eq!(search(Some("[search]\nregex_default = true\n")), "1/3");
    // 開いたあとの切り替えは、設定の値から反転する
    let mut h = open_with("a1 b22 c333", Some("[search]\nregex_default = true\n"));
    h.keys("alt+r");
    h.text(r"\d+");
    assert_eq!(count_of(&mut h), "0 件");
}

// verifies: AC-FR-404-2
#[test]
fn 設定_search_count_limit_は数える上限で_検索バーを開いたときの値で効く() {
    let doc = "a\n".repeat(1_500);
    let mut h = open_with(&doc, Some("[search]\ncount_limit = 1000\n"));
    h.text("a");
    let count = count_of(&mut h);
    assert!(count.contains("1000"), "{count}");
    assert!(!count.contains("1500"), "{count}");
    assert!(count.contains('+') || count.contains("以上"), "{count}");
    // 上限より少なければ、全件を数える
    let mut h = open_with(&doc, Some("[search]\ncount_limit = 2000\n"));
    h.text("a");
    assert_eq!(count_of(&mut h), "1/1500");
    // 未設定は既定の 100 万件で、1500 件は全件を数える
    let mut h = open_with(&doc, None);
    h.text("a");
    assert_eq!(count_of(&mut h), "1/1500");
}

// verifies: AC-FR-404-2
#[test]
fn 設定_search_max_matches_は保持の上限で_超えると現在の番号を出さず_次へは同期検索で動く() {
    let doc = "a\n".repeat(150);
    // 100 件までしか保持しない: 件数は全部数えるが、現在の番号は出さない ("-")
    let mut h = open_with(&doc, Some("[search]\nmax_matches = 100\n"));
    h.text("a");
    assert_eq!(count_of(&mut h), "-/150");
    // 保持していない一致へも次へで移れる (件数はそのまま)
    for _ in 0..120 {
        h.keys("f3");
    }
    assert_eq!(count_of(&mut h), "-/150");
    // 未設定 (既定 10,000 件) と上限以上の設定は、全件を保持して番号を出す
    let mut h = open_with(&doc, None);
    h.text("a");
    assert_eq!(count_of(&mut h), "1/150");
    let mut h = open_with(&doc, Some("[search]\nmax_matches = 150\n"));
    h.text("a");
    assert_eq!(count_of(&mut h), "1/150");
}
