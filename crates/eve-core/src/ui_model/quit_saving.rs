//! 保存中の終了操作 (docs/03 §9.7 (f)、04 §15.2 `ui.confirm.quit_saving`、05 §11.5)。
//!
//! 保存ジョブの実行中に `app.quit` を受けたら、各保存の後続を `Quit` にして待つ。5 秒以内に終われば確認を出さずに完了の規則へ
//! (成功して clean なら終了、失敗なら通常の保存失敗の確認)。5 秒を超えたら「待つ / 保存を中止して終了」を尋ねる。
//! 「中止して終了」は保存ジョブに取消しを送り、全部の保存ジョブが終わったら、結果に依らず終了する
//! (`Effect::Quit { rescue: DirtyDocuments }`。dirty な文書の退避は Host が行う)。読込中の標準入力の
//! 文書 (終了の連鎖で「破棄」の印が付いたものを除く) は、その読込も止めて `StdinDone` を待ち、読み終えた文書を退避の対象に
//! 入れてから終了する (03 §9.7 (f) 3、§9.2.2)。保存が失敗で終わっていれば、
//! 失敗の行を終了時の stderr に出す (`stderr.quit_abort.*`)。
//!
//! 退避先への書込 (`WriteRecovery`。「退避先に保存」と、閉じた文書の自動の退避) の間の終了も、同じ待ち → 確認にする (03 §9.7
//! の「退避先に書く間の終了」)。
//!
//! 「中止して終了」の待ちには上限がある (03 §9.7.1 の (c)、Issue #710): 保存と、状態ディレクトリに触れるジョブが `ABORT_GRACE`
//! で終わらなければ待ちを打ち切る。どちらで終わるときも、元のファイルを置き換えている最中でないことを確かめ (以後も置き換え
//! られないよう門を閉じ) て終了する。

use eve_view::{DocumentId, Effect, JobId, MessageLevel, QuitRescue, StderrLine};

use crate::editor::state::EditorState;
use crate::time::{Millis, Tick};
use crate::ui_model::keys;
use crate::ui_model::overlay::{ChoiceDef, ConfirmAction, ConfirmState, Continuation, Overlay};
use crate::{CommandResult, FsErrorKind, FsPath, JobError, JobResult};

use crate::io::error_keys::{quit_abort_stderr_key, reason_label};
use crate::io::open::OpenKind;
use crate::io::pending::Pending;

/// 保存を待つ時間。これを超えたら確認を出す。
const WAIT: Millis = Millis(5_000);

/// 「保存を中止して終了」で、保存と状態ディレクトリに触れるジョブの終わりを待つ時間。
const ABORT_GRACE: Millis = Millis(2_000);

/// `ABORT_GRACE` の後も元のファイルを置き換えているとき、見直す間隔。
const ABORT_POLL: Millis = Millis(100);

/// 触れたか分からない失敗の `{reason}` に書き添える、元のファイルの状態 (en と ja の行の両方に入るので ASCII。03 §9.7)。
const TARGET_SUSPECT: &str = "the file may not be in its original state";

/// 保存中に終了を求められている。
#[derive(Clone, Copy, Debug)]
pub(crate) struct QuitWait {
    /// 確認を出す時刻。
    pub deadline: Tick,
    /// 確認を出した (自動では出し直さない)。
    pub asked: bool,
}

/// 「保存を中止して終了」を選んだ後の状態。終了が確定しても消さない。
#[derive(Debug)]
pub(crate) struct QuitAbort {
    /// 終了時の stderr に出す行 (失敗した保存のもの)。
    pub stderr: Vec<StderrLine>,
    /// 止めた標準入力の読込 (終端の `StdinDone` を待ってから、読み終えた文書を退避して終了する。03 §9.7 (f) 3)。
    pub stdin: Vec<JobId>,
    /// 待つジョブが残っていても、終了してよいかを見る時刻 (始めは `ABORT_GRACE` の後)。
    pub check_at: Tick,
    /// 終了が確定した (`Effect::Quit` を積んだ)。Host が終了するまでに届く結果で公開物を外さないよう、印は残す。
    pub decided: bool,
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

    /// 終了が終わりを待つジョブ (ジョブ, 文書): 保存と、退避先への書込 (投入の順)。
    fn quit_waiting_jobs(&self) -> Vec<(JobId, DocumentId)> {
        self.io
            .pending
            .iter()
            .filter_map(|(j, p)| match p {
                Pending::Save { doc, .. } | Pending::WriteRecovery { doc, .. } => Some((*j, *doc)),
                _ => None,
            })
            .collect()
    }

    /// 終了の要求と、終了の連鎖を進める前の入口: 保存ジョブ・退避先への書込が実行中なら待つ。待つ場合は `Some`。`user` は
    /// 利用者の要求 (`app.quit` / `app.quit_with_error`) のとき真で、もう一度の要求なら確認をすぐに出す。未編集の上書き保存の
    /// 照合は捨てる (何も書いていない。遷移表の `CheckingUnchanged` の行)。
    ///
    /// spec: 03 §9.7
    pub(crate) fn quit_while_saving(&mut self, user: bool) -> Option<CommandResult> {
        if self.ui.quit_abort.is_some() {
            // 中止して終了の最中: 終了は取り消せない
            return Some(CommandResult::Done);
        }
        self.drop_unchanged_checks(None);
        let jobs = self.quit_waiting_jobs();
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
                // 退避先への書込だけを待つ: ステータスに保存中の表示が出ないので、待っていることを 1 回示す
                if user && self.saving_jobs().is_empty() {
                    self.show_message(MessageLevel::Info, keys::INFO_QUIT_WAITING_RECOVERY, &[]);
                }
            }
        }
        Some(CommandResult::Pending(first))
    }

    /// 次に確認を出す時刻。オーバーレイの間は出さないので `None` (閉じたら見直す。過ぎた時刻を返し続けて、Host の待ちを
    /// 空回りさせない。NFR-204)。「保存を中止して終了」の間は、終了してよいかを見る時刻 (標準入力の読込を待つ間と、終了が
    /// 確定した後は無い)。
    ///
    /// spec: 03 §9.7, 03 §9.7.1
    pub(crate) fn quit_wait_deadline(&self) -> Option<Tick> {
        if let Some(a) = &self.ui.quit_abort {
            return (!a.decided && !self.quit_abort_stdin_waiting()).then_some(a.check_at);
        }
        self.ui
            .quit_wait
            .filter(|w| !w.asked && self.ui.overlay.is_none())
            .map(|w| w.deadline)
    }

    /// `Editor::tick` から: 待ちが終わっていれば片付け、5 秒を超えていれば確認を出す。
    pub(crate) fn quit_wait_tick(&mut self) {
        self.quit_abort_check();
        let Some(w) = self.ui.quit_wait else {
            return;
        };
        if self.quit_waiting_jobs().is_empty() {
            self.ui.quit_wait = None;
            return;
        }
        if !w.asked && self.now >= w.deadline && self.overlay_kind().is_empty() {
            self.open_quit_saving();
        }
    }

    /// `Esc` の段 (04 §7.5): 終了が退避先への書込の終わりを待っていれば、終了だけをやめる (書込は取り消さない)。保存も待って
    /// いるときは、前の段 (`cancel_save_continuation`) が終了を止めるので、ここには来ない。やめたら `true`。
    ///
    /// spec: 03 §9.7, 04 §7.5
    pub(crate) fn cancel_quit_wait(&mut self) -> bool {
        let waiting = self.ui.quit_abort.is_none()
            && self.io.pending.iter().any(|(j, p)| {
                matches!(p, Pending::WriteRecovery { .. })
                    && self.ui.continuations.get(j) == Some(&Continuation::Quit)
            });
        if waiting {
            self.stop_quit();
            self.show_message(MessageLevel::Info, keys::INFO_QUIT_STOPPED, &[]);
        }
        waiting
    }

    /// 待っているジョブの結果が届いた: 待つものが無くなったら、`ui.confirm.quit_saving` を閉じてから結果を扱う (03 §9.7 (f)
    /// の「確認の表示中に保存ジョブの結果が届いた」)。残っていれば確認も残し、本文の文書を残りのものにする。
    ///
    /// spec: 03 §9.7
    pub(crate) fn close_quit_saving_if_done(&mut self) {
        let showing = matches!(
            &self.ui.overlay,
            Some(Overlay::Confirm(c)) if matches!(c.action, ConfirmAction::QuitSaving)
        );
        if !showing {
            return;
        }
        let jobs = self.quit_waiting_jobs();
        if jobs.is_empty() {
            self.take_overlay();
        } else {
            let args = self.quit_saving_args(&jobs);
            if let Some(Overlay::Confirm(c)) = &mut self.ui.overlay {
                c.args = args;
            }
        }
        self.mark_dirty_render();
    }

    /// 状態ディレクトリに触れるジョブが終わっていないか。Host が緊急退避の書き先を決めるのに使う (02 §11.2.1 の「応答しない
    /// 退避先」)。新しく開く読込は、最初の進捗が届くまで (始めに保存中フラグを読む)。
    ///
    /// spec: 02 §11.2.1, 03 §9.7.1
    pub(crate) fn state_dir_busy(&self) -> bool {
        self.io.pending.values().any(|p| match p {
            Pending::Open {
                doc,
                kind: OpenKind::Open,
                ..
            } => self.document(*doc).is_none_or(|d| d.load_total == 0),
            p => p.touches_state_dir(),
        })
    }

    /// 終わっていない `LeftoverScan` (起動時に 1 回だけ積む)。
    fn leftover_scans(&self) -> Vec<JobId> {
        self.io
            .pending
            .iter()
            .filter(|(_, p)| matches!(p, Pending::LeftoverScan))
            .map(|(j, _)| *j)
            .collect()
    }

    /// 待っているジョブ `jobs` を示す `{path}`: パスのある最初の文書 (無ければ無題の文書の名前)。閉じた文書は、退避の書込なら
    /// 元のファイル、保存なら退避用に残した公開物の名前。
    fn quit_waiting_path(&self, jobs: &[(JobId, DocumentId)]) -> String {
        jobs.iter()
            .find_map(|(j, d)| match self.docs.documents.get(d) {
                Some(doc) => doc.path.clone(),
                None => match self.io.pending.get(j) {
                    Some(Pending::WriteRecovery { path, .. }) => Some(path.clone()),
                    _ => None,
                },
            })
            .map(|p| p.display())
            .or_else(|| {
                // 無題の文書だけ: 先頭の文書の名前 (閉じた文書は退避用に残した公開物の名前)
                jobs.iter()
                    .find_map(|(_, d)| match self.docs.documents.get(d) {
                        Some(doc) => Some(self.untitled_label(doc)),
                        None => {
                            let closed = &self.io.closing.get(d)?.doc;
                            closed.path.is_none().then(|| self.untitled_label(closed))
                        }
                    })
            })
            .unwrap_or_default()
    }

    /// 待つか中止して終了かの確認を出す。ほかの確認が出ているときは出さない (答えた後の `app.quit` で出す)。パレットなど
    /// 確認でないオーバーレイは置き換える (時間で出すときは、`quit_wait_tick` がオーバーレイの無いことを確かめている)。
    fn open_quit_saving(&mut self) {
        if self.is_dialog() {
            return;
        }
        let jobs = self.quit_waiting_jobs();
        let args = self.quit_saving_args(&jobs);
        if let Some(w) = self.ui.quit_wait.as_mut() {
            w.asked = true;
        }
        self.open_confirm(ConfirmState {
            name: "quit_saving",
            args,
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

    /// `ui.confirm.quit_saving` の文言の引数 (待っているジョブ `jobs` の文書)。
    fn quit_saving_args(&self, jobs: &[(JobId, DocumentId)]) -> Vec<(String, String)> {
        let path = self.quit_waiting_path(jobs);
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
        vec![("path".to_owned(), path)]
    }

    /// 確認への答え。「待つ」は何もしない (`Esc` も同じ)。「中止して終了」は取消しを送り、全部の保存が終わるのを待つ。
    pub(crate) fn choose_quit_saving(&mut self, id: &str) -> CommandResult {
        if id != "abort" {
            return CommandResult::Done;
        }
        self.ui.quit_wait = None;
        // 退避先への書込は取り消さない (終わりは `ABORT_GRACE` だけ待つ。内容は緊急退避でも書く。03 §9.7.1 の (c))
        for (j, _) in self.quit_waiting_jobs() {
            self.ui.continuations.remove(&j);
        }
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
        // 痕跡の走査は利用者のボリュームも調べる: 次の区切りで終わらせ、残りの T のために終了を待たせない (03 §9.7.1 の (c))。
        // フラグは残るので、次の起動でまた調べる
        for j in self.leftover_scans() {
            self.jobs.cancel(j);
        }
        self.ui.quit_abort = Some(QuitAbort {
            stderr: Vec::new(),
            stdin,
            check_at: self.now + ABORT_GRACE,
            decided: false,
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
                    // 触れたか分からない: 種類だけでは無傷と読めるので書き添える (03 §9.7、Issue #732)
                    other if e.target_suspect() => line(
                        key,
                        vec![
                            ("path", p),
                            ("reason", format!("{other:?}; {TARGET_SUSPECT}")),
                        ],
                    ),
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
                    vec![
                        ("path", p),
                        ("reason", format!("{}; {TARGET_SUSPECT}", reason_label(err))),
                    ],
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

    /// 止めた標準入力の読込が終わっていない (上限なしで待つ。03 §9.7 (f) 3)。
    fn quit_abort_stdin_waiting(&self) -> bool {
        self.ui
            .quit_abort
            .as_ref()
            .is_some_and(|a| a.stdin.iter().any(|j| self.io.pending.contains_key(j)))
    }

    /// 「保存を中止して終了」の待ちが終わっていれば、緊急退避の対象 (dirty な文書と、まだ名前を付けて保存していない標準入力の
    /// 文書) の退避を伴う終了を要求する。待つのは、止めた標準入力の読込 (上限なし) と、保存・状態ディレクトリに触れるジョブ
    /// (`ABORT_GRACE` まで。元のファイルを置き換えている最中なら、終わるまで)。
    ///
    /// spec: 03 §9.7, 03 §9.7.1
    pub(crate) fn quit_abort_check(&mut self) {
        let Some(check_at) = self
            .ui
            .quit_abort
            .as_ref()
            .filter(|a| !a.decided)
            .map(|a| a.check_at)
        else {
            return;
        };
        if self.quit_abort_stdin_waiting() {
            return;
        }
        // 応答しない状態ディレクトリの操作で `io` のワーカーが止まると、後ろの保存は取り消しても結果が届かない。期限の後は、
        // ジョブを残して終わる
        if self.now < check_at && self.state_dir_busy() {
            return;
        }
        // どの確定でも、置換中でないことを確かめて門を閉じる (応答が戻っても、確定の後に元のファイルを置き換えられない)
        if !self.io.replacing.close_if_idle() {
            if let Some(a) = self.ui.quit_abort.as_mut() {
                a.check_at = self.now + ABORT_POLL;
            }
            return;
        }
        let Some(abort) = self.ui.quit_abort.as_mut() else {
            return;
        };
        abort.decided = true;
        let stderr = std::mem::take(&mut abort.stderr);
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
