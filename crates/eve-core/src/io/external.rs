//! 外部変更の確認 (FR-117、docs/03 §9.5 の「M9d の実装」): フォーカス復帰 (`InputEvent::Focus(true)`) と
//! `file.check_external_changes`。表示中の文書のメタ情報をジョブで取り、読んだ (書いた) ときの Stamp と比べる。

use eve_view::{DocumentId, MessageLevel};

use crate::FsPath;
use crate::command::ids;
use crate::command::{
    CommandCtx, CommandKind, CommandRegistry, CommandResult, Permission, RejectReason,
};
use crate::document::LoadState;
use crate::editor::state::EditorState;
use crate::io::error_keys::fs_reason;
use crate::io::file::same_on_disk;
use crate::io::fs::FsErrorKind;
use crate::io::pending::Pending;
use crate::jobs::{JobError, JobKind, JobResult, MetaPurpose};
use crate::ui_model::keys;
use crate::ui_model::overlay::{ChoiceDef, ConfirmAction, ConfirmState};
use eve_config::ExternalChangePolicy;

impl EditorState {
    /// フォーカス復帰。設定が `never` でなく、オーバーレイが出ていなければ表示中の文書を確かめる。
    pub(crate) fn on_focus_gained(&mut self) {
        if self.config().reload_on_external_change == ExternalChangePolicy::Never
            || !self.overlay_name().is_empty()
        {
            return;
        }
        // その文書のジョブ (監視の照合など) の間は、終わってから確かめ直す (黙って飛ばさない。03 §9.5.1 の WATCH-8 の (b))
        if let Some(doc) = self.active_document()
            && self.doc_has_job(doc)
        {
            self.defer_focus_check(doc);
            return;
        }
        self.start_external_check(false);
    }

    /// 表示中の文書の外部変更の確認ジョブを投入する。パスが無い・読込中・その文書のジョブがある間は投入しない。
    fn start_external_check(&mut self, explicit: bool) -> CommandResult {
        let Some(doc_id) = self.active_document() else {
            return CommandResult::Rejected(RejectReason::NoTarget);
        };
        let busy = self.doc_has_job(doc_id);
        let Some(doc) = self.docs.documents.get(&doc_id) else {
            return CommandResult::Rejected(RejectReason::NoTarget);
        };
        let Some(path) = doc.path.clone() else {
            return CommandResult::Rejected(RejectReason::NotAvailable);
        };
        if busy || doc.load_state != LoadState::Ready {
            return CommandResult::Rejected(RejectReason::NotAvailable);
        }
        let job = self.jobs.spawn(
            Some(doc_id),
            doc.revision(),
            JobKind::Metadata {
                path,
                purpose: MetaPurpose::ExternalCheck,
                known_ids: Vec::new(),
            },
        );
        self.io.pending.insert(
            job,
            Pending::ExternalCheck {
                doc: doc_id,
                explicit,
            },
        );
        CommandResult::Pending(job)
    }

    /// 確認の結果。変わっていなければ何もしない (コマンドなら知らせる)。変わっていれば、dirty でなく既定の設定なら再読込し、
    /// そうでなければ尋ねる。削除されていれば「新規として保持 / 閉じる」を尋ねる。
    ///
    /// spec: 03 §9.5
    pub(crate) fn finish_external_check(
        &mut self,
        doc_id: DocumentId,
        explicit: bool,
        r: JobResult,
    ) {
        // 届くまでに文書を切り替えた・確認などが出ている (フォーカス復帰): 捨てる (次の契機で確かめる)
        if self.active_document() != Some(doc_id) || (!explicit && !self.overlay_name().is_empty())
        {
            return;
        }
        let Some(doc) = self.docs.documents.get(&doc_id) else {
            return;
        };
        if doc.load_state != LoadState::Ready {
            return;
        }
        let shown = doc.path.as_ref().map(FsPath::display).unwrap_or_default();
        // 照合の後ろに並んだ保存が実行中: 結果は使わない (保存が自分で照合する。読み直すと、保存が失敗したときに内容の写しが
        // 無くなる)。フォーカス復帰は、保存が終わってから確かめ直す
        if self.save_in_progress(doc_id) {
            if explicit {
                self.message(MessageLevel::Info, keys::INFO_SAVE_IN_PROGRESS, &shown);
            } else {
                self.defer_focus_check(doc_id);
            }
            return;
        }
        let (disk, seen, dirty) = (doc.disk_stamp, doc.external_seen, doc.is_dirty());
        match r {
            JobResult::Meta { stamp, .. } => {
                if disk.is_some_and(|d| same_on_disk(&d, &stamp)) {
                    // 監視の印は外す (元の内容に戻された、03 §9.5.1 の WATCH-6)
                    if let Some(d) = self.docs.documents.get_mut(&doc_id) {
                        d.external_pending = None;
                    }
                    if explicit {
                        self.show_message(
                            MessageLevel::Info,
                            keys::INFO_EXTERNAL_UNCHANGED,
                            &[("path", &shown)],
                        );
                    }
                    return;
                }
                if !explicit && seen == Some(stamp) {
                    return;
                }
                let policy = self.config().reload_on_external_change;
                if !dirty && disk.is_some() && policy == ExternalChangePolicy::AutoIfUnmodified {
                    self.start_reload(doc_id);
                    return;
                }
                self.open_external(
                    "external_modified",
                    &shown,
                    vec![choice("reload", 'l'), choice("ignore", 'i')],
                    ConfirmAction::ExternalModified { doc: doc_id, stamp },
                );
            }
            JobResult::Failed {
                err: JobError::Fs(e),
                ..
            } if e.kind == FsErrorKind::NotFound => {
                // まだ一度も書いていない新規ファイル (「新規として保持」を選んだ文書を含む) は「削除」ではない
                if disk.is_none() {
                    if explicit {
                        self.show_message(
                            MessageLevel::Info,
                            keys::INFO_EXTERNAL_UNCHANGED,
                            &[("path", &shown)],
                        );
                    }
                    return;
                }
                self.open_external(
                    "external_deleted",
                    &shown,
                    vec![choice("keep", 'k'), choice("close", 'c')],
                    ConfirmAction::ExternalDeleted(doc_id),
                );
            }
            JobResult::Failed {
                err: JobError::Fs(e),
                ..
            } if explicit => self.show_message(
                MessageLevel::Error,
                keys::MSG_EXTERNAL_CHECK_FAILED,
                &[("path", &shown), ("reason", &fs_reason(&e))],
            ),
            _ => {}
        }
    }

    fn open_external(
        &mut self,
        name: &'static str,
        path: &str,
        choices: Vec<ChoiceDef>,
        action: ConfirmAction,
    ) {
        // 既定は 2 つ目 (無視) / 1 つ目 (新規として保持)。破壊的な選択肢 (再読込・閉じる) を既定にしない
        let default = usize::from(name == "external_modified");
        self.open_confirm(ConfirmState {
            name,
            args: vec![("path".to_owned(), path.to_owned())],
            choices,
            details: Vec::new(),
            default,
            focused: default,
            message: None,
            action,
        });
    }

    /// 「再読込 / 無視」の選択 (キャンセルは呼び側が処理済み。次のフォーカス復帰でまた尋ねる)。
    pub(crate) fn choose_external_modified(
        &mut self,
        doc: DocumentId,
        stamp: crate::FileStamp,
        choice: usize,
    ) -> CommandResult {
        if choice == 0 {
            // 変更の破棄は確認の選択で承認済み。表示中の文書でなくなっていれば何もしない
            if self.active_document() != Some(doc) {
                return CommandResult::Rejected(RejectReason::NotAvailable);
            }
            return self.start_reload(doc);
        }
        if let Some(d) = self.docs.documents.get_mut(&doc) {
            d.external_seen = Some(stamp);
            // 監視の印は、尋ねた変更のものだけを外す (尋ねている間に届いた新しい変更の印は残す、WATCH-8)
            // (オンライン専用のファイルの監視の照合は内容ハッシュを持たないので、`same_on_disk` で比べる)
            if matches!(d.external_pending,
                Some(crate::document::ExternalPending::Modified(s)) if same_on_disk(&s, &stamp))
            {
                d.external_pending = None;
            }
        }
        CommandResult::Done
    }

    /// 「新規として保持 / 閉じる」の選択。保持は文書を新規ファイル扱いにする (読んだときの Stamp を捨てる) ので、
    /// 次の保存は確認なしでファイルを作り直し (`Expect::Absent`)、フォーカス復帰でも再び尋ねない。
    pub(crate) fn choose_external_deleted(
        &mut self,
        doc: DocumentId,
        choice: usize,
    ) -> CommandResult {
        if choice == 1 {
            return self.request_close(doc);
        }
        if let Some(d) = self.docs.documents.get_mut(&doc) {
            d.disk_stamp = None;
            d.external_seen = None;
            d.external_pending = None;
        }
        CommandResult::Done
    }
}

fn choice(id: &'static str, accel: char) -> ChoiceDef {
    ChoiceDef {
        id,
        accel: Some(accel),
        destructive: id == "reload",
    }
}

fn file_check_external_changes(ctx: &mut CommandCtx<'_>) -> CommandResult {
    ctx.state.start_external_check(true)
}

pub(crate) fn register(r: &mut CommandRegistry) {
    r.add(
        ids::FILE_CHECK_EXTERNAL_CHANGES,
        CommandKind::File,
        Permission::None,
        "doc.has_path",
        file_check_external_changes,
    );
}
