//! 答えずに別のオーバーレイに置き換わった確認・入力の後始末 (docs/03 §9.7 の「置き換わった確認・入力で残すもの」)。

use eve_view::DocumentId;

use crate::FsPath;
use crate::editor::state::EditorState;

use super::{ConfirmAction, ConfirmState, Overlay, PromptKind};

impl Overlay {
    /// 続いている保存の連鎖の文書 (保存の結果で出す確認と、名前の入力)。
    fn save_chain_doc(&self) -> Option<DocumentId> {
        match self {
            Overlay::Confirm(c) => c.action.failed_save_doc(),
            Overlay::Prompt(p) => match p.kind {
                PromptKind::SaveAs { doc, .. } | PromptKind::SaveAsFormat { doc, .. } => Some(doc),
                _ => None,
            },
            _ => None,
        }
    }
}

impl EditorState {
    /// `old` が、答えずに今のオーバーレイに置き換わった: 画面から消える内容のうち、ほかに残らないものを残す。利用者が答えた
    /// 確認・入力は先に閉じているので、ここには来ない。種類を足したら、置き換わると何が消えるかをここで決める。
    ///
    /// spec: 03 §9.7
    pub(super) fn overlay_replaced(&mut self, old: Overlay) {
        // 終了を運ぶ確認が、終了を運ぶ確認に置き換わった: 終了は続き、終了の連鎖の次で尋ね直す
        let quit_goes_on = old.carries_quit() && self.overlay_carries_quit();
        match old {
            Overlay::Confirm(c) => self.confirm_replaced(*c, quit_goes_on),
            Overlay::Prompt(p) => match p.kind {
                PromptKind::SaveAs { doc, .. } | PromptKind::SaveAsFormat { doc, .. } => {
                    self.save_replaced(doc, None, quit_goes_on);
                }
                PromptKind::Encoding { ask } => self.open_replaced(&ask),
                // 保存・読込を始めていない入力 (もう一度実行すればよい)
                PromptKind::Open
                | PromptKind::GotoLine
                | PromptKind::ReopenEncoding { .. }
                | PromptKind::SetEncoding { .. } => {}
            },
            // 利用者が開いた一覧・全画面 (もう一度開けば同じ内容が出る)
            Overlay::Palette(_)
            | Overlay::Help(_)
            | Overlay::Finder(_)
            | Overlay::WorkspaceSearch(_) => {}
        }
    }

    fn confirm_replaced(&mut self, c: ConfirmState, quit_goes_on: bool) {
        match &c.action {
            // 失敗の本文 (退避・バックアップのパスを含む) と、全保存の一覧の 1 件ずつの理由は、ほかに残らない
            ConfirmAction::SaveFailed(_) | ConfirmAction::Notice => self.keep_confirm_text(&c),
            // 何も書いていない保存の連鎖の確認: 中止と同じ
            ConfirmAction::Fallback(ask) => {
                self.save_replaced(ask.doc, Some(&ask.path), quit_goes_on);
            }
            ConfirmAction::Lossy(ask) | ConfirmAction::ClearReadOnly(ask) => {
                self.save_replaced(ask.doc, Some(&ask.path), quit_goes_on);
            }
            ConfirmAction::DanglingLink(ask) => {
                self.save_replaced(ask.doc, Some(&ask.path), quit_goes_on);
            }
            ConfirmAction::Unmappable(ask) | ConfirmAction::UnmappableReplace { ask, .. } => {
                self.save_replaced(ask.doc, Some(&ask.path), quit_goes_on);
            }
            ConfirmAction::EscapeMerge(ask) => {
                self.save_replaced(ask.doc, Some(&ask.path), quit_goes_on);
            }
            // 名前の入力に戻る確認なので、名前の入力と同じ (文書の名前で示す)
            ConfirmAction::SaveAsOverwrite(ask) => {
                self.save_replaced(ask.doc, None, quit_goes_on);
            }
            ConfirmAction::Open(ask) => self.open_replaced(ask),
            // 起動時に 1 回だけ出す提案: 答えていないので候補に戻し、オーバーレイが無くなってから出し直す
            ConfirmAction::SwapRecovery { entry, .. } => {
                self.io.swap.candidates.push((**entry).clone());
            }
            ConfirmAction::Leftover(l) => self.io.leftovers.insert(0, (**l).clone()),
            // 保存を始めていない未保存の確認・終了の待ちと、もう一度確かめる (次のフォーカス復帰・保存時の照合・監視の印) 外部の
            // 変更と、利用者の操作をやめるだけのもの: 状態は元のままで、消える内容は無い
            ConfirmAction::Unsaved(_)
            | ConfirmAction::StdinLoading { .. }
            | ConfirmAction::QuitSaving
            | ConfirmAction::ExternalModified { .. }
            | ConfirmAction::ExternalDeleted(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::StdinStop(_) => {}
        }
    }

    /// 書かずに止まった保存の確認・名前の入力が置き換わった: 中止と同じ知らせを残す (終了が続いて尋ね直すとき
    /// (`quit_goes_on`) は履歴にだけ)。同じ文書の保存の確認・名前の入力に置き換わったときは出さない (保存は終わっていないか、
    /// 結果を新しい確認が示している)。
    fn save_replaced(&mut self, doc: DocumentId, path: Option<&FsPath>, quit_goes_on: bool) {
        let new = self.ui.overlay.as_ref().and_then(Overlay::save_chain_doc);
        if new != Some(doc) {
            self.notify_save_replaced(doc, path, quit_goes_on);
        }
    }

    /// 確認 `c` の本文と詳細を、画面と同じ文で 1 件ずつ残す (本文が先。表示中の警告・エラーは置き換えない)。
    fn keep_confirm_text(&mut self, c: &ConfirmState) {
        let key = c.message_key();
        let args: Vec<(&str, &str)> = c
            .args
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let text = self.message_text(&key, &args);
        self.show_replaced_alert(&key, text);
        for line in &c.details {
            self.show_replaced_alert(&key, line.clone());
        }
    }
}
