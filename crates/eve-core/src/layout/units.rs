//! 行の内容を表示の単位 (書記素・タブ・エスケープ) に分け、表示の列とバイト位置を対応づける (docs/03 §14)。
//!
//! 単位のキャッシュと長い行の列の索引 (`long`) を使う。カーソルの列・列からバイト位置の変換もここ。

use eve_text::{
    ByteOff, ByteRange, ControlStyle, EmojiWidth, LineIdx, TextRead, WidthConfig, first_grapheme,
    grapheme_display, is_width_risky,
};

use eve_config::ShowWhitespace;
use eve_encoding::{PuaEscapeMode, unescape_char};

use crate::document::Document;

use super::CharWidth;
use super::ColIndex;
use super::cache::{LongEntry, LongRule, UnitsKey};

/// 表示の単位が描く Span の種類 (記号なら、何の記号か)。文字列では見分けない (03 §13.2.1)。
///
/// 種類で振る舞いを決める所は、この型のメソッドと `RowStyles::base` のように、ワイルドカード無しの `match` で書く
/// (種類を足したときに、決めるべき場所がコンパイルの誤りで分かる)。
// spec: 03 §13.2, 03 §13.2.1
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MarkKind {
    /// 記号でない (本文の文字と、記号で示さない設定のタブ・全角スペース)。
    Text,
    /// タブの記号 (先頭のセルの `>` と、残りのセルの空白)。
    Tab,
    /// 全角スペースの記号 (`[]`)。
    IdeographicSpace,
    /// 制御文字・不可視文字・不正バイトの記号 (`^A`・`<ZWSP>`・`<0xHH>` など)。
    ControlChar,
}

impl MarkKind {
    /// 記号か (折り返しで「幅 2 の書記素」に数えない、03 §14.3.1)。
    // spec: 03 §14.3.1
    fn is_symbol(self) -> bool {
        match self {
            MarkKind::Text => false,
            MarkKind::Tab | MarkKind::IdeographicSpace | MarkKind::ControlChar => true,
        }
    }
}

/// `show` の値で、タブを記号で示すか。
// spec: 03 §13.2
fn shows_tab(show: ShowWhitespace) -> bool {
    match show {
        ShowWhitespace::Off => false,
        ShowWhitespace::Minimal => true,
    }
}

/// `show` の値で、全角スペースを記号で示すか。
// spec: 03 §13.2
fn shows_ideographic_space(show: ShowWhitespace) -> bool {
    match show {
        ShowWhitespace::Off => false,
        ShowWhitespace::Minimal => true,
    }
}

pub(super) fn width_config() -> WidthConfig {
    WidthConfig {
        tab_width: 4,
        ambiguous_wide: false,
        control_style: ControlStyle::Caret,
        emoji_width: EmojiWidth::Auto,
        show_invisible: true,
    }
}

/// 本文の表示幅の設定 (文書ごとの `display` を反映する)。
pub(crate) fn doc_width_config(doc: &Document) -> WidthConfig {
    WidthConfig {
        tab_width: doc.display.tab_width,
        ambiguous_wide: doc.display.ambiguous_wide,
        ..width_config()
    }
}

/// 表示の 1 単位 (1 書記素)。
pub(super) struct Unit {
    /// 行頭からの表示列。
    pub(super) col: usize,
    /// 描く Span。
    pub(super) parts: Parts,
    pub(super) width: usize,
    /// 行内のバイト位置。
    pub(super) byte: usize,
    pub(super) risky: bool,
}

/// 表示の単位が描く Span の列。本文の大半 (印字できる ASCII・幅 2 の通常の文字) は、その 1 文字をそのまま描くので、
/// 文字列を確保せずに持つ (PRF-02)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Parts {
    /// その 1 文字を記号でない文字として描く。幅は `Unit::width`。
    Char(char),
    /// 一般の経路で組み立てた (文字列, 幅, 種類) の列。
    List(Vec<(String, u16, MarkKind)>),
}

/// `Unit::parts` の (文字列, 幅, 種類) の列。
pub(super) enum PartsIter<'a> {
    One(Option<(&'a str, u16, MarkKind)>),
    Many(std::slice::Iter<'a, (String, u16, MarkKind)>),
}

impl<'a> Iterator for PartsIter<'a> {
    type Item = (&'a str, u16, MarkKind);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            PartsIter::One(p) => p.take(),
            PartsIter::Many(it) => it.next().map(|(t, w, k)| (t.as_str(), *w, *k)),
        }
    }
}

impl Unit {
    /// 描く (文字列, 幅, 種類) の列。`buf` は 1 文字の単位の文字列を置く場所。
    pub(super) fn parts<'a>(&'a self, buf: &'a mut [u8; 4]) -> PartsIter<'a> {
        match &self.parts {
            Parts::Char(c) => PartsIter::One(Some((
                c.encode_utf8(buf),
                super::cells_u16(self.width),
                MarkKind::Text,
            ))),
            Parts::List(v) => PartsIter::Many(v.iter()),
        }
    }

    /// 最初の Span が記号 (制御文字・不可視文字・空白の可視化) か。
    pub(super) fn starts_with_symbol(&self) -> bool {
        match &self.parts {
            Parts::Char(_) => false,
            Parts::List(v) => v.first().is_some_and(|p| p.2.is_symbol()),
        }
    }

    /// 試験で経路の違う展開を比べるための、確保した形の列。
    #[cfg(test)]
    pub(super) fn parts_vec(&self) -> Vec<(String, u16, MarkKind)> {
        let mut buf = [0u8; 4];
        self.parts(&mut buf)
            .map(|(t, w, k)| (t.to_owned(), w, k))
            .collect()
    }
}

/// 単独で幅 2・記号でない・不可視のマークなし・幅の危険なし、の通常の文字か (かな・漢字・全角の英数と主な句読点)。
/// `units` の近道の対象。曖昧幅の設定にも依らないことを、範囲の全文字を `grapheme_display` と照合するテストで確かめている。
pub(super) fn is_plain_wide(c: char) -> bool {
    matches!(c as u32,
        0x3001..=0x3002        // 、。
        | 0x300C..=0x300D      // 「」
        | 0x3041..=0x3096      // ひらがな
        | 0x30A1..=0x30FA | 0x30FC // カタカナ (・ U+30FB は除く)
        | 0x4E00..=0x9FFF      // CJK 統合漢字
        | 0xFF01..=0xFF5E) // 全角の ASCII
}

/// 溜めた文字列を通常の書記素として表示に変換して `parts` に足す。
fn flush_run(run: &mut String, parts: &mut Vec<(String, u16, MarkKind)>, cfg: &WidthConfig) {
    if run.is_empty() {
        return;
    }
    let d = grapheme_display(run, cfg);
    if !d.base.is_empty() {
        parts.push((d.base, d.base_width, MarkKind::Text));
    }
    if !d.marks.is_empty() {
        parts.push((d.marks, d.marks_width, MarkKind::ControlChar));
    }
    run.clear();
}

/// 展開の覚えを使う行の大きさ (これ未満は毎回展開する)。
pub(super) const UNITS_CACHE_MIN: usize = 4096;

/// 展開の覚えに持つ行の数 (複数カーソルの上下の移動で、元の行と行き先の行を交互に引いても展開し直さない)。
pub(super) const UNITS_CACHE_LINES: usize = 2;

/// 行 `line` の展開の覚えの鍵。
pub(super) fn units_key(doc: &Document, line: usize) -> UnitsKey {
    let cfg = doc_width_config(doc);
    (
        doc.revision(),
        line,
        esc_enabled(doc),
        cfg.tab_width,
        cfg.ambiguous_wide,
        doc.display.show_whitespace,
    )
}

/// 直近の覚え (`entries` の後ろほど新しい) から `key` を引く。当たったものは一番後ろへ移す。
pub(super) fn cache_get<K: PartialEq, V: Clone>(entries: &mut Vec<(K, V)>, key: &K) -> Option<V> {
    let i = entries.iter().position(|(k, _)| k == key)?;
    let e = entries.remove(i);
    let v = e.1.clone();
    entries.push(e);
    Some(v)
}

/// 覚えに足す (`UNITS_CACHE_LINES` を超えたら一番古いものを捨てる)。
pub(super) fn cache_put<K, V>(entries: &mut Vec<(K, V)>, key: K, value: V) {
    if entries.len() >= UNITS_CACHE_LINES {
        entries.remove(0);
    }
    entries.push((key, value));
}

/// `units` の結果。長い行 (閾値以下で 4 KiB 以上) は、Revision・行・幅の設定が同じ間は覚えを使う
/// (1 回の操作で `cursor_cell` と Frame の生成が同じ行を何度も展開するのを避ける、NFR-106)。
pub(super) fn units_for(doc: &Document, line: usize, content: &str) -> std::rc::Rc<Vec<Unit>> {
    use std::rc::Rc;
    let esc = esc_enabled(doc);
    let show = doc.display.show_whitespace;
    let cfg = doc_width_config(doc);
    if content.len() < UNITS_CACHE_MIN {
        return Rc::new(units_with(content, esc, show, &cfg));
    }
    let key = units_key(doc, line);
    if let Some(u) = cache_get(&mut doc.layout_cache.borrow_mut().units, &key) {
        return u;
    }
    let u = Rc::new(units_with(content, esc, show, &cfg));
    doc.layout_cache.borrow_mut().put_units(key, u.clone());
    u
}

/// 行 `line` の (本文の長さ, 表示単位)。覚えに当たれば行を文字列にしない (カーソルごとに行全体を写さない)。
fn line_units(doc: &Document, line: usize) -> (usize, std::rc::Rc<Vec<Unit>>) {
    let t = doc.text();
    let l = LineIdx(line);
    let len = t.line_end_byte(l).0 - t.line_to_byte(l).0;
    if len >= UNITS_CACHE_MIN
        && let Some(u) = cache_get(
            &mut doc.layout_cache.borrow_mut().units,
            &units_key(doc, line),
        )
    {
        return (len, u);
    }
    let (_, content) = line_content(doc, line);
    let us = units_for(doc, line, &content);
    (content.len(), us)
}

/// 1 書記素 `g` (行内のバイト位置 `off`、表示列 `col`) を表示の単位に展開する (一般の経路)。
/// `show` の値で示さないタブと全角スペースは、空白のセル (`MarkKind::Text`) にする (幅は同じ)。
// spec: 03 §13.2
pub(super) fn unit_slow(
    g: &str,
    off: usize,
    col: usize,
    tab: usize,
    esc: bool,
    show: ShowWhitespace,
    cfg: &WidthConfig,
) -> Unit {
    let mut parts: Vec<(String, u16, MarkKind)> = Vec::new();
    let mut risky = false;
    if g == "\t" {
        let w = tab - col % tab;
        if shows_tab(show) {
            parts.push((">".to_owned(), 1, MarkKind::Tab));
            if w > 1 {
                parts.push((" ".repeat(w - 1), super::cells_u16(w - 1), MarkKind::Tab));
            }
        } else {
            parts.push((" ".repeat(w), super::cells_u16(w), MarkKind::Text));
        }
    } else if g == "\u{3000}" {
        // 可視化しないときも、端末の全角の空白の描き方に頼らず ASCII の空白 2 つで描く
        let (text, kind) = if shows_ideographic_space(show) {
            ("[]", MarkKind::IdeographicSpace)
        } else {
            ("  ", MarkKind::Text)
        };
        parts.push((text.to_owned(), 2, kind));
    } else if esc && g.chars().any(|c| unescape_char(c).is_some()) {
        // 不正バイトのエスケープ文字は 1 文字ずつ `<0xHH>` にする。書記素の境界はエスケープ文字の前後に必ずある
        // (03 §13.1、`first_grapheme`) ので、ここに来る書記素はエスケープ文字 1 つで、表示の単位とカーソル・削除の
        // 単位が一致する。1 書記素に複数の文字が来ても (呼び出し側の誤り) 文字ごとに描く
        let mut run = String::new();
        for c in g.chars() {
            if let Some(b) = unescape_char(c) {
                flush_run(&mut run, &mut parts, cfg);
                parts.push((format!("<0x{b:02X}>"), 6, MarkKind::ControlChar));
            } else {
                run.push(c);
            }
        }
        flush_run(&mut run, &mut parts, cfg);
    } else {
        let d = grapheme_display(g, cfg);
        let first = g.chars().next().unwrap_or(' ');
        let symbolic = (first as u32) < 0x20
            || (0x7F..=0x9F).contains(&(first as u32))
            || d.base.starts_with("<U+");
        if !d.base.is_empty() {
            let kind = if symbolic {
                MarkKind::ControlChar
            } else {
                MarkKind::Text
            };
            parts.push((d.base, d.base_width, kind));
        }
        if !d.marks.is_empty() {
            parts.push((d.marks, d.marks_width, MarkKind::ControlChar));
        }
        risky = is_width_risky(g);
    }
    let width: usize = parts.iter().map(|p| p.1 as usize).sum();
    Unit {
        col,
        parts: Parts::List(parts),
        width,
        byte: off,
        risky,
    }
}

/// 行の内容を表示の単位に展開する (空白は可視化する。試験が使う)。
#[cfg(test)]
pub(super) fn units(content: &str, esc: bool, cfg: &WidthConfig) -> Vec<Unit> {
    units_with(content, esc, ShowWhitespace::Minimal, cfg)
}

/// `units` の本体。`show` は空白の可視化 (`unit_slow`)。
pub(super) fn units_with(
    content: &str,
    esc: bool,
    show: ShowWhitespace,
    cfg: &WidthConfig,
) -> Vec<Unit> {
    let tab = cfg.tab_width.max(1) as usize;
    // 印字できる ASCII だけの行 (本文の大半): 書記素の分割も表示の組み立ても要らない (1 文字 = 1 書記素 = 幅 1)
    if content.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return content
            .bytes()
            .enumerate()
            .map(|(i, b)| Unit {
                col: i,
                parts: Parts::Char(b as char),
                width: 1,
                byte: i,
                risky: false,
            })
            .collect();
    }
    let mut out = Vec::new();
    let mut col = 0usize;
    let mut at = 0usize;
    while at < content.len() {
        let rest = &content[at..];
        let Some(c) = rest.chars().next() else { break };
        // 印字できる ASCII と幅 2 の通常の文字 (かな・漢字・全角の英数。本文の大半) が続くところは、その 1 文字が 1 書記素
        // (次の文字も同じ種類なら結合しない) で、書記素の分割も表示の組み立て (文字列の確保が複数回) も通さない
        let simple = |c: char| matches!(c as u32, 0x20..=0x7E) || is_plain_wide(c);
        if simple(c) && rest[c.len_utf8()..].chars().next().is_none_or(simple) {
            let w: u16 = if c.is_ascii() { 1 } else { 2 };
            out.push(Unit {
                col,
                parts: Parts::Char(c),
                width: usize::from(w),
                byte: at,
                risky: false,
            });
            col += usize::from(w);
            at += c.len_utf8();
            continue;
        }
        let g = first_grapheme(rest);
        let off = at;
        at += g.len();
        let u = unit_slow(g, off, col, tab, esc, show, cfg);
        col += u.width;
        out.push(u);
    }
    out
}

/// (行頭, 行の内容)。長大行には使わない (行全体を文字列にする。長大行は `long_index`)。
pub(super) fn line_content(doc: &Document, line: usize) -> (usize, String) {
    let t = doc.text();
    let l = LineIdx(line);
    let (ls, le) = (t.line_to_byte(l).0, t.line_end_byte(l).0);
    (
        ls,
        t.slice_to_string(ByteRange::new(ByteOff(ls), ByteOff(le))),
    )
}

/// 行 `line` が長大行 (バイト長が文書の `format.long_line_threshold` を超える、03 §11.5.1) か。行インデックスから O(1)。
pub(crate) fn is_long_line(doc: &Document, line: usize) -> bool {
    let t = doc.text();
    let l = LineIdx(line);
    t.line_end_byte(l).0 - t.line_to_byte(l).0 > doc.format.long_line_threshold
}

/// 覚えておく長大行の索引の数 (画面に複数の長大行が見えていても、Frame の生成とカーソルの計算で作り直さない)。
const LONG_CACHE_LINES: usize = 4;

/// 行 `line` が長大行 (バイト長が文書の閾値を超える、03 §11.5.1) なら、その (行頭, 列の索引)。
/// 索引は (行頭の位置, 表示の設定) で覚え、要る位置までしか作らない (遅延。03 §14.4)。本文が変わったときの引き継ぎは
/// `LayoutCache::on_change` (編集では変更の位置より前の記録点を残す)。
pub(super) fn long_index(doc: &Document, line: usize) -> Option<(usize, std::rc::Rc<ColIndex>)> {
    use std::rc::Rc;
    if !is_long_line(doc, line) {
        return None;
    }
    let t = doc.text();
    let l = LineIdx(line);
    let (ls, le) = (t.line_to_byte(l).0, t.line_end_byte(l).0);
    let esc = esc_enabled(doc);
    let cfg = doc_width_config(doc);
    let rule: LongRule = (esc, cfg.tab_width, cfg.ambiguous_wide);
    let rev = doc.revision();
    let mut cache = doc.layout_cache.borrow_mut();
    let entries = &mut cache.long;
    // 今の Revision に引き継がれなかった索引は使えないので捨てる (本文を変える経路はすべて `on_change` を通るので、
    // 残っていれば今の本文に対して正しい)。同じ行頭で長さの違う索引 (起きないはず) も捨てる
    entries.retain(|e| e.rev == rev && (e.ls != ls || e.ix.len() == le - ls));
    if let Some(e) = entries.iter().find(|e| e.ls == ls && e.rule == rule) {
        return Some((ls, e.ix.clone()));
    }
    let ix = Rc::new(ColIndex::new(le - ls, CharWidth::new(esc, cfg)));
    if entries.len() >= LONG_CACHE_LINES {
        entries.remove(0);
    }
    entries.push(LongEntry {
        rev,
        ls,
        rule,
        ix: ix.clone(),
    });
    Some((ls, ix))
}

/// 長大行の、表示列 `left` から `left + cols` までにかかる書記素の表示の単位 (行全体は展開しない) と、行末がその範囲に
/// あれば行の幅 (範囲より右なら `None`。行末まで索引を作らない、03 §14.4 の遅延)。
/// 単位は通常の行 (`units_with`) と同じ (印字できる ASCII 1 文字は `Parts::Char`、ほかは `unit_slow`。幅は索引と同じ)。
pub(super) fn long_units(
    doc: &Document,
    ls: usize,
    ix: &ColIndex,
    left: usize,
    cols: usize,
) -> (Vec<Unit>, Option<usize>) {
    let cfg = doc_width_config(doc);
    let (esc, show) = (esc_enabled(doc), doc.display.show_whitespace);
    let tab = cfg.tab_width.max(1) as usize;
    let t = doc.text();
    let mut out = Vec::new();
    // 右端の列にかかる単位まで (その次の単位で、右が切れていることが分かる)
    let stop = ix.walk(t, ls, ix.at_col(t, ls, left), |at, g, w| {
        if at.col > left + cols {
            return false;
        }
        out.push(match g.as_bytes() {
            &[b @ 0x20..=0x7E] => Unit {
                col: at.col,
                parts: Parts::Char(char::from(b)),
                width: w,
                byte: at.byte,
                risky: false,
            },
            _ => unit_slow(g, at.byte, at.col, tab, esc, show, &cfg),
        });
        true
    });
    // 行末で止まったなら、その表示列が行の幅。途中で止まったなら、行の幅は `left + cols` より大きい
    let width = (stop.byte >= ix.len()).then_some(stop.col);
    (out, width)
}

/// 本文の `U+10FF00..FF` を不正バイトのエスケープとして `<0xHH>` (幅 6) で表示するか (03 §8.3 の「表示」、§13.2)。
/// 状態付き符号化 (`DisabledStateful`。ISO-2022-JP) も表示は他の文字コードと同じ (バイトに戻さないのは保存だけ、
/// OQ-207)。通常の私用文字として扱うのは、元のファイルが真にこの範囲の文字を含む `DisabledCollision` だけ。
fn esc_enabled(doc: &Document) -> bool {
    doc.format.pua_escape != PuaEscapeMode::DisabledCollision
}

/// 行内のバイト位置 `byte` にあるカーソルの (表示列, そのセルの幅)。行末では (行の幅, 1)。
pub(crate) fn cursor_cell(doc: &Document, line: usize, byte: usize) -> (usize, usize) {
    if let Some((ls, ix)) = long_index(doc, line) {
        let (p, w) = ix.at_byte(doc.text(), ls, byte);
        return (p.col, w);
    }
    // 表示単位は位置の順なので二分探索する (複数カーソルで同じ行を何度も引いても、行の長さに比例しない)
    let (_, us) = line_units(doc, line);
    match us.get(us.partition_point(|u| u.byte < byte)) {
        Some(u) => (u.col, u.width.max(1)),
        None => (us.last().map_or(0, |u| u.col + u.width), 1),
    }
}

/// 長大行なら、その列の索引を走査済みのバイト数 (試験用。索引を作る量が要る位置に比例することを確かめる、03 §4.8 の BOX-9)。
#[cfg(test)]
pub(crate) fn long_built_to(doc: &Document, line: usize) -> Option<usize> {
    long_index(doc, line).map(|(_, ix)| ix.built_state().1.byte)
}

/// 長大行なら、行内の位置 `byte` より前の書記素の数 (ステータスバーの桁、03 §14.4 の「使う側」の (b))。
pub(crate) fn long_line_graphemes(doc: &Document, line: usize, byte: usize) -> Option<usize> {
    let (ls, ix) = long_index(doc, line)?;
    Some(ix.at_byte(doc.text(), ls, byte).0.graphemes)
}

/// 行内のバイト位置 `byte` にあるカーソルの表示列 (行頭から)。移動の目標列もこの表示と同じ幅で数える。
pub(crate) fn cursor_col(doc: &Document, line: usize, byte: usize) -> usize {
    cursor_cell(doc, line, byte).0
}

/// 表示列 `dcol` に対応する行内のバイト位置。セルの途中は、その単位の前に寄せる (`Bias::Before`)。行の幅を超えれば行末。
pub(crate) fn byte_at_col(doc: &Document, line: usize, dcol: usize) -> usize {
    if let Some((ls, ix)) = long_index(doc, line) {
        return ix.at_col(doc.text(), ls, dcol).byte;
    }
    // `col + width` は表示単位の順に増える (減らない) ので二分探索する
    let (len, us) = line_units(doc, line);
    us.get(us.partition_point(|u| u.col + u.width <= dcol))
        .map_or(len, |u| u.byte)
}

#[cfg(test)]
mod tests {
    use eve_text::grapheme_indices;

    use super::*;

    /// 長い行 (4 KiB 以上) の 2 行を交互に引いても展開し直さない (複数カーソルの上下の移動。03 §4.5.4 の「費用」)。
    /// 位置と列は二分探索で引き、結果は行頭から数えた値と同じ。
    #[test]
    fn 長い行の表示単位は_2_行分覚え_交互に引いても展開し直さない() {
        use crate::document::{Document, TextFormat};
        let line = "a\tbあ".repeat(1_000);
        let d = Document::from_text(
            eve_text::Text::from(format!("{line}\n{line}\n").as_str()),
            TextFormat::new_document(),
        );
        let first = line_units(&d, 0).1;
        let second = line_units(&d, 1).1;
        for (byte, col) in [(0, 0), (1, 1), (2, 4), (3, 5), (6, 7), (7, 8)] {
            assert_eq!(cursor_col(&d, 0, byte), col, "byte {byte}");
            assert_eq!(cursor_col(&d, 1, byte), col, "byte {byte}");
            assert_eq!(byte_at_col(&d, 1, col), byte, "col {col}");
        }
        assert_eq!(
            byte_at_col(&d, 0, usize::MAX),
            line.len(),
            "行の幅を超えれば行末"
        );
        assert!(
            std::rc::Rc::ptr_eq(&first, &line_units(&d, 0).1)
                && std::rc::Rc::ptr_eq(&second, &line_units(&d, 1).1),
            "2 行とも覚えに当たる"
        );
        assert_eq!(d.layout_cache.borrow().units.len(), UNITS_CACHE_LINES);
        assert!(
            std::mem::size_of::<Unit>() <= 64,
            "03 §11.2 の覚えの最悪の量の見積り (1 つ 64 バイト以下)"
        );
    }

    /// 折り返しの覚えは表示単位の覚えと `Rc` を共有し、表示単位を捨てた行の折り返しと、本文を変えた後の覚えは放す
    /// (03 §11.2 の覚えの量)。
    #[test]
    fn 折り返しの覚えは表示単位を共有し_捨てた行と本文を変えた後は放す() {
        use crate::document::{Document, TextFormat};
        let line = "ab ".repeat(2_000);
        let mut d = Document::from_text(
            eve_text::Text::from(format!("{line}\n{line}\n{line}\n").as_str()),
            TextFormat::new_document(),
        );
        let s = crate::layout::WrapSettings::default();
        let lr = crate::layout::line_rows(&d, 0, s, 40);
        assert!(
            std::rc::Rc::ptr_eq(lr.units_rc(), &line_units(&d, 0).1),
            "同じ行の表示単位を 2 重に持たない"
        );
        assert_eq!(d.layout_cache.borrow().rows.len(), 1);
        // 別の 2 行を引いて行 0 の表示単位を捨てると、行 0 の折り返しも捨てる
        let _ = line_units(&d, 1);
        let _ = line_units(&d, 2);
        assert_eq!(d.layout_cache.borrow().rows.len(), 0);
        let _ = crate::layout::line_rows(&d, 2, s, 40);
        assert_eq!(d.layout_cache.borrow().rows.len(), 1);
        // 本文を変えたら (Revision が変わったら) 両方を放す
        let text = d.snapshot();
        let cs = eve_text::ChangeSet::from_sorted_edits(&text, []).unwrap();
        let rev = d.revision();
        d.layout_cache
            .get_mut()
            .on_change(&text, &text, &cs, (rev, rev.next()), usize::MAX);
        let cache = d.layout_cache.borrow();
        assert_eq!((cache.units.len(), cache.rows.len()), (0, 0));
    }

    /// 行頭から数え直した値 (覚えを使わない参照)。
    fn fresh(doc: &crate::document::Document, line: usize) -> (usize, Vec<Unit>) {
        let (_, content) = line_content(doc, line);
        let us = units_with(
            &content,
            esc_enabled(doc),
            doc.display.show_whitespace,
            &doc_width_config(doc),
        );
        (content.len(), us)
    }

    fn naive_byte_at_col(doc: &crate::document::Document, line: usize, dcol: usize) -> usize {
        let (len, us) = fresh(doc, line);
        us.iter()
            .find(|u| dcol < u.col + u.width)
            .map_or(len, |u| u.byte)
    }

    #[test]
    fn セルの途中の列は前の単位に寄せ_タブ幅を変えた後も行頭から数えた値と同じ() {
        use crate::document::{Document, TextFormat};
        let line = "a\tbあ".repeat(1_000);
        let mut d = Document::from_text(
            eve_text::Text::from(line.as_str()),
            TextFormat::new_document(),
        );
        // タブ (列 1..4) の中の列 2・3 はタブの位置 1、全角 (列 5..7) の右半分の列 6 はその位置 3
        assert_eq!(byte_at_col(&d, 0, 2), 1);
        assert_eq!(byte_at_col(&d, 0, 3), 1);
        assert_eq!(byte_at_col(&d, 0, 6), 3);
        for col in [0, 1, 2, 5, 6, 7, 100, 5_000] {
            assert_eq!(
                byte_at_col(&d, 0, col),
                naive_byte_at_col(&d, 0, col),
                "col {col}"
            );
        }
        // タブ幅を変えたら、覚えた展開を使わずに数え直す
        d.display.tab_width = 8;
        for col in [2, 6, 9, 10, 100, 5_000] {
            assert_eq!(
                byte_at_col(&d, 0, col),
                naive_byte_at_col(&d, 0, col),
                "tab 8 col {col}"
            );
        }
        assert_eq!(byte_at_col(&d, 0, 6), 1, "タブ (列 1..8) の中");
    }

    /// `units` の ASCII の近道は、一般の経路 (書記素の表示の組み立て) と同じ結果になる前提に立つ:
    /// 印字できる ASCII 1 文字は、幅 1・マークなし・記号でない・幅の危険なし。
    #[test]
    fn 印字できる_ascii_の近道は一般の経路と同じ結果になる() {
        for ambiguous_wide in [false, true] {
            let cfg = WidthConfig {
                ambiguous_wide,
                ..width_config()
            };
            for b in 0x20u8..=0x7E {
                let g = (b as char).to_string();
                let d = grapheme_display(&g, &cfg);
                assert_eq!(d.base, g, "{b:#x}");
                assert_eq!(d.base_width, 1, "{b:#x}");
                assert!(d.marks.is_empty(), "{b:#x}");
                assert!(!d.base.starts_with("<U+"), "{b:#x}");
                assert!(!is_width_risky(&g), "{b:#x}");
            }
        }
    }

    #[test]
    fn 幅_2_の通常の文字の近道は範囲の全文字で一般の経路と同じ結果になる() {
        for ambiguous_wide in [false, true] {
            let cfg = WidthConfig {
                ambiguous_wide,
                ..width_config()
            };
            let mut checked = 0;
            for v in 0x3000u32..=0xFFFF {
                let Some(c) = char::from_u32(v).filter(|&c| is_plain_wide(c)) else {
                    continue;
                };
                let g = c.to_string();
                let d = grapheme_display(&g, &cfg);
                assert_eq!(d.base, g, "{v:#x}");
                assert_eq!((d.base_width, d.marks_width), (2, 0), "{v:#x}");
                assert!(d.marks.is_empty() && !d.base.starts_with("<U+"), "{v:#x}");
                assert!(!is_width_risky(&g), "{v:#x}");
                checked += 1;
            }
            assert!(checked > 20_000, "{checked}");
        }
    }

    #[test]
    fn 近道の展開は列とバイト位置が一般の経路と同じ() {
        let cfg = width_config();
        // ASCII だけの行 (近道) と、同じ文字列に非 ASCII を足して一般の経路を通した行の、共通部分の展開が同じ
        let ascii = "the quick brown fox 0123456789";
        let fast = units(ascii, false, &cfg);
        let mixed = units(&format!("{ascii}日"), false, &cfg);
        assert_eq!(fast.len() + 1, mixed.len());
        for (a, b) in fast.iter().zip(&mixed) {
            assert_eq!(
                (a.col, a.width, a.byte, a.risky, a.parts_vec()),
                (b.col, b.width, b.byte, b.risky, b.parts_vec())
            );
        }
        assert!(units("", false, &cfg).is_empty());
    }

    /// エスケープ文字は直後の結合文字・異体字セレクタ・ZWJ と別の単位になり、単位の境目はカーソル・削除の単位
    /// (書記素の境界、03 §13.1) と一致する (03 §8.3.1 の「書記素と単語」)。
    #[test]
    fn エスケープ文字は直後の結合文字と別の単位になる() {
        let cfg = width_config();
        let line = "a\u{10FF9A}\u{301}\u{10FF80}\u{200D}b";
        let us = units(line, true, &cfg);
        let got: Vec<(usize, usize, usize)> = us.iter().map(|u| (u.byte, u.col, u.width)).collect();
        // a | <0x9A> | ◌́ | <0x80> | <ZWJ> | b
        assert_eq!(
            got,
            [
                (0, 0, 1),
                (1, 1, 6),
                (5, 7, 1),
                (7, 8, 6),
                (11, 14, 5),
                (14, 19, 1)
            ]
        );
        assert_eq!(
            us[1].parts_vec(),
            [("<0x9A>".to_owned(), 6, MarkKind::ControlChar)]
        );
        let text = eve_text::Text::from(line);
        for u in us.iter() {
            assert!(
                eve_text::is_grapheme_boundary(&text, ByteOff(u.byte)),
                "{}",
                u.byte
            );
        }
    }

    /// 種類は、何を示す記号かで決まる (文字列では決めない)。示さない設定のタブ・全角スペースは記号でない。
    // spec: 03 §13.2, 03 §13.2.1
    #[test]
    fn 表示の単位の種類は元の文字と設定で決まる() {
        let cfg = width_config();
        let kinds = |show| -> Vec<(String, u16, MarkKind)> {
            units_with("> \t\u{3000}\u{7}a\u{200B}", true, show, &cfg)
                .iter()
                .flat_map(Unit::parts_vec)
                .collect()
        };
        let p = |t: &str, w, k| (t.to_owned(), w, k);
        let body = [p(">", 1, MarkKind::Text), p(" ", 1, MarkKind::Text)];
        let rest = [
            p("^G", 2, MarkKind::ControlChar),
            p("a", 1, MarkKind::Text),
            p("<ZWSP>", 6, MarkKind::ControlChar),
        ];
        let minimal = [
            p(">", 1, MarkKind::Tab),
            p(" ", 1, MarkKind::Tab),
            p("[]", 2, MarkKind::IdeographicSpace),
        ];
        let off = [p("  ", 2, MarkKind::Text), p("  ", 2, MarkKind::Text)];
        assert_eq!(
            kinds(ShowWhitespace::Minimal),
            [&body[..], &minimal[..], &rest[..]].concat()
        );
        assert_eq!(
            kinds(ShowWhitespace::Off),
            [&body[..], &off[..], &rest[..]].concat()
        );
    }

    /// 基準: 全ての書記素を一般の経路で展開する。
    fn units_reference(content: &str, esc: bool, cfg: &WidthConfig) -> Vec<Unit> {
        let tab = cfg.tab_width.max(1) as usize;
        let mut col = 0usize;
        grapheme_indices(content)
            .into_iter()
            .map(|(off, g)| {
                let u = unit_slow(g, off, col, tab, esc, ShowWhitespace::Minimal, cfg);
                col += u.width;
                u
            })
            .collect()
    }

    #[test]
    fn 近道の展開は全ての書記素を一般の経路で展開した結果と同じになる() {
        // 決定的な擬似乱数で、近道の文字と、結合・絵文字・ハングル・国旗・タブ・全角空白・制御文字・エスケープを混ぜる
        let pieces: [&str; 24] = [
            "a",
            "Z",
            " ",
            "~",
            "あ",
            "ア",
            "漢",
            "字",
            "、",
            "「",
            "Ａ",
            "ー",
            "・",
            "e\u{301}",
            "\u{301}",
            "😀",
            "👨\u{200D}👩",
            "🇯🇵",
            "한",
            "\t",
            "\u{3000}",
            "\u{7}",
            "\u{85}",
            "\u{10FF80}",
        ];
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for ambiguous_wide in [false, true] {
            for esc in [false, true] {
                let cfg = WidthConfig {
                    ambiguous_wide,
                    ..width_config()
                };
                for _ in 0..3000 {
                    let mut line = String::new();
                    for _ in 0..(next() % 14) {
                        line.push_str(pieces[(next() % 24) as usize]);
                    }
                    let fast = units(&line, esc, &cfg);
                    let slow = units_reference(&line, esc, &cfg);
                    assert_eq!(fast.len(), slow.len(), "{line:?}");
                    for (a, b) in fast.iter().zip(&slow) {
                        assert_eq!(
                            (a.col, a.width, a.byte, a.risky, a.parts_vec()),
                            (b.col, b.width, b.byte, b.risky, b.parts_vec()),
                            "{line:?}"
                        );
                    }
                }
            }
        }
    }
}
