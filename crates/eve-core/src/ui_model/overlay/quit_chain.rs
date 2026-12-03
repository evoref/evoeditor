//! 未保存の変更の確認と、終了の連鎖 (FR-107、docs/03 §9.7、docs/04 §8)。
//!
//! 確認ダイアログの選択肢と、選んだ後に続ける操作 (`Continuation`)、終了するときに未保存の文書を順に確認する連鎖。

use eve_view::{DocumentId, Effect, JobId, MessageLevel, QuitRescue, Revision};

use crate::command::{CommandResult, RejectReason};
use crate::ui_model::keys;

use crate::editor::state::EditorState;
use crate::io::pending::Pending;

use super::{Overlay, PromptKind, PromptState};

/// `app.quit_with_error` の終了コード (07 §18.4)。
const EXIT_QUIT_WITH_ERROR: u8 = 4;

/// 保存や破棄の後に続ける操作 (03 §9.7 の連鎖の後続)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Continuation {
    /// 終了する。
    Quit,
    /// 文書を文字コードを指定して開き直す (`file.reopen_with_encoding`、未保存の確認の後)。
    /// 対象の文書を持つ (保存の完了の時点でアクティブな文書とは限らない、03 §9.7)。
    Reopen(DocumentId, eve_encoding::Encoding),
    /// 文書を閉じる (`buffer.close`、03 §9.2 の閉じる手順と共通)。
    Close(DocumentId),
}

/// 終了の連鎖 (`app.quit` で dirty な文書が 1 件以上、03 §9.8)。保存の連鎖 (`SaveChain`) の外に 1 つだけ持つ。
/// 破棄は印を付けるだけで、文書の内容は終了が確定するまで残す。
#[derive(Debug)]
pub(crate) struct QuitChain {
    /// 未確認の文書。先頭が確認中。
    remaining: Vec<DocumentId>,
    /// 破棄を選んだ文書と、そのときの Revision。後で編集された文書の印は無効 (もう一度尋ねる)。
    discarded: Vec<(DocumentId, Revision)>,
    /// 済んだ (保存した・破棄した) 文書の数。
    done: usize,
}

impl QuitChain {
    /// 連鎖で尋ねる文書の総数 (`ui.confirm.unsaved.chain` の `{total}`)。
    fn total(&self) -> usize {
        self.done + self.remaining.len()
    }
}

/// 確認ダイアログの選択肢 1 つ。文言は `ui.confirm.<name>.<id>`。キャンセル (`ui.confirm.cancel`、`Esc`) は選択肢の最後に自動で付く。
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChoiceDef {
    pub id: &'static str,
    /// アクセラレータ (小文字。大小は区別しない)。
    pub accel: Option<char>,
    /// 破棄などの破壊的な選択肢 (既定にしない)。
    pub destructive: bool,
}

/// 選択肢を選んだときの動作 (確認の種類ごと)。
#[derive(Clone, Debug)]
pub(crate) enum ConfirmAction {
    /// 未保存の変更 (終了・置き換え): 選択肢 0 = 保存して続ける、1 = 破棄して続ける。
    Unsaved(Continuation),
    /// 知らせるだけの確認 (全保存で保存できなかった文書の一覧)。どの選択肢でも何もしない。
    Notice,
    /// 保存の代替 (原子的置換ができない・ハードリンク・バックアップを作れない)。選択肢の意味は `SaveFallback` の種類による。
    Fallback(crate::io::save::FallbackAsk),
    /// 別のバイト表現で保存される箇所がある文書の保存 (保存 / 別名で保存、03 §8.6 E2')。
    Lossy(crate::io::open::LossyAsk),
    /// 読み取り専用属性を解除した文書の上書き保存 (別名で保存 / 読み取り専用を解除して保存、FR-116)。
    ClearReadOnly(crate::io::open::LossyAsk),
    /// 保存先がダングリングのシンボリックリンク (リンク先に作成 / キャンセル、FR-106・05 §4.1)。
    DanglingLink(crate::io::save::SaveFailedAsk),
    /// 外部変更の検知 (再読込 / 無視、03 §9.5)。`stamp` は見つけたときのファイルの状態。
    ExternalModified {
        doc: DocumentId,
        stamp: crate::FileStamp,
    },
    /// 外部で削除された (新規として保持 / 閉じる、03 §9.5)。
    ExternalDeleted(DocumentId),
    /// 保存の失敗の後の選択 (再試行 / 別名で保存 / 退避先に保存)。
    SaveFailed(crate::io::save::SaveFailedAsk),
    /// 開くときの確認 (読み取り専用で開く / 文字コードを指定して開く / 中止、03 §9.2)。
    Open(crate::io::open::OpenAsk),
    /// dirty な文書の再読込 (変更を破棄、03 §9.5)。
    Reload(DocumentId),
    /// 表現不能の文字があって保存を中止した後の選択 (UTF-8 で保存 / キャンセル、03 §8.6)。
    Unmappable(crate::io::unmappable::UnmappableAsk),
    /// スワップの復旧の提案 (適用 / 破棄 / キャンセル、03 §10.3)。`revision` は提案の時点の文書の Revision。
    SwapRecovery {
        entry: Box<crate::SwapEntry>,
        doc: eve_view::DocumentId,
        revision: eve_view::Revision,
    },
    /// 保存中の終了の確認 (待つ / 保存を中止して終了、03 §9.7 (f))。
    QuitSaving,
    /// 置換途中の痕跡の提案 (05 §4.6。選択肢は提案の種類による)。
    Leftover(Box<crate::Leftover>),
    /// エスケープ文字のつながりの確認 (このまま保存 / キャンセル、03 §8.3.1・§9.7 (e))。
    EscapeMerge(Box<crate::io::escape_merge::EscapeMergeAsk>),
    /// 不正バイトを含む文書の「編集を許可」の確認 (編集を許可 / 文字コードを指定して開き直す / キャンセル、03 §8.3.1)。
    ReleaseInvalidBytes(DocumentId),
    /// 標準入力の文書の表示中の `Esc` (読み続ける / ここまでで開く、03 §9.2.2。OQ-219 の 10 (i))。
    StdinStop(DocumentId),
    /// 1 バイト以上読んだ読込中の標準入力の文書を閉じる・終了する (ここまでで開く / 破棄 / キャンセル、03 §9.2.2。
    /// OQ-219 の 10 (ii))。
    StdinLoading { doc: DocumentId, cont: Continuation },
    /// 置換の一覧の確認 (置換して保存 / キャンセル、03 §8.6)。`revision` は `ChangeSet` を作った時点の文書の Revision。
    UnmappableReplace {
        ask: crate::io::unmappable::UnmappableAsk,
        changes: eve_text::ChangeSet,
        revision: eve_view::Revision,
    },
    /// 名前を付けて保存の保存先が既にある (上書き / 別の名前を入力 (既定)、03 §9.7 (a) の 6)。キャンセルも名前の入力に戻る。
    SaveAsOverwrite(Box<crate::io::save_as::SaveAsAsk>),
}

impl ConfirmAction {
    /// 保存の連鎖の確認 (03 §9.7 の `AskUnsaved`・`ConfirmOverwrite`・`PreConfirm`・`ConfirmReplacement`・`AfterFailure`) か。
    /// 表示中は終了の要求を無視する (`ignore_quit_while_asking`)。
    fn is_save_chain(&self) -> bool {
        match self {
            ConfirmAction::Unsaved(_)
            | ConfirmAction::StdinLoading { .. }
            | ConfirmAction::Fallback(_)
            | ConfirmAction::Lossy(_)
            | ConfirmAction::ClearReadOnly(_)
            | ConfirmAction::DanglingLink(_)
            | ConfirmAction::SaveFailed(_)
            | ConfirmAction::Unmappable(_)
            | ConfirmAction::EscapeMerge(_)
            | ConfirmAction::UnmappableReplace { .. }
            | ConfirmAction::SaveAsOverwrite(_) => true,
            ConfirmAction::Notice
            | ConfirmAction::ExternalModified { .. }
            | ConfirmAction::ExternalDeleted(_)
            | ConfirmAction::Open(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::SwapRecovery { .. }
            | ConfirmAction::QuitSaving
            | ConfirmAction::Leftover(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::StdinStop(_) => false,
        }
    }

    /// 選択肢 `id` が安全側か: 本文・ファイル・終了に影響せず、続けて打った文字を受ける入力も開かない。非同期に開いた確認の
    /// 待ちの間、意図せず押した `Enter` を受けてよいかを決める。種類を足したら、ここで決める (迷うなら `false`)。
    ///
    /// spec: 04 §8.3.1 (CFW-4)
    pub(super) fn harmless_choice(&self, id: &str) -> bool {
        match self {
            ConfirmAction::Notice => true,
            ConfirmAction::ExternalModified { .. } => id == "ignore",
            ConfirmAction::ExternalDeleted(_) => id == "keep",
            ConfirmAction::Open(_) => matches!(id, "readonly" | "abort"),
            ConfirmAction::QuitSaving => id == "wait",
            ConfirmAction::StdinStop(_) => id == "continue",
            ConfirmAction::Unsaved(_)
            | ConfirmAction::StdinLoading { .. }
            | ConfirmAction::Fallback(_)
            | ConfirmAction::Lossy(_)
            | ConfirmAction::ClearReadOnly(_)
            | ConfirmAction::DanglingLink(_)
            | ConfirmAction::SaveFailed(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::Unmappable(_)
            | ConfirmAction::SwapRecovery { .. }
            | ConfirmAction::Leftover(_)
            | ConfirmAction::EscapeMerge(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::UnmappableReplace { .. }
            | ConfirmAction::SaveAsOverwrite(_) => false,
        }
    }

    /// 保存の連鎖の確認が持つ、保存が成功したときの後続の欄 (持たない確認は `None`。未保存の確認と読込中の標準入力の確認は
    /// 後続そのものを尋ねるので、欄ではない)。
    fn save_cont_mut(&mut self) -> Option<&mut Option<Continuation>> {
        match self {
            ConfirmAction::Fallback(ask) => Some(&mut ask.cont),
            ConfirmAction::Lossy(ask) | ConfirmAction::ClearReadOnly(ask) => Some(&mut ask.cont),
            ConfirmAction::DanglingLink(ask) | ConfirmAction::SaveFailed(ask) => {
                Some(&mut ask.cont)
            }
            ConfirmAction::Unmappable(ask) | ConfirmAction::UnmappableReplace { ask, .. } => {
                Some(&mut ask.cont)
            }
            ConfirmAction::EscapeMerge(ask) => Some(&mut ask.cont),
            ConfirmAction::SaveAsOverwrite(ask) => Some(&mut ask.cont),
            ConfirmAction::Unsaved(_)
            | ConfirmAction::StdinLoading { .. }
            | ConfirmAction::Notice
            | ConfirmAction::ExternalModified { .. }
            | ConfirmAction::ExternalDeleted(_)
            | ConfirmAction::Open(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::SwapRecovery { .. }
            | ConfirmAction::QuitSaving
            | ConfirmAction::Leftover(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::StdinStop(_) => None,
        }
    }

    /// この確認が運ぶ後続 (答えの後に行う、または保存が成功したら行う操作)。
    fn cont(&self) -> Option<&Continuation> {
        match self {
            ConfirmAction::Unsaved(cont) | ConfirmAction::StdinLoading { cont, .. } => Some(cont),
            ConfirmAction::Fallback(ask) => ask.cont.as_ref(),
            ConfirmAction::Lossy(ask) | ConfirmAction::ClearReadOnly(ask) => ask.cont.as_ref(),
            ConfirmAction::DanglingLink(ask) | ConfirmAction::SaveFailed(ask) => ask.cont.as_ref(),
            ConfirmAction::Unmappable(ask) | ConfirmAction::UnmappableReplace { ask, .. } => {
                ask.cont.as_ref()
            }
            ConfirmAction::EscapeMerge(ask) => ask.cont.as_ref(),
            ConfirmAction::SaveAsOverwrite(ask) => ask.cont.as_ref(),
            ConfirmAction::Notice
            | ConfirmAction::ExternalModified { .. }
            | ConfirmAction::ExternalDeleted(_)
            | ConfirmAction::Open(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::SwapRecovery { .. }
            | ConfirmAction::QuitSaving
            | ConfirmAction::Leftover(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::StdinStop(_) => None,
        }
    }

    /// 保存した結果で出す確認の文書。終了を引き継いだのがその保存の文書の確認かを見るのに使う。未保存の確認など、保存の
    /// 結果で出さないものは `None`。
    pub(super) fn failed_save_doc(&self) -> Option<DocumentId> {
        match self {
            ConfirmAction::Fallback(ask) => Some(ask.doc),
            ConfirmAction::Lossy(ask) | ConfirmAction::ClearReadOnly(ask) => Some(ask.doc),
            ConfirmAction::DanglingLink(ask) | ConfirmAction::SaveFailed(ask) => Some(ask.doc),
            ConfirmAction::Unmappable(ask) | ConfirmAction::UnmappableReplace { ask, .. } => {
                Some(ask.doc)
            }
            ConfirmAction::EscapeMerge(ask) => Some(ask.doc),
            ConfirmAction::SaveAsOverwrite(ask) => Some(ask.doc),
            ConfirmAction::Unsaved(_)
            | ConfirmAction::StdinLoading { .. }
            | ConfirmAction::Notice
            | ConfirmAction::ExternalModified { .. }
            | ConfirmAction::ExternalDeleted(_)
            | ConfirmAction::Open(_)
            | ConfirmAction::Reload(_)
            | ConfirmAction::SwapRecovery { .. }
            | ConfirmAction::QuitSaving
            | ConfirmAction::Leftover(_)
            | ConfirmAction::ReleaseInvalidBytes(_)
            | ConfirmAction::StdinStop(_) => None,
        }
    }
}

impl Overlay {
    /// 保存の連鎖の確認・入力 (03 §9.7 の遷移表の、オーバーレイを出す状態) か。
    pub(super) fn is_save_chain(&self) -> bool {
        match self {
            Overlay::Confirm(c) => c.action.is_save_chain(),
            Overlay::Prompt(p) => matches!(
                p.kind,
                PromptKind::SaveAs { .. } | PromptKind::SaveAsFormat { .. }
            ),
            _ => false,
        }
    }

    /// この確認・入力が運ぶ後続。
    pub(super) fn cont(&self) -> Option<&Continuation> {
        match self {
            Overlay::Confirm(c) => c.action.cont(),
            Overlay::Prompt(PromptState {
                kind: PromptKind::SaveAs { then, .. },
                ..
            }) => then.as_ref(),
            _ => None,
        }
    }

    /// 答えを待つ読込中の文書がある確認・入力 (開くときの確認と、その「文字コードを指定して開く」の入力) の材料。答えずに
    /// 消えると、文書が読込中のまま残る (03 §9.7 の「置き換えると宙に浮く確認・入力」)。
    pub(super) fn open_ask(&self) -> Option<&crate::io::open::OpenAsk> {
        match self {
            Overlay::Confirm(c) => match &c.action {
                ConfirmAction::Open(ask) => Some(ask),
                _ => None,
            },
            Overlay::Prompt(PromptState {
                kind: PromptKind::Encoding { ask },
                ..
            }) => Some(ask),
            _ => None,
        }
    }

    /// 終了を運ぶ確認・入力か。
    pub(super) fn carries_quit(&self) -> bool {
        self.cont() == Some(&Continuation::Quit)
    }
}

/// 後続が終了なら外す。
fn drop_quit(cont: &mut Option<Continuation>) {
    if *cont == Some(Continuation::Quit) {
        *cont = None;
    }
}

/// 確認ダイアログ。選択肢は `choices` (+ 最後にキャンセル)。
#[derive(Clone, Debug)]
pub(crate) struct ConfirmState {
    /// `ui.confirm.<name>` の名前 (`unsaved` / `save.atomic_unsupported` など)。
    pub name: &'static str,
    /// 文言の引数 (`{path}` など)。`index` があるときの本文は `message` ではなく `chain` (終了の連鎖、03 §9.8)。
    pub args: Vec<(String, String)>,
    pub choices: Vec<ChoiceDef>,
    /// 本文の下に 1 行ずつ出す詳細 (E3 の置換の一覧)。無ければ空。
    pub details: Vec<String>,
    /// 本文の文言の葉 (`ui.confirm.<name>.<leaf>`)。`None` は `message` (終了の連鎖の何件目かがあれば `chain`)。
    /// 同じ確認で理由に応じて本文を替えるときに使う (E3 のエスケープ文字が理由の本文、つながりの確認の末尾まで等)。
    pub message: Option<&'static str>,
    /// 初めにフォーカスする選択肢 (`choices.len()` はキャンセル)。
    pub default: usize,
    pub focused: usize,
    pub action: ConfirmAction,
}

impl ConfirmState {
    /// キャンセルの番号 (選択肢の数)。
    pub(crate) fn cancel_index(&self) -> usize {
        self.choices.len()
    }

    /// 本文の文言のキー (引数は `args`)。終了の連鎖 (03 §9.8) は何件目かを前置した本文を使う。
    pub(crate) fn message_key(&self) -> String {
        let leaf = match self.message {
            Some(leaf) => leaf,
            None if self.args.iter().any(|(k, _)| k == "index") => "chain",
            None => "message",
        };
        format!("ui.confirm.{}.{leaf}", self.name)
    }
}

/// 未保存の確認の選択肢 (既定は保存)。
pub(crate) const UNSAVED_CHOICES: [ChoiceDef; 2] = [
    ChoiceDef {
        id: "save",
        accel: Some('s'),
        destructive: false,
    },
    ChoiceDef {
        id: "discard",
        accel: Some('d'),
        destructive: true,
    },
];

impl EditorState {
    /// `doc_id` が dirty なら確認を出して `true`。保存の後続は保存した文書に属するので、アクティブ文書ではなく文書を指す。
    pub(crate) fn confirm_doc_if_dirty(
        &mut self,
        doc_id: DocumentId,
        name: &'static str,
        cont: Continuation,
    ) -> bool {
        let Some(doc) = self.document(doc_id) else {
            return false;
        };
        if !doc.is_dirty() {
            return false;
        }
        let path = doc
            .path
            .as_ref()
            .map(|p| p.display())
            .unwrap_or_else(|| self.untitled_label(doc));
        // 途中まで読んだ標準入力の文書は、名前の後ろに「(途中まで {size})」を足す (03 §9.2.2 の「`LoadIncomplete` の外し方」)
        let path = match self.partial_size(doc_id) {
            Some(size) => {
                let suffix = self.catalog().render(
                    keys::UI_CONFIRM_UNSAVED_PARTIAL_SUFFIX,
                    &[("size", &size)],
                    &|_| None,
                );
                format!("{path} {suffix}")
            }
            None => path,
        };
        let mut args = vec![("path".to_owned(), path)];
        // 終了の連鎖で尋ねる文書が 2 件以上なら、何件目かを前置する
        if cont == Continuation::Quit
            && let Some((index, total)) = self.quit_chain_position()
        {
            args.push(("index".to_owned(), index.to_string()));
            args.push(("total".to_owned(), total.to_string()));
        }
        self.set_overlay(Some(Overlay::Confirm(Box::new(ConfirmState {
            name,
            args,
            choices: UNSAVED_CHOICES.to_vec(),
            details: Vec::new(),
            default: 0,
            focused: 0,
            message: None,
            action: ConfirmAction::Unsaved(cont),
        }))));
        self.mark_dirty_render();
        true
    }

    /// 終了の連鎖で尋ねる文書が 2 件以上のときの (何件目, 総数)。1 件だけ・連鎖の外なら `None`。
    pub(crate) fn quit_chain_position(&self) -> Option<(usize, usize)> {
        let chain = self.ui.quit_chain.as_ref().filter(|c| c.total() >= 2)?;
        Some((chain.done + 1, chain.total()))
    }

    /// 確認ダイアログを出す (種類は `action`)。
    pub(crate) fn open_confirm(&mut self, c: ConfirmState) {
        self.set_overlay(Some(Overlay::Confirm(Box::new(c))));
        self.mark_dirty_render();
    }

    pub(super) fn choose(&mut self, choice: usize) -> CommandResult {
        let Some(Overlay::Confirm(c)) = self.take_overlay() else {
            return CommandResult::Rejected(RejectReason::NotAvailable);
        };
        self.mark_dirty_render();
        // キャンセル (最後の選択肢): データを変えない
        if choice >= c.cancel_index() {
            // 上書きの確認の `Esc` は確認だけを閉じて名前の入力に戻る (04 §7.5。後続も保つ)
            if let ConfirmAction::SaveAsOverwrite(ask) = c.action {
                return self.choose_save_as_overwrite(*ask, None);
            }
            // 進めるのを保留した終了もやめる (`Enter` でキャンセルを選んでも `Esc` と同じ)
            self.stop_held_quit();
            // ほかの確認のキャンセルは後続を捨てる。後続が終了なら、終了そのものが止まる (終了の連鎖の破棄の印もすべて
            // 無効になる。文書は元のまま。03 §9.7 の「終了が止まるとき」、§9.8 の「キャンセル」)
            self.abandon(c.action.cont());
            match &c.action {
                // 保存の連鎖の確認のキャンセルは中止 (03 §9.7 の「中止」): 保存の失敗 (`AfterFailure`)・保存の前の確認
                // (`PreConfirm`)・外部変更・原子的置換不可・ハードリンク・バックアップなし・ダングリングのリンク・読み取り専用を
                // 解除して保存。`info.save.aborted` を出し、保存時の変換が本文に残っていれば付記する (03 §9.3.1 の SVT-8)
                ConfirmAction::SaveFailed(crate::io::save::SaveFailedAsk { doc, path, .. })
                | ConfirmAction::DanglingLink(crate::io::save::SaveFailedAsk {
                    doc, path, ..
                })
                | ConfirmAction::Lossy(crate::io::open::LossyAsk { doc, path, .. })
                | ConfirmAction::ClearReadOnly(crate::io::open::LossyAsk { doc, path, .. })
                | ConfirmAction::Fallback(crate::io::save::FallbackAsk { doc, path, .. }) => {
                    self.notify_save_aborted(*doc, Some(path));
                }
                ConfirmAction::Open(ask) => self.open_aborted(ask),
                ConfirmAction::Unmappable(ask) | ConfirmAction::UnmappableReplace { ask, .. } => {
                    self.unmappable_cancelled(ask)
                }
                ConfirmAction::EscapeMerge(ask) => self.escape_merge_cancelled(ask),
                // 未保存の確認 (`AskUnsaved`) のキャンセルは `info.save.aborted` を出さない (取り消したのは終了・閉じる・
                // 開き直しで、保存は始めていない。03 §9.7 の「中止」の行の例外)
                _ => {}
            }
            return CommandResult::Done;
        }
        let id = c.choices[choice].id;
        match c.action {
            ConfirmAction::Unsaved(Continuation::Quit) => match choice {
                0 => self.quit_save_head(),
                _ => self.quit_discard_head(),
            },
            // 保存の後続は保存する文書に属する (アクティブ文書とは限らない、03 §9.8)
            ConfirmAction::Unsaved(
                cont @ (Continuation::Close(doc) | Continuation::Reopen(doc, _)),
            ) => match choice {
                0 => self.save_doc_then(doc, cont),
                _ => self.run_continuation(cont),
            },
            ConfirmAction::Notice => CommandResult::Done,
            ConfirmAction::Fallback(ask) => self.choose_fallback(ask, choice),
            ConfirmAction::Lossy(ask) => self.choose_lossy(ask, choice),
            ConfirmAction::ClearReadOnly(ask) => self.choose_clear_readonly(ask, choice),
            ConfirmAction::DanglingLink(ask) => self.create_link_target(ask),
            ConfirmAction::ExternalModified { doc, stamp } => {
                self.choose_external_modified(doc, stamp, choice)
            }
            ConfirmAction::ExternalDeleted(doc) => self.choose_external_deleted(doc, choice),
            ConfirmAction::SaveFailed(ask) => self.choose_save_failed(ask, id),
            ConfirmAction::Open(ask) => self.choose_open(ask, id),
            ConfirmAction::Reload(doc) => self.start_reload(doc),
            ConfirmAction::SwapRecovery {
                entry,
                doc,
                revision,
            } => self.choose_swap_recovery(*entry, doc, revision, id),
            ConfirmAction::Leftover(l) => self.choose_leftover(*l, id),
            ConfirmAction::QuitSaving => self.choose_quit_saving(id),
            ConfirmAction::Unmappable(ask) => self.choose_unmappable(ask, id),
            ConfirmAction::EscapeMerge(ask) => self.choose_escape_merge(*ask),
            ConfirmAction::ReleaseInvalidBytes(doc) => self.choose_release_invalid_bytes(doc, id),
            ConfirmAction::StdinStop(doc) => self.choose_stdin_stop(doc, id),
            ConfirmAction::StdinLoading { doc, cont } => self.choose_stdin_loading(doc, cont, id),
            ConfirmAction::UnmappableReplace {
                ask,
                changes,
                revision,
            } => self.apply_replacement_and_save(ask, changes, revision),
            ConfirmAction::SaveAsOverwrite(ask) => self.choose_save_as_overwrite(*ask, Some(id)),
        }
    }

    /// 破棄または保存の後に続ける操作を実行する。
    pub(crate) fn run_continuation(&mut self, cont: Continuation) -> CommandResult {
        match cont {
            Continuation::Reopen(doc, enc) => self.start_reopen(doc, enc),
            Continuation::Close(doc) => self.close_buffer(doc),
            Continuation::Quit => {
                self.push_effect(Effect::Quit {
                    code: self.ui.quit_code,
                    rescue: QuitRescue::None,
                    stderr: Vec::new(),
                });
                CommandResult::Done
            }
        }
    }

    /// 終了する。dirty な文書があれば、全部について確認する終了の連鎖に入る (03 §9.8)。終了コードは 0 (07 §18.4)。
    pub fn request_quit(&mut self) -> CommandResult {
        self.request_quit_with(0)
    }

    /// `app.quit_with_error`: 保存せずに、終了コード 4 で終わる (07 §18.4)。確認は `app.quit` と同じで、
    /// dirty な文書があれば終了の連鎖 (保存 / 破棄 / キャンセル、FR-107) に入り、済んだら終了コード 4 で終わる。
    pub fn request_quit_with_error(&mut self) -> CommandResult {
        self.request_quit_with(EXIT_QUIT_WITH_ERROR)
    }

    /// 終了コード `code` で終了する要求。「保存を中止して終了」の最中は、その終了コードを変えない。
    ///
    /// spec: 03 §9.7, 03 §9.8
    fn request_quit_with(&mut self, code: u8) -> CommandResult {
        if self.ui.quit_abort.is_some() {
            // 中止して終了の最中: 終了は取り消せない
            return CommandResult::Done;
        }
        // 保存の連鎖の確認・入力の表示中と、名前を付けて保存の照合・置換の一覧の作成の間は無視する (03 §9.7 の全状態の
        // 遷移表)。無視した要求では終了コードも終了の連鎖も変えない (前の `app.quit_with_error` の終了コードを保つ)
        if self.ignore_quit_while_asking() || self.ignore_quit_while_chain_waits() {
            return CommandResult::Done;
        }
        self.ui.quit_code = code;
        // 終了が止まる各点で連鎖を捨てている (`stop_quit`) ので、終了を運ぶもの無しに連鎖だけが残ることは無い。実装の誤りで
        // 残っていたときの受け止め: 破棄の印を次の終了に持ち越さない (03 §9.8 の「連鎖の中止の後の印」)
        if !self.quit_carried() {
            debug_assert!(
                self.ui.quit_chain.is_none(),
                "終了を運ぶものが無いのに終了の連鎖が残っている"
            );
            self.ui.quit_chain = None;
        }
        // 保存ジョブ・退避先への書込の実行中は、その完了を待つ (03 §9.7 (f))
        if let Some(r) = self.quit_while_saving(true) {
            return r;
        }
        self.begin_quit()
    }

    /// `app.save_and_quit`: 表示中の文書を保存し (`file.save`)、成功したら終了する (`app.quit`。07 §18.6)。
    /// 保存は終了の連鎖の「保存」と同じ経路で、無題・読み取り専用の文書は名前を尋ね、保存が失敗・キャンセルされたら
    /// 終了しない。保存の後は `app.quit` と同じで、ほかに dirty な文書があれば終了の連鎖で確認する。
    /// 表示中の文書が dirty でなければ、保存せずに `app.quit` と同じ終了へ進む。終了コードは 0。
    ///
    /// spec: 03 §9.7, 07 §18.6
    pub fn request_save_and_quit(&mut self) -> CommandResult {
        if self.ui.quit_abort.is_some() {
            return CommandResult::Done;
        }
        let Some(doc) = self
            .active_document()
            .filter(|d| self.document(*d).is_some_and(|d| d.is_dirty()))
        else {
            return self.request_quit();
        };
        // `app.quit` と同じ無視に加えて、表示中の文書を退避先に書いている間も無視する (2 つ目の保存を始めない。03 §9.7 の
        // 「待つ状態の文書の、後続のある保存」)。終了コードと進んでいる終了を変える前に判定する
        if self.ignore_quit_while_asking()
            || self.ignore_quit_while_chain_waits()
            || self.ignore_while_writing_recovery(doc)
        {
            return CommandResult::Done;
        }
        self.ui.quit_code = 0;
        // 連鎖の途中の (前の終了の) 状態は持ち越さない。保存の成功後に、連鎖を作り直して残りを確かめる
        self.ui.quit_chain = None;
        self.save_doc_then_from(
            doc,
            Continuation::Quit,
            crate::command::ids::APP_SAVE_AND_QUIT,
        )
    }

    /// 終了の前に答える確認・入力 (`asking_before_quit`) を表示していれば、終了の要求を無視して、先に答えるよう
    /// `info.quit.answer_first` で示し、`true` を返す (03 §9.7 の全状態の遷移表の `app.quit` の列。確認・入力はそのまま
    /// 残す)。パレットなどほかのオーバーレイでは `false`。
    ///
    /// spec: 03 §9.7
    fn ignore_quit_while_asking(&mut self) -> bool {
        if !self.asking_before_quit() {
            return false;
        }
        self.show_message(MessageLevel::Info, keys::INFO_QUIT_ANSWER_FIRST, &[]);
        true
    }

    /// 終了の前に答える確認・入力 (保存の連鎖のものと、開くときの確認・その文字コードの入力) を表示しているか (外からは
    /// 試験用)。
    ///
    /// spec: 03 §9.7
    #[doc(hidden)]
    pub fn asking_before_quit(&self) -> bool {
        self.ui
            .overlay
            .as_ref()
            .is_some_and(|o| o.is_save_chain() || o.open_ask().is_some())
    }

    /// 保存の結果で出した、終了を運ぶ確認の文書 (03 §9.7 の「終了が止まるとき」)。
    pub(crate) fn quit_asking_doc(&self) -> Option<DocumentId> {
        match &self.ui.overlay {
            Some(Overlay::Confirm(c)) if c.action.cont() == Some(&Continuation::Quit) => {
                c.action.failed_save_doc()
            }
            _ => None,
        }
    }

    /// ジョブ `job` に後続 `cont` を付ける。後続が終了のものは、閉じる・開き直しで置き換えずに終了を保つ (終了は文書を
    /// 閉じることも含む。03 §9.7 の「後続が終了の保存に、ほかの後続を付けるとき」、Issue #665)。
    ///
    /// spec: 03 §9.7
    pub(crate) fn attach_continuation(&mut self, job: JobId, cont: Continuation) {
        if self.ui.continuations.get(&job) != Some(&Continuation::Quit) {
            self.ui.continuations.insert(job, cont);
        }
    }

    /// 文書 `doc` の保存を求められた: 終了の連鎖の「破棄」の答えを取り消す (保存が失敗・中止で終わっても、尋ね直さずに
    /// 終了しない)。
    ///
    /// spec: 03 §9.8
    pub(crate) fn forget_discard_mark(&mut self, doc: DocumentId) {
        if let Some(chain) = self.ui.quit_chain.as_mut() {
            chain.discarded.retain(|(d, _)| *d != doc);
        }
    }

    /// 全部の文書の「破棄」の答えを取り消す (全保存)。
    ///
    /// spec: 03 §9.8
    pub(crate) fn forget_discard_marks(&mut self) {
        if let Some(chain) = self.ui.quit_chain.as_mut() {
            chain.discarded.clear();
        }
    }

    /// 進めるのを保留した終了 (`quit_resume`) をやめて知らせる。保留していなければ何もしない。
    ///
    /// spec: 03 §9.7
    pub(super) fn stop_held_quit(&mut self) {
        if self.ui.quit_resume {
            self.stop_quit();
            self.show_message(MessageLevel::Info, keys::INFO_QUIT_STOPPED, &[]);
        }
    }

    /// 終了を運ぶ確認・入力を表示しているか (外からは試験用)。
    #[doc(hidden)]
    pub fn overlay_carries_quit(&self) -> bool {
        self.ui.overlay.as_ref().is_some_and(Overlay::carries_quit)
    }

    /// 終了を運ぶものがあるか: 後続が終了の保存・退避の書込・照合・置換・標準入力の読込・確認・入力、保存中の終了の待ち、
    /// 進めるのを保留した終了、「保存を中止して終了」。無ければ、終了の連鎖 (`quit_chain`) も無い (不変条件、03 §9.7 の
    /// 「終了が止まるとき」)。外からは試験用。
    ///
    /// spec: 03 §9.7
    #[doc(hidden)]
    pub fn quit_carried(&self) -> bool {
        let quit = |c: Option<&Continuation>| c == Some(&Continuation::Quit);
        self.ui.quit_abort.is_some()
            || self.ui.quit_wait.is_some()
            || self.ui.quit_resume
            || self.overlay_carries_quit()
            || self.ui.continuations.values().any(|c| quit(Some(c)))
            || self.io.stdin_conts.iter().any(|(_, c)| quit(Some(c)))
            || self
                .io
                .held_save_as
                .iter()
                .any(|(a, _)| quit(a.cont.as_ref()))
            || self.io.pending.values().any(|p| match p {
                Pending::SaveAsTarget(a) => quit(a.cont.as_ref()),
                Pending::ReplaceUnmappable { ask, .. } => quit(ask.cont.as_ref()),
                _ => false,
            })
    }

    /// 終了の連鎖の状態と、終了を運ぶものが食い違っていないか (試験用。03 §9.7 の「終了が止まるとき」の不変条件)。
    #[doc(hidden)]
    pub fn quit_state_consistent(&self) -> bool {
        self.ui.quit_chain.is_none() || self.quit_carried()
    }

    /// 後続 `cont` を行わずに捨てる。終了なら、終了そのものを止める (`stop_quit`)。
    ///
    /// spec: 03 §9.7
    pub(crate) fn abandon(&mut self, cont: Option<&Continuation>) {
        if cont == Some(&Continuation::Quit) {
            self.stop_quit();
        }
    }

    /// 終了が止まった: 終了の状態を全部捨てる (03 §9.7 の「終了が止まるとき」)。ほかの文書の保存・照合・置換・読込・確認に
    /// 付いた終了の後続を外し (ジョブは取り消さず、単独の保存として続ける)、終了の連鎖 (破棄の印を含む) と保存中の終了の
    /// 待ちを捨てる。`ui.confirm.quit_saving` が出ていれば閉じる。「保存を中止して終了」を選んだ後は止めない。
    ///
    /// spec: 03 §9.7, 03 §9.8
    pub(crate) fn stop_quit(&mut self) {
        if self.ui.quit_abort.is_some() {
            return;
        }
        self.ui.quit_chain = None;
        self.ui.quit_wait = None;
        self.ui.quit_resume = false;
        self.ui
            .continuations
            .retain(|_, c| *c != Continuation::Quit);
        self.io
            .stdin_conts
            .retain(|(_, c)| *c != Continuation::Quit);
        for (ask, _) in &mut self.io.held_save_as {
            drop_quit(&mut ask.cont);
        }
        for p in self.io.pending.values_mut() {
            match p {
                Pending::SaveAsTarget(ask) => drop_quit(&mut ask.cont),
                Pending::ReplaceUnmappable { ask, .. } => drop_quit(&mut ask.cont),
                _ => {}
            }
        }
        let close = match &mut self.ui.overlay {
            Some(Overlay::Confirm(c)) => {
                if let Some(cont) = c.action.save_cont_mut() {
                    drop_quit(cont);
                }
                // 終了そのものを尋ねる確認は、答える意味が無くなった
                matches!(c.action, ConfirmAction::QuitSaving)
                    || c.action.cont() == Some(&Continuation::Quit)
            }
            Some(Overlay::Prompt(PromptState {
                kind: PromptKind::SaveAs { then, .. },
                ..
            })) => {
                drop_quit(then);
                false
            }
            _ => false,
        };
        if close {
            self.take_overlay();
        }
        self.mark_dirty_render();
    }

    /// 保存中の待ちを済ませた後の終了の入口: dirty な全文書の確認 (終了の連鎖) へ進む。
    fn begin_quit(&mut self) -> CommandResult {
        let remaining = self.quit_targets(&[]);
        self.ui.quit_chain = Some(QuitChain {
            remaining,
            discarded: Vec::new(),
            done: 0,
        });
        self.advance_quit_chain()
    }

    /// 確認が要る文書。dirty な全文書 (と、1 バイト以上読んだ読込中の標準入力の文書。03 §9.8 の例外) から、破棄の印が
    /// 有効なもの (Revision が変わっていない) を除く。
    /// アクティブな文書を先頭に、残りは開いた順。
    fn quit_targets(&self, discarded: &[(DocumentId, Revision)]) -> Vec<DocumentId> {
        let mut ids: Vec<DocumentId> = self
            .docs
            .documents
            .iter()
            .filter(|(id, d)| {
                (d.is_dirty() || self.stdin_loading_with_bytes(**id))
                    && !discarded.contains(&(**id, d.revision()))
            })
            .map(|(id, _)| *id)
            .collect();
        if let Some(i) = self
            .active_document()
            .and_then(|a| ids.iter().position(|d| *d == a))
        {
            let active = ids.remove(i);
            ids.insert(0, active);
        }
        ids
    }

    /// 終了を進めるのを待つ理由があるか: 終了の前に答えるほかの確認・入力を表示している、名前を付けて保存の照合・置換の一覧を
    /// 待っている (03 §9.7 の「終了を進める前に待つもの」)。
    fn quit_advance_blocked(&self) -> bool {
        self.asking_before_quit()
            || self.save_as_checking(None).is_some()
            || self
                .io
                .pending
                .values()
                .any(|p| matches!(p, Pending::ReplaceUnmappable { .. }))
    }

    /// 進めるのを保留した終了を、待つ理由が片付いていれば進める (Editor が状態を変える呼出しの最後に呼ぶ)。オーバーレイが
    /// 出ている間は待つ。
    ///
    /// spec: 03 §9.7
    pub(crate) fn resume_quit(&mut self) {
        if self.ui.quit_resume && self.ui.overlay.is_none() && !self.quit_advance_blocked() {
            self.advance_quit_chain();
        }
    }

    /// 終了の連鎖を次へ進める: 次の dirty な文書をアクティブにして確認を出す。全部済んで、確認の間に変わった文書も無ければ
    /// 終了する。終了が進む経路はすべてここを通る。保存ジョブ・退避の書込が残っていれば、終了の後続を付けて待つ。ほかの保存の
    /// 連鎖の確認・入力などがあれば保留する (03 §9.7 の「終了を進める前に待つもの」)。
    ///
    /// spec: 03 §9.7, 03 §9.8
    pub(crate) fn advance_quit_chain(&mut self) -> CommandResult {
        self.ui.quit_resume = false;
        if let Some(r) = self.quit_while_saving(false) {
            return r;
        }
        if self.quit_advance_blocked() {
            self.ui.quit_resume = true;
            return CommandResult::Done;
        }
        let Some(mut chain) = self.ui.quit_chain.take() else {
            return self.begin_quit();
        };
        // 保存して clean になった・閉じた文書は済んだものとして外す
        while let Some(&head) = chain.remaining.first() {
            if self.document(head).is_some_and(|d| d.is_dirty())
                || self.stdin_loading_with_bytes(head)
            {
                break;
            }
            chain.remaining.remove(0);
            chain.done += 1;
        }
        if chain.remaining.is_empty() {
            // 保存中の編集・破棄の印の後の編集を見落とさない (編集を捨てない)
            chain.remaining = self.quit_targets(&chain.discarded);
            if chain.remaining.is_empty() {
                return self.run_continuation(Continuation::Quit);
            }
        }
        let head = chain.remaining[0];
        self.ui.quit_chain = Some(chain);
        self.activate_document(head);
        // 読込中の標準入力の文書は、FR-107 の確認の前に、ここまでで開くか捨てるかを尋ねる (03 §9.2.2 の「閉じる・終了」)
        if !self.confirm_stdin_loading(head, Continuation::Quit) {
            self.confirm_doc_if_dirty(head, "unsaved", Continuation::Quit);
        }
        CommandResult::Done
    }

    /// 終了の連鎖で「破棄」の印が付いた文書か (Revision は問わない。読込中の標準入力の文書の Revision は読み終えるまで
    /// 変わらない)。保存を中止して終了で、その文書の読込を待たずに捨てるかの判定に使う (03 §9.7 (f) 3)。
    pub(crate) fn quit_discarded(&self, doc: DocumentId) -> bool {
        self.ui
            .quit_chain
            .as_ref()
            .is_some_and(|c| c.discarded.iter().any(|(d, _)| *d == doc))
    }

    /// 連鎖の確認中の文書。
    fn quit_head(&self) -> Option<DocumentId> {
        self.ui.quit_chain.as_ref()?.remaining.first().copied()
    }

    /// 終了の連鎖で「保存」: 確認中の文書を保存し、成功したら次へ進む。
    fn quit_save_head(&mut self) -> CommandResult {
        match self.quit_head() {
            Some(doc) => self.save_doc_then(doc, Continuation::Quit),
            None => CommandResult::Rejected(RejectReason::NoTarget),
        }
    }

    /// 終了の連鎖で「破棄」: 内容は残して印だけ付け、次へ進む。
    pub(crate) fn quit_discard_head(&mut self) -> CommandResult {
        if let Some(chain) = self.ui.quit_chain.as_mut()
            && !chain.remaining.is_empty()
        {
            let doc = chain.remaining.remove(0);
            chain.done += 1;
            if let Some(d) = self.docs.documents.get(&doc) {
                chain.discarded.push((doc, d.revision()));
            }
        }
        self.advance_quit_chain()
    }
}
