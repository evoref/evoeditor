//! 閉じた文書の控え (docs/03 §9.2 の閉じる手順 (a)・§9.7.1、Issue #708・#709)。
//!
//! 保存・退避先への書込が終わっていない文書を閉じたら、終わるまで文書ごと控えに持つ (本文は rope の共有で、複製しない)。
//! 保存に成功したら放し、失敗したら退避先に書く。退避も失敗したら、写しはこの控えだけなので、文書を開き直す
//! (見えない公開物として残さず、普通の変更ありの文書に戻す)。
//!
//! spec: 03 §9.7.1

use eve_view::{DocumentId, EditorEvent, MessageLevel};

use crate::document::Document;
use crate::editor::state::EditorState;
use crate::io::error_keys::reason_label;
use crate::io::fs::TargetTouch;
use crate::io::fspath::FsPath;
use crate::io::pending::Pending;
use crate::io::save_abort::SuspectSave;
use crate::io::snapshot::SnapshotScope;
use crate::jobs::{JobError, JobKind, JobResult, SaveStrategy};
use crate::ui_model::keys;

/// 閉じた文書の控え。
pub(crate) struct ClosingDoc {
    /// 閉じた文書 (Undo 履歴を含む)。
    pub doc: Document,
    /// 内容がディスクに無い (閉じた時点で緊急退避の対象だった、またはその後の保存の失敗で元のファイルを信じられなくなった)。
    pub unsaved: bool,
}

/// 保存の失敗 `err` が保存先に触れたか (03 §9.7.1 の (a) の表)。触れた・分からないなら、元のファイルが元の内容のまま
/// (または新しい内容) と言えない。
///
/// spec: 03 §9.7.1
pub(crate) fn target_touch(err: &JobError) -> TargetTouch<'_> {
    match err {
        JobError::Fs(e) => e.target_touch(),
        // どの段で止まったかが分からない
        JobError::Panic | JobError::OutOfMemory { .. } => TargetTouch::Unknown,
        // 何も書いていない。新しい種類は、ここで扱いを決める (ワイルドカードを使わない)
        JobError::Cancelled | JobError::VerifyFailed => TargetTouch::Untouched,
    }
}

impl EditorState {
    /// 文書 `doc` の保存の結果が届いた (どの経路の保存でも 1 回だけ呼ぶ)。元のファイルを信じられなくなる失敗なら、文書を
    /// 変更ありにする: 保存点を無くし (Undo / Redo で戻らない)、終了の連鎖の「破棄」の答えを取り消す。
    /// 保存先 `path` とバックアップのパスは、この後の中止の知らせのために文書に覚える (`save_abort.rs`)。
    ///
    /// spec: 03 §9.7.1, 03 §9.7
    pub(crate) fn note_save_result(&mut self, doc: DocumentId, path: &FsPath, r: &JobResult) {
        // 直接上書きの書込中の公開物 (変更なしの文書のもの) も見直す
        self.mark_snapshot_update(doc);
        let JobResult::Failed { err } = r else {
            return;
        };
        let backup = match target_touch(err) {
            TargetTouch::Untouched => return,
            TargetTouch::Touched { backup } => backup,
            TargetTouch::Unknown => None,
        };
        if let Some(d) = self.docs.documents.get_mut(&doc) {
            d.clear_save_point();
            SuspectSave::note(&mut d.suspect_saves, path, backup);
        } else if let Some(c) = self.io.closing.get_mut(&doc) {
            c.doc.clear_save_point();
            SuspectSave::note(&mut c.doc.suspect_saves, path, backup);
            c.unsaved = true;
        }
        self.forget_discard_mark(doc);
        self.mark_dirty_render();
    }

    /// 文書 `doc` に直接上書きしているジョブがある (元のファイルは書きかけかもしれない)。
    pub(crate) fn saving_in_place(&self, doc: DocumentId) -> bool {
        self.io.pending.values().any(|p| {
            matches!(
                p,
                Pending::Save { doc: d, strategy: SaveStrategy::InPlace { .. }, .. } if *d == doc
            )
        })
    }

    /// 閉じた文書の保存の結果が届いた: 成功したか、内容がディスクに残っていれば控えを放す。そうでなければ、内容を失わない
    /// よう退避先に書く (閉じた文書なので確認は出さない。書いた場所は `finish_write_recovery` のメッセージで示す)。
    ///
    /// spec: 03 §9.2, 03 §9.7.1
    pub(crate) fn release_closing(&mut self, doc: DocumentId, path: &FsPath, saved: bool) {
        // 「中止して終了」の最中は控えを残し、緊急退避が書く (退避先への書込を別に始めない)
        if self.documents_contains(doc) || (!saved && self.ui.quit_abort.is_some()) {
            return;
        }
        if saved || !self.io.closing.get(&doc).is_some_and(|c| c.unsaved) {
            self.forget_closing(doc);
            return;
        }
        // 失敗: 退避先への書込が終わるまで、公開物は緊急退避に残す。公開物を作れなければ、退避の失敗と同じに開き直す (黙って
        // 戻ると、控えと内容が誰にも扱われないまま残る)
        let Some(snapshot) = self.rescue_snapshot(doc, SnapshotScope::Any) else {
            self.reopen_closed(doc, path, "no snapshot");
            return;
        };
        let job = self.jobs.spawn(
            Some(doc),
            snapshot.revision,
            JobKind::WriteRecovery {
                doc: std::sync::Arc::new(snapshot),
            },
        );
        self.io.pending.insert(
            job,
            Pending::WriteRecovery {
                doc,
                path: path.clone(),
                release: Some(doc),
            },
        );
    }

    /// 閉じた文書の退避先への書込の結果 `r` が届いた。書けたか、内容がディスクに残っていれば控えを放す。写しが控えだけなら、
    /// 文書を開き直して知らせ、`true` を返す。「中止して終了」を選んだ後は、終了が確定した後も控えを残す (書けていても緊急
    /// 退避がもう一度書き、その場所を終了時に知らせる)。
    ///
    /// spec: 03 §9.7, 03 §9.7.1
    pub(crate) fn finish_closing_recovery(
        &mut self,
        doc: DocumentId,
        path: &FsPath,
        r: &JobResult,
    ) -> bool {
        if self.ui.quit_abort.is_some() {
            return false;
        }
        if let JobResult::Failed { err } = r
            && self.io.closing.get(&doc).is_some_and(|c| c.unsaved)
        {
            self.reopen_closed(doc, path, &reason_label(err));
            return true;
        }
        self.forget_closing(doc);
        false
    }

    /// 控えがあるなら、その文書の保存か退避先への書込が終わっていない (試験用。03 §9.7.1 の「控えの不変条件」)。「保存を中止
    /// して終了」を選んだ後は、緊急退避のために残す。
    #[doc(hidden)]
    pub fn closing_consistent(&self) -> bool {
        self.ui.quit_abort.is_some()
            || self.io.closing.keys().all(|doc| {
                self.io.pending.values().any(|p| {
                matches!(
                    p,
                    Pending::Save { doc: d, .. } | Pending::WriteRecovery { doc: d, .. } if d == doc
                )
            })
            })
    }

    fn forget_closing(&mut self, doc: DocumentId) {
        self.io.closing.remove(&doc);
        self.mark_snapshot_update(doc);
    }

    fn documents_contains(&self, doc: DocumentId) -> bool {
        self.docs.documents.contains_key(&doc)
    }

    /// 控えの文書を、同じ ID の変更ありの文書として一覧に戻す (表示は切り替えない)。同じファイルの文書を既に開き直していれば、
    /// 二重に開かないよう、元のパスを外した無題の文書にする。
    ///
    /// spec: 03 §9.7.1
    fn reopen_closed(&mut self, id: DocumentId, path: &FsPath, reason: &str) {
        let Some(ClosingDoc { mut doc, .. }) = self.io.closing.remove(&id) else {
            return;
        };
        doc.clear_save_point();
        // 読込は閉じたときにやめている (読込中のまま戻すと、編集も保存もできない)
        doc.load_state = crate::document::LoadState::Ready;
        let taken = self.docs.documents.values().any(|d| {
            (d.path.is_some() && d.path == doc.path)
                || d.identity_ref().same_file(doc.identity_ref())
        });
        if taken {
            doc.detach_from_file();
            doc.untitled_no = Some(self.docs.next_untitled);
            self.docs.next_untitled = self.docs.next_untitled.saturating_add(1);
        }
        doc.display = self.display_settings();
        let name = match &doc.path {
            Some(p) => p.display(),
            None => self.untitled_label(&doc),
        };
        self.docs.documents.insert(id, doc);
        self.settle_language(id);
        self.add_view(id);
        self.push_event(EditorEvent::DocumentOpened { doc: id });
        self.watch_sync_doc(id);
        self.mark_snapshot_update(id);
        self.sync_tab_line();
        self.mark_dirty_render();
        self.show_message(
            MessageLevel::Error,
            keys::MSG_SAVE_RECOVERY_FAILED_REOPENED,
            &[
                ("path", &path.display()),
                ("reason", reason),
                ("name", &name),
            ],
        );
    }
}
