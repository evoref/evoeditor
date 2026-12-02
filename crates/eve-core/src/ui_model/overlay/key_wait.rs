//! 非同期に開いた確認の、1 文字のキーを受けない待ち (docs/04 §8.3.1、Issue #626)。
//!
//! 利用者が打っている途中に開いた確認 (ジョブの結果・期限・保留していた続き) で、打っていた文字がアクセラレータに当たって
//! 破壊的な選択肢が選ばれるのを防ぐ。待ちは `set_overlay` が確認を開くときに 1 か所で付け、利用者の操作の処理の中
//! (`UiState::in_user_action`) で開いたものだけを除く。種類や呼び出し元を足しても、既定が待つ側なので付け忘れない。
//!
//! 待ちが明けたかは打鍵が届いたときに時刻を比べて決める。見た目は変えないので、期限で起きる必要は無い
//! (`Editor::next_deadline` に入れない。NFR-204)。

use eve_view::CommandId;

use crate::command::ids;
use crate::editor::state::EditorState;
use crate::time::{Millis, Tick};

use super::Overlay;

/// 非同期に開いた確認が 1 文字のキーを受けない時間 (開いてからと、最後の打鍵から。PO の決定 2026-12-02、Issue #626)。
pub const CONFIRM_KEY_WAIT_MS: Millis = Millis(300);

/// 表示中の確認の待ち。
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyWait {
    /// この時刻から後の打鍵を受ける。
    until: Tick,
    /// 開いてからの待ちが明ける時刻。これより前の選択肢の移動は、確認を見て選んだものとみなさない。
    opened_until: Tick,
    /// 今の打鍵は待ちの間に届いた。
    waiting: bool,
    /// 今の打鍵が、開いてからの待ちの後に選択肢を移した。
    moved: bool,
    /// 1 つ前の打鍵が選択肢を移した (続く確定のキーは、確認を見て選んだものとして受ける)。
    moved_before: bool,
}

impl EditorState {
    /// オーバーレイを置き換えた直後に呼ぶ: 利用者の操作の外で開いた確認なら待ちを始め、ほかは待ちを外す。
    ///
    /// spec: 04 §8.3.1 (CFW-1・CFW-7)
    pub(super) fn start_confirm_key_wait(&mut self) {
        let waits = self.is_dialog() && !self.ui.in_user_action;
        let until = self.now + CONFIRM_KEY_WAIT_MS;
        self.ui.key_wait = waits.then_some(KeyWait {
            until,
            opened_until: until,
            waiting: true,
            moved: false,
            moved_before: false,
        });
    }

    /// 打鍵 (キー・文字・貼り付け) が届いた。待ちの間かを決めてから、この打鍵で待ちを延ばす。捨てる打鍵も数える。
    ///
    /// spec: 04 §8.3.1 (CFW-2)
    pub(crate) fn note_confirm_keystroke(&mut self) {
        let now = self.now;
        if let Some(w) = self.ui.key_wait.as_mut() {
            w.waiting = now < w.until;
            w.until = w.until.max(now + CONFIRM_KEY_WAIT_MS);
            w.moved_before = std::mem::take(&mut w.moved);
        }
    }

    /// 今の打鍵で、確認の選択肢を移した。開いてからの待ちの間の移動 (本文のカーソル移動のつもりの矢印) は数えない。
    ///
    /// spec: 04 §8.3.1 (CFW-4)
    pub(super) fn note_confirm_focus_moved(&mut self) {
        let now = self.now;
        if let Some(w) = self.ui.key_wait.as_mut() {
            w.moved = now >= w.opened_until;
        }
    }

    /// 今の打鍵は、非同期に開いた確認の待ちの間に届いたか。
    ///
    /// spec: 04 §8.3.1 (CFW-2・CFW-3)
    pub(super) fn confirm_key_waiting(&self) -> bool {
        self.ui.key_wait.is_some_and(|w| w.waiting)
    }

    /// キーの割当で解決したコマンド `id` を、待ちの間なので実行しないか。選択肢を直接選ぶコマンドはアクセラレータと同じに
    /// 受けない。確定は、フォーカス中の選択肢が安全側か、直前の打鍵で (開いてからの待ちの後に) 選択肢を移していれば受ける。ほかのコマンド (選択肢の
    /// 移動・取消し) は受ける。
    ///
    /// spec: 04 §8.3.1 (CFW-3〜CFW-5)
    pub(crate) fn confirm_key_held(&self, id: &CommandId) -> bool {
        let Some(w) = self.ui.key_wait.filter(|w| w.waiting) else {
            return false;
        };
        match id.as_str() {
            ids::UI_DIALOG_CHOOSE => true,
            ids::UI_CONFIRM => !w.moved_before && !self.confirm_focus_is_harmless(),
            _ => false,
        }
    }

    /// 確認のフォーカス中の選択肢が安全側か (`ConfirmAction::harmless_choice`)。キャンセルは安全側。
    ///
    /// spec: 04 §8.3.1 (CFW-4)
    fn confirm_focus_is_harmless(&self) -> bool {
        match &self.ui.overlay {
            Some(Overlay::Confirm(c)) => c
                .choices
                .get(c.focused)
                .is_none_or(|choice| c.action.harmless_choice(choice.id)),
            _ => false,
        }
    }
}
