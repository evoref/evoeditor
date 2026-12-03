//! 保存の連鎖の中止の知らせ (docs/03 §9.7 の「中止」・「元のファイルに触れた後の中止」、04 §15.2 の `info.save.aborted`)。
//!
//! 「書き換えていません」と言う文は、必ずここを通す (前の保存が元のファイルに触れて失敗していれば、代わりの文を出す)。
//! 保存の失敗の文に付ける、元のファイルの状態の付記 (`save_suspect_note`) もここで作る (Issue #732)。

use eve_view::{DocumentId, MessageLevel};

use crate::editor::state::EditorState;
use crate::io::closing::target_touch;
use crate::io::fs::{FsError, FsErrorDetail, TargetTouch};
use crate::io::fspath::FsPath;
use crate::jobs::JobError;
use crate::ui_model::keys;

/// 保存先に触れた・触れたか分からない失敗の覚え (保存先ごとに 1 つ。文書に持つ)。
///
/// spec: 03 §9.7
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SuspectSave {
    /// 保存先。
    pub path: FsPath,
    /// 書き込む前の内容があるバックアップ・退避のパス。
    pub backup: Option<FsPath>,
}

impl SuspectSave {
    /// `list` に失敗を覚える (最後に触れたものを末尾に置く)。同じ保存先なら、最初のバックアップを残す (2 回目のものは
    /// 書きかけの内容の写しのことがある)。
    ///
    /// spec: 03 §9.7
    pub(crate) fn note(list: &mut Vec<SuspectSave>, path: &FsPath, backup: Option<&FsPath>) {
        let first = list
            .iter()
            .position(|s| s.path == *path)
            .and_then(|i| list.remove(i).backup);
        list.push(SuspectSave {
            path: path.clone(),
            backup: first.or_else(|| backup.cloned()),
        });
    }
}

/// 中止の知らせの出し方。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    /// 利用者の操作の答え: 表示する。
    Now,
    /// 利用者が答えたのではない: 表示中の警告・エラーを置き換えない。
    Background,
    /// 履歴にだけ積む。
    Log,
}

/// 中止の知らせ 1 件 (レベル・キー・差し込み)。
type Notice = (MessageLevel, &'static str, Vec<(&'static str, String)>);

impl EditorState {
    /// 保存の連鎖の中止を示す。`{path}` は `path` (無ければ `save_abort_path`)。保存時の変換が本文に残っていれば付記する
    /// (03 §9.3.1 の SVT-8)。文書が閉じられていて `path` も無ければ何も出さない。
    ///
    /// spec: 03 §9.7, 03 §9.3.1
    pub(crate) fn notify_save_aborted(&mut self, doc: DocumentId, path: Option<&FsPath>) {
        self.save_aborted(doc, path, Show::Now);
    }

    /// `notify_save_aborted` の、確認・入力が別のオーバーレイに置き換わったときのもの (利用者が答えたのではない)。表示中の
    /// 警告・エラーは置き換えずに、履歴にだけ積む。終了が続いて尋ね直す (`quit_goes_on`) なら、表示せずに履歴にだけ積む (後で
    /// 終了をやめても、保存しなかったことが残る)。
    ///
    /// spec: 03 §9.7
    pub(crate) fn notify_save_replaced(
        &mut self,
        doc: DocumentId,
        path: Option<&FsPath>,
        quit_goes_on: bool,
    ) {
        let show = if quit_goes_on {
            Show::Log
        } else {
            Show::Background
        };
        self.save_aborted(doc, path, show);
    }

    /// 専用の知らせを出す中止 (退避先に保存・つながりのキャンセル) の前に、触れた保存先の覚えを履歴にだけ積む。
    ///
    /// spec: 03 §9.7
    pub(crate) fn log_suspect_saves(&mut self, doc: DocumentId) {
        for s in self.suspect_saves(doc) {
            self.emit_abort(suspect_notice(&s), None, Show::Log);
        }
    }

    fn save_aborted(&mut self, doc: DocumentId, path: Option<&FsPath>, show: Show) {
        let mut suspects = self.suspect_saves(doc);
        // 示すもののほかは、先に履歴に積む
        let target = path.or_else(|| self.document(doc)?.path.as_ref());
        let notice = match take_main(&mut suspects, target) {
            Some(s) => suspect_notice(&s),
            None => {
                let Some(shown) = path
                    .map(FsPath::display)
                    .or_else(|| self.save_abort_path(doc))
                else {
                    return;
                };
                (
                    MessageLevel::Info,
                    keys::INFO_SAVE_ABORTED,
                    vec![("path", shown)],
                )
            }
        };
        for s in &suspects {
            self.emit_abort(suspect_notice(s), None, Show::Log);
        }
        let kept = self.save_transform_kept_suffix(doc);
        self.emit_abort(notice, kept.as_deref(), show);
    }

    /// `path` への保存の失敗 `err` の文に付ける、元のファイルの状態の付記。覚えが無ければ `None` (元のファイルは無傷と
    /// 言える)。`note_save_result` の後に呼ぶ (この失敗も覚えに入っている)。`err` が無いのは、ジョブの失敗ではなく、書かずに
    /// 断ったとき。
    ///
    /// spec: 03 §9.7
    pub(crate) fn save_suspect_note(
        &self,
        doc: DocumentId,
        path: Option<&FsPath>,
        err: Option<&JobError>,
    ) -> Option<String> {
        let s = take_main(&mut self.suspect_saves(doc), path)?;
        // 専用の文 (直接上書き・退避名・空のファイル) は、この失敗のことを自分で言う: 前の失敗のバックアップだけを足す
        if let Some(TargetTouch::Touched { backup }) = err.map(target_touch)
            && (s.backup.is_none() || s.backup.as_ref() == backup)
        {
            return None;
        }
        let shown = s.path.display();
        let note = match &s.backup {
            Some(b) => self.message_text(
                keys::INFO_SAVE_SUFFIX_TARGET_SUSPECT_BACKUP,
                &[("path", &shown), ("backup", &b.display())],
            ),
            None => self.message_text(keys::INFO_SAVE_SUFFIX_TARGET_SUSPECT, &[("path", &shown)]),
        };
        // 一時ファイルの場所は Port のエラーに無いので、名前の形で示す
        let tmp_may_remain = matches!(
            err,
            Some(JobError::Fs(FsError {
                detail: Some(FsErrorDetail::TargetUncertain),
                ..
            }))
        );
        Some(if tmp_may_remain {
            let tmp = self.message_text(keys::INFO_SAVE_SUFFIX_TMP_MAY_REMAIN, &[]);
            format!("{note} {tmp}")
        } else {
            note
        })
    }

    /// 保存の失敗の文の付記: 元のファイルの状態 `note` と、本文に残った保存時の変換 (03 §9.3.1 の SVT-8)。
    ///
    /// spec: 03 §9.7, 03 §9.3.1
    pub(crate) fn save_failure_suffix(
        &self,
        doc: DocumentId,
        note: Option<String>,
    ) -> Option<String> {
        match (note, self.save_transform_kept_suffix(doc)) {
            (Some(n), Some(k)) => Some(format!("{n} {k}")),
            (n, k) => n.or(k),
        }
    }

    /// 文書 `doc` (閉じた文書の控えを含む) の、触れた保存先の覚え。
    fn suspect_saves(&self, doc: DocumentId) -> Vec<SuspectSave> {
        self.document(doc)
            .or_else(|| self.io.closing.get(&doc).map(|c| &c.doc))
            .map(|d| d.suspect_saves.clone())
            .unwrap_or_default()
    }

    fn emit_abort(&mut self, (level, key, args): Notice, suffix: Option<&str>, show: Show) {
        let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        match show {
            Show::Now => self.show_message_with_suffix(level, key, &args, suffix),
            Show::Background => self.show_background_message_with_suffix(level, key, &args, suffix),
            Show::Log => self.log_message_with_suffix(level, key, &args, suffix),
        }
    }
}

/// 示す覚えを `suspects` から取り出す: 保存先 `target` の覚え。無ければ最後に触れたもの (末尾)。
fn take_main(suspects: &mut Vec<SuspectSave>, target: Option<&FsPath>) -> Option<SuspectSave> {
    match suspects.iter().position(|s| Some(&s.path) == target) {
        Some(i) => Some(suspects.remove(i)),
        None => suspects.pop(),
    }
}

/// 触れた保存先の覚え `s` の、中止の文。
fn suspect_notice(s: &SuspectSave) -> Notice {
    let mut args = vec![("path", s.path.display())];
    let key = match &s.backup {
        Some(b) => {
            args.push(("backup", b.display()));
            keys::MSG_SAVE_ABORTED_SUSPECT_BACKUP
        }
        None => keys::MSG_SAVE_ABORTED_SUSPECT,
    };
    (MessageLevel::Warn, key, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: 03 §9.7 の「元のファイルに触れた後の中止」の「覚え」
    #[test]
    fn 同じ保存先は最初のバックアップを残し_無ければ後のものを覚える() {
        let (a, b) = (FsPath::new("/w/a"), FsPath::new("/w/b"));
        let (b1, b2) = (FsPath::new("/s/1"), FsPath::new("/s/2"));
        let mut list = Vec::new();
        SuspectSave::note(&mut list, &a, None);
        SuspectSave::note(&mut list, &b, None);
        SuspectSave::note(&mut list, &a, Some(&b1));
        SuspectSave::note(&mut list, &a, Some(&b2));
        let got: Vec<_> = list.iter().map(|s| (&s.path, s.backup.as_ref())).collect();
        assert_eq!(got, [(&b, None), (&a, Some(&b1))]);
    }
}
