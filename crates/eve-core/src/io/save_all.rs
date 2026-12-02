//! 全保存 (`file.save_all`、docs/03 §9.8、01 FR-104 AC-2)。
//!
//! dirty でパスがあり、編集できる文書を開いた順に保存する。名前の無い文書・読み取り専用の文書は飛ばす。
//! 全保存は確認を出さない: 確認が要る保存は、保存せず失敗として記録し、最後に一覧で知らせる。

use std::collections::BTreeSet;

use eve_view::{DocumentId, JobId, MessageLevel};

use crate::command::ids;
use crate::command::{
    CommandCtx, CommandKind, CommandRegistry, CommandResult, Permission, RejectReason,
};
use crate::editor::state::EditorState;
use crate::io::error_keys::{fs_reason, reason_label, save_error_key};
use crate::io::fs::Expect;
use crate::jobs::{JobError, JobResult};
use crate::ui_model::keys;
use crate::ui_model::overlay::{ChoiceDef, ConfirmAction, ConfirmState};

/// 実行中の全保存。
#[derive(Debug, Default)]
pub(crate) struct SaveAll {
    /// 結果を待っている保存ジョブ。
    jobs: BTreeSet<JobId>,
    saved: usize,
    /// 飛ばした文書 (名前が無い・読み取り専用) の数。
    skipped: usize,
    /// 保存時の変換で本文が変わって保存できた文書の数 (`info.save_all.suffix.transformed`、03 §9.3.1 の SVT-5)。
    transformed: usize,
    /// 保存できなかった文書: (パス, 理由)。
    failed: Vec<(String, String)>,
}

impl EditorState {
    fn save_all(&mut self) -> CommandResult {
        if self.io.save_all.is_some() {
            return CommandResult::Rejected(RejectReason::NotAvailable);
        }
        // 全部の保存の要求なので、終了の連鎖の「破棄」の印は (保存できずに飛ばす文書のものも) 全部外す (03 §9.8)
        self.forget_discard_marks();
        let mut batch = SaveAll::default();
        let ids: Vec<DocumentId> = self.docs.documents.keys().copied().collect();
        for id in ids {
            let Some(doc) = self.docs.documents.get(&id) else {
                continue;
            };
            if !doc.is_dirty() || self.save_in_progress(id) {
                continue;
            }
            // 置換の一覧の作成・退避先への書込を待つ文書は、2 つ目の保存を始めずに飛ばす (03 §9.7 の遷移表)
            let Some(path) = doc
                .path
                .clone()
                .filter(|_| doc.is_editable() && !self.save_chain_busy(id))
            else {
                batch.skipped += 1;
                continue;
            };
            let expected = doc.disk_stamp.map_or(Expect::Absent, Expect::Stamp);
            // 状態付きの文字コードで不正バイトを含む文書は書けない (03 §9.7 の「連鎖の開始時の拒否」)。保存せず、理由を添えて
            // 失敗の一覧に載せる (全保存は文書ごとのメッセージを出さない)
            if crate::io::save::stateful_invalid(doc, None) {
                let reason = self.message_text(keys::MSG_SAVE_ENCODING_UNSUPPORTED_ISO2022, &[]);
                let reason = match self.save_suspect_note(id, Some(&path), None) {
                    Some(note) => format!("{reason} {note}"),
                    None => reason,
                };
                batch.failed.push((path.display(), reason));
                continue;
            }
            // 書く前の確認 (保存の前の確認、03 §8.6 E2'・§8.7.1。読み取り専用を解除して保存、FR-116) が要る文書は保存しない
            let needs_readonly_ok =
                doc.attribute_released && self.io.readonly_ok != Some((id, doc.revision()));
            if (crate::io::open::preconfirm(doc, doc.format.encoding).is_some()
                && self.io.lossy_ok != Some((id, doc.revision())))
                || needs_readonly_ok
            {
                let reason = self.message_text(keys::UI_CONFIRM_SAVE_ALL_FAILED_NEEDS_CONFIRM, &[]);
                batch.failed.push((path.display(), reason));
                continue;
            }
            // 文書ごとの保存は新しい連鎖 (保存ジョブを投入する文書だけに変換を当てる、03 §9.3.1 の SVT-4 (f))
            self.begin_save_chain(id, ids::FILE_SAVE_ALL);
            match self.start_save(id, path.clone(), expected, None) {
                CommandResult::Pending(job) => {
                    batch.jobs.insert(job);
                }
                _ => batch
                    .failed
                    .push((path.display(), "unsupported".to_owned())),
            }
        }
        self.io.save_all = Some(batch);
        self.finish_save_all_if_done();
        CommandResult::Done
    }

    /// 保存ジョブ `job` の結果を全保存の 1 件として数える。全保存の保存でなければ `None`。
    /// 失敗は確認を出さずに記録して `Some(true)`、成功は `Some(false)` (通常どおり文書に反映する)。
    pub(crate) fn save_all_failed(
        &mut self,
        job: JobId,
        doc: DocumentId,
        path: &crate::FsPath,
        r: &JobResult,
    ) -> Option<bool> {
        if !self.io.save_all.as_ref()?.jobs.contains(&job) {
            return None;
        }
        // 元のファイルが退避名に移った・直接上書きの途中で失敗したときは、その場所を一覧に出す
        // (NFR-301 AC-2。docs/review/v0.3-findings.md の SAF-16)
        let shown = path.display();
        let reason = match r {
            JobResult::Failed {
                err: JobError::Fs(e),
                ..
            } => match &e.kind {
                crate::FsErrorKind::ReplacedMovedToBackup { backup } => {
                    self.message_text(save_error_key(e), &[("backup", &backup.display())])
                }
                crate::FsErrorKind::InPlaceFailed { backup: Some(b) } => self.message_text(
                    save_error_key(e),
                    &[("path", &shown), ("backup", &b.display())],
                ),
                crate::FsErrorKind::InPlaceFailed { backup: None } => {
                    self.message_text(save_error_key(e), &[("path", &shown)])
                }
                // 作りかけの空のファイルが残った: 一覧でも示す (05 §4.1 の「空の T の上への置き換え」)
                _ if matches!(e.detail, Some(crate::FsErrorDetail::EmptyFileLeft { .. })) => {
                    self.message_text(save_error_key(e), &[("path", &shown)])
                }
                _ => fs_reason(e),
            },
            JobResult::Failed { err, .. } => reason_label(err),
            JobResult::Unmappable { .. } => "unmappable".to_owned(),
            // エスケープ文字のつながり (03 §8.3.1): 確認が要るので保存しない (何も書いていない)
            JobResult::EscapeMerge { .. } => {
                self.message_text(keys::UI_CONFIRM_SAVE_ALL_FAILED_NEEDS_CONFIRM, &[])
            }
            _ => "failed".to_owned(),
        };
        // 上書き保存が権限エラーで失敗したら書込権限なしにする (FR-116 AC-3、通常の保存と同じ)。読み取り専用にすると
        // 変換を Undo で戻せなくなるので、先に戻す (03 §9.3.1 の SVT-8 の例外)
        let denied = matches!(
            r,
            JobResult::Failed { err: JobError::Fs(e), .. }
                if e.kind == crate::FsErrorKind::PermissionDenied
        ) && self
            .docs
            .documents
            .get(&doc)
            .is_some_and(|d| d.path.as_ref() == Some(path));
        if denied {
            self.revert_save_transform_before_read_only(doc);
        }
        // 元のファイルが無傷と言えないこと (03 §9.7) と、保存時の変換が本文に残ったこと (03 §9.3.1 の SVT-8) を、理由の後ろに付ける
        let err = match r {
            JobResult::Failed { err } => Some(err),
            _ => None,
        };
        let note = self.save_suspect_note(doc, Some(path), err);
        let reason = match self.save_failure_suffix(doc, note) {
            Some(suffix) => format!("{reason} {suffix}"),
            None => reason,
        };
        let transformed = self.save_transform_applied(doc);
        let batch = self.io.save_all.as_mut()?;
        batch.jobs.remove(&job);
        if matches!(r, JobResult::Saved { .. }) {
            batch.saved += 1;
            batch.transformed += usize::from(transformed);
            return Some(false);
        }
        batch.failed.push((shown, reason));
        if denied && let Some(d) = self.docs.documents.get_mut(&doc) {
            d.read_only
                .insert(crate::document::ReadOnlyReason::NoWritePermission);
            self.mark_dirty_render();
        }
        Some(true)
    }

    /// 全部の保存ジョブが終わったら 1 回だけ知らせる (失敗があれば一覧の確認)。
    pub(crate) fn finish_save_all_if_done(&mut self) {
        if self.io.save_all.as_ref().is_none_or(|b| !b.jobs.is_empty()) {
            return;
        }
        let Some(b) = self.io.save_all.take() else {
            return;
        };
        let key = match (b.saved + b.skipped + b.failed.len(), b.skipped) {
            (0, _) => keys::INFO_SAVE_ALL_NONE,
            (_, 0) => keys::INFO_SAVE_ALL_DONE,
            _ => keys::INFO_SAVE_ALL_DONE_SKIPPED,
        };
        let (saved, skipped) = (b.saved.to_string(), b.skipped.to_string());
        // 保存時の変換で本文が変わった文書があれば、要約の後ろに件数を付ける (04 §8.16)
        let suffix = (b.transformed > 0).then(|| {
            self.message_text(
                keys::INFO_SAVE_ALL_SUFFIX_TRANSFORMED,
                &[("count", &b.transformed.to_string())],
            )
        });
        self.show_message_with_suffix(
            MessageLevel::Info,
            key,
            &[("saved", &saved), ("skipped", &skipped)],
            suffix.as_deref(),
        );
        if b.failed.is_empty() {
            return;
        }
        self.open_confirm(ConfirmState {
            name: "save_all_failed",
            args: vec![("count".to_owned(), b.failed.len().to_string())],
            // 選択肢が 1 つだけの通知。`abort` を持つ確認はキャンセルの行を足さない
            choices: vec![ChoiceDef {
                id: "abort",
                accel: Some('c'),
                destructive: false,
            }],
            details: b
                .failed
                .iter()
                .map(|(path, reason)| format!("{path}: {reason}"))
                .collect(),
            default: 0,
            focused: 0,
            message: None,
            action: ConfirmAction::Notice,
        });
    }
}

fn file_save_all(ctx: &mut CommandCtx<'_>) -> CommandResult {
    ctx.state.save_all()
}

/// v0.2 の `file.save_all` (07 §11.6)。
pub(crate) fn register(r: &mut CommandRegistry) {
    r.add(
        ids::FILE_SAVE_ALL,
        CommandKind::File,
        Permission::None,
        "",
        file_save_all,
    );
}
