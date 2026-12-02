//! 保存中の終了操作 (docs/03 §9.7 (f)、04 §15.2 `ui.confirm.quit_saving`、05 §11.5)。
//!
//! 保存ジョブの実行中に `app.quit` を受けたら、各保存の後続を `Quit` にして待つ。5 秒以内に終われば確認を出さずに完了の規則へ
//! (成功して clean なら終了、失敗なら通常の保存失敗の確認)。5 秒を超えたら「待つ / 保存を中止して終了」を尋ねる。
//! 「中止して終了」は保存ジョブに取消しを送り、全部の保存ジョブが終わったら、結果に依らず終了する
//! (`Effect::Quit { rescue: DirtyDocuments }`。dirty な文書の退避は Host が行う)。読込中の標準入力の
//! 文書 (終了の連鎖で「破棄」の印が付いたものを除く) は、その読込も止めて `StdinDone` を待ち、読み終えた文書を退避の対象に
//! 入れてから終了する (03 §9.7 (f) 3、§9.2.2)。保存が失敗で終わっていれば、
//! 失敗の行を終了時の stderr に出す (`stderr.quit_abort.*`)。

use eve_view::{DocumentId, Effect, JobId, QuitRescue, StderrLine};

use crate::editor::state::EditorState;
use crate::time::{Millis, Tick};
use crate::ui_model::keys;
use crate::ui_model::overlay::{ChoiceDef, ConfirmAction, ConfirmState, Continuation};
use crate::{CommandResult, FsErrorKind, FsPath, JobError, JobResult};

use crate::io::error_keys::{quit_abort_stderr_key, reason_label};
use crate::io::pending::Pending;

/// 保存を待つ時間。これを超えたら確認を出す。
const WAIT: Millis = Millis(5_000);

/// 保存中に終了を求められている。
#[derive(Clone, Copy, Debug)]
pub(crate) struct QuitWait {
    /// 確認を出す時刻。
    pub deadline: Tick,
    /// 確認を出した (自動では出し直さない)。
    pub asked: bool,
}

/// 「保存を中止して終了」を選んだ後の状態。保存ジョブがすべて終わったら終了する。
#[derive(Debug, Default)]
pub(crate) struct QuitAbort {
    /// 終了時の stderr に出す行 (失敗した保存のもの)。
    pub stderr: Vec<StderrLine>,
    /// 止めた標準入力の読込 (終端の `StdinDone` を待ってから、読み終えた文書を退避して終了する。03 §9.7 (f) 3)。
    pub stdin: Vec<JobId>,
}

impl EditorState {
    /// 実行中の保存ジョブ (ジョブ, 文書)。
    fn saving_jobs(&self) -> Vec<(JobId, DocumentId)> {
        self.io
            .pending
            .iter()
            .filter_map(|(j, p)| match p {
                Pending::Save { doc, .. } => Some((*j, *doc)),
                _ => None,
            })
            .collect()
    }

    /// `app.quit` の入口: 保存ジョブが実行中なら待つ。待つ場合は `Some`。
    pub(crate) fn quit_while_saving(&mut self, user: bool) -> Option<CommandResult> {
        if self.ui.quit_abort.is_some() {
            // 中止して終了の最中: 終了は取り消せない
            return Some(CommandResult::Done);
        }
        let jobs = self.saving_jobs();
        let Some(&(first, _)) = jobs.first() else {
            self.ui.quit_wait = None;
            return None;
        };
        // 終了で置き換える (置き換え・開き直しなどの後続は終了に統合する)。`Esc` で後続を取り消した保存も、後続を終了にして
        // `cancel_origin` を None に戻す (03 §9.7 の `cancel_origin = User` の行。取消しが間に合っていれば中止になり、終了しない)
        // 後続を付けた保存は単独の保存でなくなるので、積んだ保存要求も捨てる (03 §9.3 手順 4)
        for (j, d) in &jobs {
            self.ui.save_cancelled_by_user.remove(j);
            self.ui.continuations.insert(*j, Continuation::Quit);
            self.io.save_queue.remove(d);
        }
        match self.ui.quit_wait {
            // もう一度 `app.quit`: 確認をすぐに出す
            Some(_) if user => self.open_quit_saving(),
            Some(_) => {}
            None => {
                self.ui.quit_wait = Some(QuitWait {
                    deadline: self.now + WAIT,
                    asked: false,
                });
            }
        }
        Some(CommandResult::Pending(first))
    }

    /// 次に確認を出す時刻。
    pub(crate) fn quit_wait_deadline(&self) -> Option<Tick> {
        self.ui.quit_wait.filter(|w| !w.asked).map(|w| w.deadline)
    }

    /// `Editor::tick` から: 待ちが終わっていれば片付け、5 秒を超えていれば確認を出す。
    pub(crate) fn quit_wait_tick(&mut self) {
        let Some(w) = self.ui.quit_wait else {
            return;
        };
        if self.saving_jobs().is_empty() {
            self.ui.quit_wait = None;
            return;
        }
        if !w.asked && self.now >= w.deadline && self.overlay_kind().is_empty() {
            self.open_quit_saving();
        }
    }

    fn open_quit_saving(&mut self) {
        if !self.overlay_kind().is_empty() {
            return;
        }
        let jobs = self.saving_jobs();
        let path = jobs
            .iter()
            .find_map(|(_, d)| self.docs.documents.get(d).and_then(|d| d.path.as_ref()))
            .map(FsPath::display)
            .or_else(|| {
                // 無題の文書だけ: 先頭の文書の名前 (閉じた文書は退避用に残した公開物の名前)
                jobs.iter()
                    .find_map(|(_, d)| match self.docs.documents.get(d) {
                        Some(doc) => Some(self.untitled_label(doc)),
                        None => self.io.closing_snapshots.get(d)?.untitled_name.clone(),
                    })
            })
            .unwrap_or_default();
        // 保存中の文書が 2 件以上なら、先頭の 1 件に「ほか N 件」を足す (03 §9.8)
        let docs: std::collections::BTreeSet<_> = jobs.iter().map(|(_, d)| *d).collect();
        let path = if docs.len() > 1 {
            let others = self.catalog().render(
                keys::UI_CONFIRM_QUIT_SAVING_OTHERS,
                &[("count", &(docs.len() - 1).to_string())],
                &|_| None,
            );
            format!("{path} {others}")
        } else {
            path
        };
        if let Some(w) = self.ui.quit_wait.as_mut() {
            w.asked = true;
        }
        self.open_confirm(ConfirmState {
            name: "quit_saving",
            args: vec![("path".to_owned(), path)],
            choices: vec![
                ChoiceDef {
                    id: "wait",
                    accel: Some('w'),
                    destructive: false,
                },
                ChoiceDef {
                    id: "abort",
                    accel: Some('q'),
                    destructive: true,
                },
            ],
            details: Vec::new(),
            default: 0,
            focused: 0,
            message: None,
            action: ConfirmAction::QuitSaving,
        });
    }

    /// 確認への答え。「待つ」は何もしない (`Esc` も同じ)。「中止して終了」は取消しを送り、全部の保存が終わるのを待つ。
    pub(crate) fn choose_quit_saving(&mut self, id: &str) -> CommandResult {
        if id != "abort" {
            return CommandResult::Done;
        }
        self.ui.quit_wait = None;
        let jobs = self.saving_jobs();
        for (j, _) in &jobs {
            self.ui.continuations.remove(j);
            // `cancel_origin = QuitAbort` (`quit_abort`) が `User` に代わる
            self.ui.save_cancelled_by_user.remove(j);
            self.jobs.cancel(*j);
        }
        // 読込中の標準入力の文書は黙って捨てない: 受け取った量によらず読込を止め (`Stopped` と同じ。受け渡し待ちの分も
        // 取り込む)、`StdinDone` を待って、読み終えた文書 (1 バイト以上なら変更あり) を退避してから終了する。終了の連鎖で
        // 「破棄」の印が付いた文書は待たない (印は Revision に依らず見る。03 §9.7 (f) 3)
        let stdin: Vec<JobId> = self
            .io
            .pending
            .iter()
            .filter_map(|(j, p)| match p {
                Pending::OpenStdin { doc, .. } if !self.quit_discarded(*doc) => Some(*j),
                _ => None,
            })
            .collect();
        for j in &stdin {
            self.ui.continuations.remove(j);
            self.jobs.cancel(*j);
        }
        self.ui.quit_abort = Some(QuitAbort {
            stdin,
            ..QuitAbort::default()
        });
        self.quit_abort_check();
        CommandResult::Done
    }

    /// 「中止して終了」の最中に保存ジョブの結果が届いた。採用する (成功) か、失敗の行を覚える。
    /// 取り扱った (通常の完了の規則に進まない) ときは `true`。
    pub(crate) fn quit_abort_save_result(&mut self, path: &FsPath, r: &JobResult) -> bool {
        let Some(abort) = self.ui.quit_abort.as_mut() else {
            return false;
        };
        let line = |key: &str, args: Vec<(&str, String)>| StderrLine {
            key: key.to_owned(),
            args: args.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        };
        let p = path.display();
        match r {
            JobResult::Failed {
                err: JobError::Fs(e),
                ..
            } => {
                let key = quit_abort_stderr_key(&e.kind);
                abort.stderr.push(match &e.kind {
                    FsErrorKind::ReplacedMovedToBackup { backup } => {
                        line(key, vec![("path", p), ("backup", backup.display())])
                    }
                    FsErrorKind::InPlaceFailed { backup: Some(b) } => {
                        line(key, vec![("path", p), ("backup", b.display())])
                    }
                    FsErrorKind::InPlaceFailed { backup: None } => line(key, vec![("path", p)]),
                    // 作りかけの空のファイルが残った: 種類だけでは伝わらないので書き添える (05 §4.1、Issue #635)
                    _ if matches!(e.detail, Some(crate::FsErrorDetail::EmptyFileLeft { .. })) => {
                        line(
                            key,
                            vec![("path", p), ("reason", "empty file left".to_owned())],
                        )
                    }
                    other => line(key, vec![("path", p), ("reason", format!("{other:?}"))]),
                });
                true
            }
            // ワーカーのパニック・メモリ不足: 保存できたかが分からないので、失敗の行を出す (黙って終わらない)
            JobResult::Failed {
                err: err @ (JobError::Panic | JobError::OutOfMemory { .. }),
                ..
            } => {
                abort.stderr.push(line(
                    "stderr.quit_abort.save_failed",
                    vec![("path", p), ("reason", reason_label(err))],
                ));
                true
            }
            // 取り消された (何も書いていない) ・採用する成功は通常の経路 (`Saved` は呼び出し側が採用する)
            JobResult::Failed { .. } => true,
            // エスケープ文字のつながり (03 §8.3.1): 何も書いていないので、確認を出さずにそのまま終了へ進む
            // (dirty な文書は退避される。03 §8.3.1 の「全保存」の箇条)。保存しなかったことは終了時の stderr に残す
            JobResult::EscapeMerge { total, .. } => {
                abort.stderr.push(line(
                    "stderr.quit_abort.save_failed",
                    vec![("path", p), ("reason", format!("escape merge ({total})"))],
                ));
                true
            }
            _ => false,
        }
    }

    /// 保存ジョブと、止めた標準入力の読込がすべて終わっていれば、緊急退避の対象 (dirty な文書と、まだ名前を付けて保存して
    /// いない標準入力の文書) の退避を伴う終了を要求する。
    pub(crate) fn quit_abort_check(&mut self) {
        let Some(abort) = self.ui.quit_abort.as_ref() else {
            return;
        };
        let stdin_waiting = abort.stdin.iter().any(|j| self.io.pending.contains_key(j));
        if stdin_waiting || !self.saving_jobs().is_empty() {
            return;
        }
        let stderr = self
            .ui
            .quit_abort
            .take()
            .map(|a| a.stderr)
            .unwrap_or_default();
        // 退避の対象は緊急退避と同じ (`--readonly` で開いた標準入力の文書も、dirty でなくても退避する。03 §9.7 (f)・
        // §10.1 の「対象」)。Host は公開物のスロットから退避する
        self.push_effect(Effect::Quit {
            // 終了の要求のコード (`app.quit_with_error` なら 4、07 §18.4)
            code: self.ui.quit_code,
            rescue: QuitRescue::DirtyDocuments,
            stderr,
        });
    }
}
