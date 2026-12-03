//! ジョブの表 (`Pending`: 投入したジョブとその結果の宛先) と、ジョブの結果の振り分け (`on_job_result`)
//! (docs/02 §9.3、03 §9。docs/review/v0.3-findings.md の STR-B1 で io/file.rs から分けた)。

use eve_view::{DocumentId, ViewId};

use crate::document::NodeId;
use crate::io::fs::Expect;
use crate::io::fspath::FsPath;
use crate::io::io_jobs::OpenOptions;
use crate::jobs::{JobOutput, JobResult};
use eve_encoding::Encoding;

use super::open::*;
use super::unmappable::*;
use crate::editor::state::EditorState;
use crate::ui_model::overlay::Continuation;

/// 投入したジョブと、その結果の宛先。
#[derive(Debug)]
pub(crate) enum Pending {
    /// `config.reload` の読込 (07 §6)。`auto` は設定ファイルの監視からの自動の読み直し (RLD-2)。
    ConfigReload { auto: bool },
    /// テーマファイルの読込 (07 §8.6)。`auto` は設定の自動の読み直しの続き。
    ThemeRead { auto: bool },
    /// 設定ファイルの監視の対象の解き直し (07 §6 の RLD-1)。`generation` は積んだ世代 (後に積んだものが勝つ)。
    ConfigWatchResolve { generation: u64 },
    /// ワークスペース層の読込 (07 §12.5)。`reload` は届いた後に続ける `config.reload`。
    WorkspaceConfig {
        reload: Option<Box<crate::io::config_reload::ReloadPlan>>,
        /// 読込に使った `workspace.safe_directories` (前回と変わったかを見る)。
        safe_dirs: Vec<String>,
    },
    /// `.editorconfig` の読込 (07 §10.3 の EC-1)。`seq` は文書ごとの読込の番号 (後に積んだものが勝つ)、`path` は積んだときの
    /// 文書のパス、`safe_dirs` は使った `workspace.safe_directories` (書いた形)、`trigger` は積んだ契機。
    EditorConfig {
        doc: DocumentId,
        seq: u64,
        path: FsPath,
        safe_dirs: Vec<String>,
        trigger: crate::io::editorconfig::EditorConfigTrigger,
    },
    /// 言語定義の読込 (07 §9.6 の LANG-2)。`startup` は起動時の 1 回。
    LanguagesRead {
        startup: bool,
        workspace_only: bool,
        /// ジョブの中で正規表現まで組んだ。
        precompiled: bool,
        /// 設定の自動の読み直しの続き (読む間にファイルが変わっていたら当てない、07 §6 の RLD-3)。
        auto: bool,
    },
    /// 言語定義の `first_line` の正規表現を組むジョブ (結果の組めない値を警告する、07 §9.6 の段 2 の細目)。
    LanguagesPrecompile { redetect: bool },
    Open {
        doc: DocumentId,
        view: ViewId,
        path: FsPath,
        /// 切り替え元 (開いた時点のフォーカスのペインと、そこに出ていた文書。03 §9.9 の PANE-8 (b))。
        replace: Option<crate::io::open::OpenFrom>,
        /// 投入したときの指定 (確認の回答で足して再投入する、03 §9.2)。
        opts: OpenOptions,
        /// 用途。`Reopen` / `Reload` は同じ文書・View の中身を差し替える。
        kind: OpenKind,
    },
    /// 標準入力の読込 (`JobKind::OpenStdin`、03 §9.2.2。v0.4 の M25)。ファイルの読込 (`Open`) とは別の種類に持ち、
    /// `open_in_progress`・`cancel_own_loading`・`cancel_hidden_loading`・`loading_percent` の対象から外す。
    OpenStdin { doc: DocumentId, view: ViewId },
    /// 未編集の上書き保存の照合 (03 §9.3 手順 0)。
    CheckUnchanged { doc: DocumentId },
    /// 名前を付けて保存の保存先の照合 (`CheckTarget`、03 §9.7 (a)。`MetaPurpose::SaveAsTarget`)。
    SaveAsTarget(Box<crate::io::save_as::SaveAsAsk>),
    /// 外部変更の確認 (03 §9.5)。`explicit` は `file.check_external_changes` (フォーカス復帰でない)。
    ExternalCheck { doc: DocumentId, explicit: bool },
    /// ファイル監視の照合 (03 §9.5.1 の WATCH-5。`MetaPurpose::WatchCheck`)。`round` は同じ時刻に期限が来た照合の回
    /// (メッセージを 1 件にまとめる)。`switch` は文書の切替の照合 (WATCH-8 の (a))。
    WatchCheck {
        doc: DocumentId,
        round: Option<u64>,
        switch: bool,
        /// 照合を積んだ時刻 (その後に知らせが届いたかを見る)。
        at: crate::time::Tick,
        /// 打ち切りの照合 (WATCH-4。結果を捨てない)。
        cap: bool,
    },
    /// 文書内の全件検索。状態は `EditorState::search` にある。
    Search,
    /// 単発の検索 (保持に無く、同期検索でも見つからなかった `search.next` / `search.prev`)。
    FindNext {
        doc: DocumentId,
        revision: eve_view::Revision,
        /// 投入時の選択の端。違っていたら結果を捨てる。
        cursor: eve_text::ByteOff,
        forward: bool,
    },
    /// `select.add_next_match` の単発の検索 (03 §4.5.1 の MCUR-2 (d)。`find_job` を `search.next` / `search.prev` と共有する)。
    AddNextMatch(Box<crate::view::multi_cursor::NextMatchAsk>),
    /// `select.all_matches` の全件の検索 (MCUR-3)。束 (`SearchBatch`) は途中経過なので、終端まで待ちの記録を残す。
    SelectAllMatches(Box<crate::view::multi_cursor::AllMatchesAsk>),
    /// 改行コードの変換の `ChangeSet` を作るジョブ (03 §8.4)。
    ConvertEol(crate::document::eol_cmd::EolConvert),
    /// テキスト変換の `ChangeSet` を作るジョブ (03 §15.8 の TXT-6)。対象の範囲は文書の変更のたびに写像する。
    TextTransform(Box<crate::document::transform_cmd::TransformAsk>),
    /// すべて置換の `ChangeSet` を作るジョブ (03 §12.5)。
    ReplaceAll {
        doc: DocumentId,
        revision: eve_view::Revision,
    },
    /// 1 件置換の対象の確かめ (重い検索語・上限の無い検索語、03 §12.3.1 の「置換」)。`pua` は置換の文字列の私用文字を表記に
    /// した数。
    ReplaceOne {
        doc: DocumentId,
        revision: eve_view::Revision,
        range: eve_text::ByteRange,
        pua: u64,
    },
    /// 起動時の退避ディレクトリの走査。
    RecoveryScan,
    /// 起動時の置換途中の痕跡の走査。
    LeftoverScan,
    /// 前回起動した版の記録 (FR-518)。
    LastVersion,
    /// ワークスペースのルートの検出 (03 §12.7.1)。
    WorkspaceRoot,
    /// ファインダの候補の走査 (03 §12.7.2)。束 (`ScanBatch`) は途中経過なので、終端まで待ちの記録を残す。
    WorkspaceScan { generation: u64 },
    /// ファインダの照合 (03 §12.7.4)。`chunks` は照合に渡した塊の写し (結果の番号はこの列を指す)。
    FinderMatch {
        generation: u64,
        chunks: crate::workspace::finder::Chunks,
    },
    /// 横断検索 (03 §12.7.5)。結果の束 (`WorkspaceHits`) は途中経過なので、終端まで待ちの記録を残す。
    WorkspaceSearch { generation: u64 },
    /// スワップを書くジョブ (03 §10.2)。
    Swap { doc: DocumentId },
    /// スワップを消すジョブ。
    SwapDiscard { doc: DocumentId },
    /// 他のプロセスのスワップの本文を読むジョブ (復旧の適用)。`revision` は提案の時点の文書の Revision。
    SwapRead {
        doc: DocumentId,
        revision: eve_view::Revision,
        entry: Box<crate::SwapEntry>,
    },
    /// 置換途中の痕跡の操作のジョブ (05 §4.6)。
    Leftover(Box<crate::io::leftover_offer::LeftoverAsk>),
    /// 他のプロセスのスワップを消すジョブ。`notify` なら結果を知らせる (利用者が選んだ破棄)。
    SwapRemove {
        entry: Box<crate::SwapEntry>,
        notify: bool,
    },
    /// 「退避先に保存」(03 §9.7 (e))。`path` は元のファイル。
    /// `release`: 閉じた文書の保存の失敗で書くとき、書き終えるまで緊急退避に残している公開物の文書。
    WriteRecovery {
        /// 退避した文書 (保存時の変換が本文に残ったことの付記、03 §9.3.1 の SVT-8)。
        doc: DocumentId,
        path: FsPath,
        release: Option<DocumentId>,
    },
    /// 表現不能の文字の置換の `ChangeSet` を作るジョブ (E3 の選択肢 2)。`revision` は投入時の文書の Revision。
    ReplaceUnmappable {
        ask: UnmappableAsk,
        revision: eve_view::Revision,
        retried: bool,
    },
    Save {
        doc: DocumentId,
        at: NodeId,
        revision: eve_view::Revision,
        path: FsPath,
        /// 確認の後に同じ保存をやり直すための照合の期待 (03 §9.3)。
        expected: Expect,
        /// `file.set_encoding` の新しい書式。保存の成功で文書の書式に確定する。
        fmt: Option<NewFormat>,
        /// 保存方式 (確認の後に同じ保存をやり直すとき、直接上書きを保つ)。
        strategy: crate::jobs::SaveStrategy,
        /// つながりの承認 (03 §8.3.1) を渡して投入したときの、承認したつながりの件数。成功の完了のメッセージを
        /// `info.save.escape_merged` にする。
        merged: Option<u64>,
    },
}

impl Pending {
    /// このジョブが、文書の内容かディスクの状態に関わる文書 (読込・保存・照合と、結果を文書に当てる非同期の編集)。
    /// この間は外部変更の照合 (フォーカス復帰・`file.check_external_changes`・監視の照合) をせず、終わってから確かめる
    /// (03 §9.5 の M9d、§9.5.1 の WATCH-5)。閉じるときに取り消すジョブ (`take_pending_for`) とは別の基準。
    pub(crate) fn busy_doc(&self) -> Option<DocumentId> {
        match self {
            Pending::Open { doc, .. }
            | Pending::OpenStdin { doc, .. }
            | Pending::Save { doc, .. }
            | Pending::CheckUnchanged { doc }
            | Pending::ExternalCheck { doc, .. }
            | Pending::WatchCheck { doc, .. }
            | Pending::ReplaceAll { doc, .. }
            | Pending::ReplaceOne { doc, .. } => Some(*doc),
            Pending::ConvertEol(c) => Some(c.doc),
            Pending::TextTransform(ask) => Some(ask.doc),
            Pending::SelectAllMatches(ask) => Some(ask.doc()),
            Pending::ReplaceUnmappable { ask, .. } => Some(ask.doc),
            _ => None,
        }
    }
}

impl Pending {
    /// 状態ディレクトリに触れるジョブか (03 §9.7.1 の (b) の表)。読込 (`Open`) は始めの段だけ触れるので、ここでは真にして
    /// `EditorState::state_dir_busy` が進み具合を見る。新しい種類は、ここで決める (ワイルドカードを使わない)。
    ///
    /// spec: 03 §9.7.1
    pub(crate) fn touches_state_dir(&self) -> bool {
        match self {
            Pending::Save { .. }
            | Pending::WriteRecovery { .. }
            | Pending::Swap { .. }
            | Pending::SwapDiscard { .. }
            | Pending::SwapRead { .. }
            | Pending::SwapRemove { .. }
            | Pending::Open { .. }
            | Pending::RecoveryScan
            | Pending::LeftoverScan
            | Pending::Leftover(_)
            | Pending::LastVersion => true,
            Pending::ConfigReload { .. }
            | Pending::ThemeRead { .. }
            | Pending::ConfigWatchResolve { .. }
            | Pending::WorkspaceConfig { .. }
            | Pending::EditorConfig { .. }
            | Pending::LanguagesRead { .. }
            | Pending::LanguagesPrecompile { .. }
            | Pending::OpenStdin { .. }
            | Pending::CheckUnchanged { .. }
            | Pending::SaveAsTarget(_)
            | Pending::ExternalCheck { .. }
            | Pending::WatchCheck { .. }
            | Pending::Search
            | Pending::FindNext { .. }
            | Pending::AddNextMatch(_)
            | Pending::SelectAllMatches(_)
            | Pending::ConvertEol(_)
            | Pending::TextTransform(_)
            | Pending::ReplaceAll { .. }
            | Pending::ReplaceOne { .. }
            | Pending::WorkspaceRoot
            | Pending::WorkspaceScan { .. }
            | Pending::FinderMatch { .. }
            | Pending::WorkspaceSearch { .. }
            | Pending::ReplaceUnmappable { .. } => false,
        }
    }
}

impl EditorState {
    /// 文書 `doc` に `Pending::busy_doc` のジョブがある。
    pub(crate) fn doc_has_job(&self, doc: DocumentId) -> bool {
        self.io.pending.values().any(|p| p.busy_doc() == Some(doc))
    }
}

/// 保存ジョブの文脈 (`Pending::Save` のうち、結果の処理に渡すもの)。
#[derive(Clone, Copy, Debug)]
pub(crate) struct SaveCtx {
    pub doc: DocumentId,
    pub at: NodeId,
    /// 投入時の文書の Revision (結果の base)。
    pub revision: eve_view::Revision,
    pub expected: Expect,
    pub fmt: Option<NewFormat>,
    pub strategy: crate::jobs::SaveStrategy,
    pub merged: Option<u64>,
}

/// `file.set_encoding` が保存に渡す新しい書式 (保存が成功するまで文書の書式は変えない、03 §8.8)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NewFormat {
    pub encoding: Encoding,
    pub bom: bool,
}

impl EditorState {
    pub(crate) fn take_pending_for(&mut self, doc: DocumentId) {
        let ids: Vec<_> = self
            .io
            .pending
            .iter()
            .filter(|(_, p)| match p {
                Pending::Open { doc: d, .. }
                | Pending::OpenStdin { doc: d, .. }
                | Pending::CheckUnchanged { doc: d }
                | Pending::EditorConfig { doc: d, .. }
                | Pending::ExternalCheck { doc: d, .. }
                | Pending::WatchCheck { doc: d, .. } => *d == doc,
                Pending::ReplaceUnmappable { ask, .. } => ask.doc == doc,
                Pending::SaveAsTarget(ask) => ask.doc == doc,
                Pending::Search => self.find.search.as_ref().is_some_and(|s| s.doc() == doc),
                Pending::FindNext { doc: d, .. } => *d == doc,
                Pending::AddNextMatch(ask) => ask.doc() == doc,
                Pending::SelectAllMatches(ask) => ask.doc() == doc,
                Pending::ReplaceAll { doc: d, .. } | Pending::ReplaceOne { doc: d, .. } => {
                    *d == doc
                }
                Pending::ConvertEol(c) => c.doc == doc,
                Pending::TextTransform(ask) => ask.doc == doc,
                // 保存ジョブは取り消さず、完了を待つ (03 §9.2 の「閉じる手順」。ユーザーが求めた保存を中断しない)
                Pending::Save { .. }
                | Pending::ConfigReload { .. }
                | Pending::ThemeRead { .. }
                | Pending::ConfigWatchResolve { .. }
                | Pending::LanguagesRead { .. }
                | Pending::WorkspaceConfig { .. }
                | Pending::LanguagesPrecompile { .. }
                | Pending::RecoveryScan
                | Pending::LeftoverScan
                | Pending::LastVersion
                | Pending::WorkspaceRoot
                | Pending::WorkspaceScan { .. }
                | Pending::FinderMatch { .. }
                | Pending::WorkspaceSearch { .. }
                | Pending::WriteRecovery { .. }
                | Pending::Swap { .. }
                | Pending::SwapDiscard { .. }
                | Pending::SwapRead { .. }
                | Pending::SwapRemove { .. }
                | Pending::Leftover(_) => false,
            })
            .map(|(id, _)| *id)
            .collect();
        if self.find.search.as_ref().is_some_and(|s| s.doc() == doc) {
            self.find.search = None;
        }
        // 終了を運んでいた待ち (照合・置換の一覧・標準入力の読込) が文書ごと消えたら、終了は止まる (03 §9.7 の
        // 「終了が止まるとき」)
        for id in ids {
            let cont = self.ui.continuations.remove(&id);
            self.abandon(cont.as_ref());
            match self.io.pending.remove(&id) {
                Some(Pending::SaveAsTarget(ask)) => self.abandon(ask.cont.as_ref()),
                Some(Pending::ReplaceUnmappable { ask, .. }) => self.abandon(ask.cont.as_ref()),
                _ => {}
            }
            self.jobs.cancel(id);
        }
        self.settings.editorconfig_latest.remove(&doc);
        // 保存を中止して終了の待ちの対象 (標準入力の読込) が、文書を閉じて外れた: 終われるかを見直す (03 §9.7 (f) 3)
        self.quit_abort_check();
    }

    /// ジョブの結果を受け取る (02 §5.4)。
    pub fn on_job_result(&mut self, out: JobOutput) {
        let JobOutput { job, body: r } = out;
        // 読込の進捗は終わりではない。待ちの記録は残して、読込中の文書の進捗だけ更新する
        if let JobResult::Progress { bytes, total, .. } = r {
            if let Some(Pending::Open { doc, .. }) = self.io.pending.get(&job) {
                let pct = bytes
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100) as u8;
                let doc = *doc;
                if let Some(d) = self.docs.documents.get_mut(&doc) {
                    d.load_percent = pct;
                    d.load_total = total;
                }
                self.mark_dirty_render();
            } else if let Some(Pending::OpenStdin { doc, .. }) = self.io.pending.get(&job) {
                let doc = *doc;
                self.on_stdin_progress(doc, bytes);
            }
            return;
        }
        // 先行表示の先頭 (03 §9.2.1) も終わりではない。待ちの記録は残して、文書を先頭にする (io/partial_view.rs)
        if let JobResult::Partial { head, format } = r {
            self.on_open_partial(job, head, format);
            return;
        }
        // 開くファイルの識別 (03 §9.2 手順 2b) も終わりではない。同じファイルの文書が既にあれば、そちらを出してこの読込を
        // 取り消す (io/same_file.rs)
        if let JobResult::Identity {
            file_id,
            file_id_unique,
            canonical,
            stale,
        } = r
        {
            self.on_open_identity(
                job,
                crate::io::same_file::FileIdentity {
                    file_id,
                    file_id_unique,
                    canonical,
                },
                &stale,
            );
            return;
        }
        // ファインダの走査は束が複数届く。待ちの記録は終端まで残す (03 §12.7.2)
        if let Some(Pending::WorkspaceScan { generation }) = self.io.pending.get(&job) {
            let generation = *generation;
            if !self.on_scan_result(generation, r) {
                self.io.pending.remove(&job);
            }
            return;
        }
        // 横断検索も結果の束が複数届く。待ちの記録は終端まで残す (03 §12.7.5)
        if let Some(Pending::WorkspaceSearch { generation }) = self.io.pending.get(&job) {
            let generation = *generation;
            if !self.on_ws_search_result(generation, r) {
                self.io.pending.remove(&job);
            }
            return;
        }
        // `select.all_matches` の全件の検索も途中経過が複数届く (03 §4.5.1 の MCUR-3)
        if matches!(
            self.io.pending.get(&job),
            Some(Pending::SelectAllMatches(_))
        ) {
            self.on_all_matches_result(job, r);
            return;
        }
        // 検索は途中経過が複数届く。待ちの記録は終わりまで残す
        if matches!(self.io.pending.get(&job), Some(Pending::Search)) {
            self.on_search_result(JobOutput { job, body: r });
            return;
        }
        let cont = self.ui.continuations.remove(&job);
        let Some(pending) = self.io.pending.remove(&job) else {
            return;
        };
        if matches!(
            pending,
            Pending::Save { .. } | Pending::WriteRecovery { .. }
        ) {
            self.close_quit_saving_if_done();
        }
        match pending {
            Pending::Open {
                doc,
                view,
                path,
                replace,
                opts,
                kind,
            } => self.finish_open(doc, view, path, replace, opts, kind, r),
            Pending::OpenStdin { doc, view } => self.finish_open_stdin(doc, view, cont, r),
            Pending::CheckUnchanged { doc } => self.finish_check(doc, r),
            Pending::SaveAsTarget(ask) => self.finish_save_as_target(*ask, r),
            Pending::ExternalCheck { doc, explicit } => {
                self.finish_external_check(doc, explicit, r);
            }
            Pending::WatchCheck {
                doc,
                round,
                switch,
                at,
                cap,
            } => {
                self.finish_watch_check(doc, round, switch, at, cap, r);
            }
            Pending::Search => {}
            Pending::FindNext {
                doc,
                revision,
                cursor,
                forward,
            } => self.finish_find_next(doc, revision, cursor, forward, r),
            Pending::AddNextMatch(ask) => self.finish_add_next_match(*ask, r),
            // 途中経過の束と終わりは上で振り分けた
            Pending::SelectAllMatches(_) => {}
            Pending::ConvertEol(c) => self.finish_eol_conversion(c, r),
            Pending::TextTransform(ask) => self.finish_text_transform(*ask, r),
            Pending::ReplaceAll { doc, revision } => self.finish_replace_all(doc, revision, r),
            Pending::ReplaceOne {
                doc,
                revision,
                range,
                pua,
            } => self.finish_replace_one(doc, revision, range, pua, r),
            Pending::WriteRecovery { doc, path, release } => {
                let written = matches!(r, JobResult::RecoveryWritten { .. });
                let reopened =
                    release.is_some_and(|doc| self.finish_closing_recovery(doc, &path, &r));
                if !reopened {
                    self.finish_write_recovery(doc, &path, r);
                }
                // 書く間に終了を求められていた: 開いている変更ありの文書を書けたら終了を続ける (確認で止まる)。書けなかった
                // ときと、閉じた文書・変更なしの文書を書いたときは、結果を読まないまま終わらせないよう終了をやめる
                let asks = self.document(doc).is_some_and(|d| d.is_dirty());
                match cont {
                    Some(Continuation::Quit) if written && asks => {
                        self.advance_quit_chain();
                    }
                    cont => self.abandon(cont.as_ref()),
                }
            }
            Pending::ReplaceUnmappable {
                ask,
                revision,
                retried,
            } => self.finish_replace_unmappable(ask, revision, retried, r),
            Pending::RecoveryScan => self.finish_recovery_scan(r),
            Pending::LeftoverScan => {
                if let JobResult::LeftoversFound { leftovers } = r {
                    self.io.leftovers = leftovers;
                }
            }
            Pending::LastVersion => self.finish_last_version(r),
            Pending::WorkspaceRoot => self.finish_workspace_root(r),
            Pending::WorkspaceScan { .. } | Pending::WorkspaceSearch { .. } => {}
            Pending::FinderMatch { generation, chunks } => {
                self.finish_finder_match(generation, chunks, r);
            }
            Pending::ConfigReload { auto } => self.finish_config_reload(r, auto),
            Pending::ThemeRead { auto } => self.finish_theme_read(r, auto),
            Pending::ConfigWatchResolve { generation } => {
                self.finish_config_watch_resolve(generation, r);
            }
            Pending::LanguagesRead {
                startup,
                workspace_only,
                precompiled,
                auto,
            } => self.finish_languages_read(r, startup, workspace_only, precompiled, auto),
            Pending::WorkspaceConfig { reload, safe_dirs } => {
                self.finish_workspace_config(r, reload.map(|p| *p), safe_dirs);
            }
            Pending::LanguagesPrecompile { redetect } => {
                self.finish_languages_precompile(r, redetect);
            }
            Pending::EditorConfig {
                doc,
                seq,
                path,
                safe_dirs,
                trigger,
            } => self.finish_editorconfig(doc, seq, &path, safe_dirs, trigger, r),
            Pending::Swap { doc } => self.finish_swap(doc, r),
            Pending::SwapDiscard { doc } => self.finish_swap_discard(doc, r),
            Pending::SwapRead {
                doc,
                revision,
                entry,
            } => self.finish_swap_read(doc, revision, *entry, r),
            Pending::SwapRemove { entry, notify } => self.finish_swap_remove(&entry, notify, r),
            Pending::Leftover(ask) => self.finish_leftover(*ask, r),
            Pending::Save {
                doc,
                at,
                revision,
                path,
                expected,
                fmt,
                strategy,
                merged,
            } => {
                let job_ctx = SaveCtx {
                    doc,
                    at,
                    revision,
                    expected,
                    fmt,
                    strategy,
                    merged,
                };
                let saved = matches!(r, JobResult::Saved { .. });
                // `Esc` で後続を取り消した保存 (`cancel_origin = User`、03 §9.7)。後続は取り消したときに外してあるので、結果は
                // 単独の保存として扱う
                let user_cancelled = self.ui.save_cancelled_by_user.remove(&job);
                // 保存中に積んだ同じ文書の保存要求 (03 §9.3 手順 4)。単独の保存 (後続なし・取り消していない) が `Saved` で
                // 終わったときだけ再実行し、失敗 (`Cancelled` を含む)・後続のある保存・「保存を中止して終了」では捨てる
                let queued = self.io.save_queue.remove(&doc).filter(|_| {
                    saved && cont.is_none() && !user_cancelled && self.ui.quit_abort.is_none()
                });
                // 保持方式の記録を使う保存の確かめ (03 §8.6 E2 の確認 (i)・(ii)) で止まった: 記録を全部捨てて「保持なし」に
                // する (03 §8.7.1 の「保存」。同じ表を渡し続けると、同じ文字コードで二度と保存できない)。全保存・「保存を
                // 中止して終了」の経路を含めて、ここで 1 回だけ行う
                if matches!(
                    r,
                    JobResult::Failed {
                        err: crate::jobs::JobError::VerifyFailed
                    }
                ) && let Some(d) = self.docs.documents.get_mut(&doc)
                {
                    d.abandon_preserved();
                }
                // 元のファイルを信じられなくなる失敗なら、文書を変更ありにする。どの経路の保存でも、ここで 1 回だけ行う
                // (03 §9.7.1 の (a))
                self.note_save_result(doc, &path, &r);
                // 「保存を中止して終了」の最中: 成功は採用し、失敗は終了時の stderr に残す。確認も後続も出さない
                if self.ui.quit_abort.is_some() {
                    if !self.quit_abort_save_result(&path, &r) {
                        self.finish_save(&job_ctx, &path, None, r);
                    }
                    self.forget_save_as_target(doc, &path);
                    self.release_closing(doc, &path, saved);
                    self.quit_abort_check();
                    self.mark_dirty_render();
                    return;
                }
                // 全保存の 1 件の失敗は、確認を出さず記録するだけ (03 §9.8)
                let in_batch = self.save_all_failed(job, doc, &path, &r);
                let quitting = cont == Some(Continuation::Quit);
                if in_batch != Some(true) {
                    self.finish_save(&job_ctx, &path, cont, r);
                }
                // 終了の前の保存が成功せず、この文書の確認が終了を引き継ぎもしなかった (取り消された・閉じた文書・全保存の 1 件
                // など): 終了は止まる (03 §9.7 の「終了が止まるとき」)。ほかの文書の、終了を運ぶ確認が出ていても止まる
                if quitting && !saved && self.quit_asking_doc() != Some(doc) {
                    self.stop_quit();
                }
                // 名前を付けて保存の識別の覚えは、そのパスへの保存が終われば (成功は `after_save_as` が使い終えた後、
                // 失敗も) 消す (03 §12.7.6 の細目 (10))
                self.forget_save_as_target(doc, &path);
                self.release_closing(doc, &path, saved);
                if in_batch.is_some() {
                    self.finish_save_all_if_done();
                }
                // 再実行の完了を背景の知らせにする印は、この保存の結果で使い終える
                self.io.quiet_save_done.remove(&doc);
                if let Some(req) = queued {
                    self.rerun_queued_save(doc, req);
                }
            }
        }
        // 「保存を中止して終了」が待つのは保存だけでない (状態ディレクトリに触れるジョブ。03 §9.7.1 の (c))
        self.quit_abort_check();
        self.mark_dirty_render();
    }
}
