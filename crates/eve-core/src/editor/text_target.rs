//! 文字の行き先 (docs/02 §7.2、v0.6 の M38)。
//!
//! 文字が届く経路 ([`TextSource`]) と入力の状態から、行き先 ([`TextTarget`]) を [`EditorState::text_target`] だけで決める。
//! チョードの保留はこれより先に見る (`Editor::on_text`。02 §7.2 の K1 / K2)。読み取り専用・読込中は行き先を変えず、
//! 本文に入れる側 (`edit.insert_text`・`paste_text`) が断る。
//!
//! 行き先を足す場所:
//! - **パネル** (v0.6 の M41、02 §8.2.1 の PNL-8・PNL-9): [`InputFocus`] と [`TextTarget`] に `Panel` を足す。
//! - **モード** (v0.6 の M43 の Vim 風、02 §7.2 の K1 の `captures_text`): [`TextTarget`] に `Modal` を足し、`text_target` の
//!   `InputFocus::Pane` の腕でモードを見る。
//!
//! コマンド (キーの割当・パレット) が本文に当たるかは別で、`overlay_intercept` が同じ [`InputFocus`] を見て決める。
//!
//! どの match もワイルドカードを使わないので、足すと、決めるべき経路がコンパイルの誤りで分かる。

use super::state::EditorState;

/// 入力のフォーカスのある面。`Frame.focus` と `Query::Windows` (`layout::focus_target`)、キーマップのコンテキスト
/// (`input_context`)、文字の行き先 (`text_target`) が、この 1 つの判定を使う。`FocusTarget` は `#[non_exhaustive]` で、
/// この crate ではワイルドカード無しの match を書けないので、別の型にしている。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputFocus {
    /// オーバーレイ (確認・プロンプト・パレットと一覧・ヘルプ・ファインダ・横断検索)。
    Overlay,
    /// 検索バー。
    SearchBar,
    /// フォーカスのペイン (編集面)。
    Pane,
}

/// 文字が届く経路。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextSource {
    /// 打鍵: `InputEvent::Text` (IME の確定を含む) と、割当の無い文字の `Key`。
    Typed,
    /// 端末からの貼り付け (`InputEvent::Paste`)。
    Paste,
    /// `edit.paste` の応答 (`InputEvent::ClipboardContent`)。
    ClipboardReply,
}

/// 文字の行き先。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextTarget {
    /// フォーカスのペインの本文。
    Editor,
    /// フォーカスのある入力欄 (プロンプト・パレットと一覧・ファインダ・横断検索・検索バーの検索欄と置換欄)。
    Field,
    /// 確認ダイアログのアクセラレータ。1 文字だけを照合する (02 §7.2 の K1)。
    Dialog,
    /// 捨てる。
    Discard,
}

impl EditorState {
    /// 入力のフォーカスのある面 (オーバーレイ > 検索バー > ペイン)。
    ///
    /// spec: 02 §8.2, 02 §10.1
    pub(crate) fn input_focus(&self) -> InputFocus {
        if self.ui.overlay.is_some() {
            InputFocus::Overlay
        } else if self.find.search_bar.is_some() {
            InputFocus::SearchBar
        } else {
            InputFocus::Pane
        }
    }

    /// 経路 `from` で今届いた文字の行き先。状態は変えない (`&mut` は、入力欄があるかの判定を `input_mut` と共有するため)。
    ///
    /// 確認・ヘルプ・検索バーのボタンの間の貼り付けの一部が下の本文へ入るのは、M38 の前からの振る舞い
    /// (`tests/text_target.rs` の表で固定している)。
    ///
    /// spec: 02 §7.2, 04 §6.6
    pub(crate) fn text_target(&mut self, from: TextSource) -> TextTarget {
        match self.input_focus() {
            InputFocus::Pane => TextTarget::Editor,
            InputFocus::Overlay | InputFocus::SearchBar if self.input_mut().is_some() => {
                TextTarget::Field
            }
            InputFocus::Overlay if self.is_dialog() => match from {
                TextSource::Typed => TextTarget::Dialog,
                TextSource::Paste => TextTarget::Discard,
                TextSource::ClipboardReply => TextTarget::Editor,
            },
            // 入力欄の無い面 (ヘルプ・検索バーのボタン)
            InputFocus::Overlay | InputFocus::SearchBar => match from {
                TextSource::Typed => TextTarget::Discard,
                TextSource::Paste | TextSource::ClipboardReply => TextTarget::Editor,
            },
        }
    }
}
