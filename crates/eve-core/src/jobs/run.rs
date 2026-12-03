//! ジョブの同期実行 `run_job` (eve-host のワーカーとテストが共用する)。

use crate::jobs::cancel::CancelToken;

use crate::io::fs::FileStamp;
use crate::io::fspath::FsPath;
use crate::io::io_jobs::{SaveParams, run_open, run_open_stdin, run_save};

use super::{
    ConfigFile, JobError, JobKind, JobOutput, JobPorts, JobRequest, JobResult, JobStep, MetaPurpose,
};

/// ジョブを同期的に実行する。eve-host のワーカーとテストが同じ関数を使う (スレッドは呼び出し側が用意する)。
/// 開始前にキャンセルされていれば何もせず `Failed { Cancelled }` を返す (`OpenStdin` と `ReleaseCandidates` を除く。標準入力の
/// 取消しは「読むのをやめて開く」意味で、終端は常に `StdinDone`、03 §9.2.2。一覧の解放は取消しを見ず、常に `Released`、
/// 03 §12.7.7)。結果は `emit` に渡す (終端は最後の 1 つ)。
///
/// 依頼は値で受け取り、ジョブの入力 (区切って譲るジョブの状態・解放する一覧) はこの呼出しの中 (= ワーカーのスレッド) で
/// 手放す。区切って譲るジョブ (`WorkspaceScan` / `WorkspaceSearch` / `ReadEditorConfig` / `LeftoverScan`) は、1 区切りを終えると終端の結果を送らずに `JobStep::Continue` で続きを
/// 返す (02 §9.3。積み直すのは呼び出し側)。ほかは `JobStep::Done`。
pub fn run_job(
    req: JobRequest,
    ports: &JobPorts,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(JobOutput),
) -> JobStep {
    if cancel.is_cancelled()
        && !matches!(
            req.kind,
            JobKind::OpenStdin { .. } | JobKind::ReleaseCandidates { .. }
        )
    {
        emit(JobOutput {
            job: req.id,
            body: JobResult::Failed {
                err: JobError::Cancelled,
            },
        });
        return JobStep::Done;
    }
    let req = match req.kind {
        JobKind::WorkspaceScan {
            root,
            exclude,
            generation,
            walk,
        } => {
            return crate::workspace::run_scan(
                req.id, root, exclude, generation, walk, ports, emit,
            );
        }
        JobKind::FinderMatch {
            chunks,
            query,
            top,
            generation,
        } => {
            let body = match crate::workspace::finder_match(&chunks, &query, top, cancel) {
                Some(m) => JobResult::FinderMatched {
                    generation,
                    matched: m.matched,
                    top: m.top,
                },
                None => JobResult::Failed {
                    err: JobError::Cancelled,
                },
            };
            // 塊の参照はこのスレッドで手放す (主スレッドの一覧が持っているので、最後の参照になることは少ない)
            drop(chunks);
            emit(JobOutput { job: req.id, body });
            return JobStep::Done;
        }
        JobKind::ReleaseCandidates { chunks, hits } => {
            // 最後の参照をここ (ワーカーのスレッド) で手放す
            drop(chunks);
            drop(hits);
            emit(JobOutput {
                job: req.id,
                body: JobResult::Released,
            });
            return JobStep::Done;
        }
        JobKind::WorkspaceSearch {
            root,
            generation,
            query,
            exclude,
            open_docs,
            max_file_size,
            max_lines,
            state,
        } => {
            return crate::workspace::run_workspace_search(
                req.id,
                crate::workspace::WsSearchJob {
                    root,
                    generation,
                    query,
                    exclude,
                    open_docs,
                    max_file_size,
                    max_lines,
                    state,
                },
                ports,
                cancel,
                emit,
            );
        }
        // `.editorconfig` の探索は祖先 1 段ごとに区切って譲る (`io` を長く占めない、07 §10.3 の EC-8)
        JobKind::ReadEditorConfig {
            path,
            safe_dirs,
            walk,
        } => {
            return crate::io::editorconfig::run_editorconfig_step(
                req.id, path, safe_dirs, walk, ports, emit,
            );
        }
        // 置換途中の痕跡の走査は T 1 つごとに区切って譲る (応答しない共有で `io` を長く占めない、05 §4.6)
        JobKind::LeftoverScan { walk } => {
            return crate::io::leftover::run_leftover_step(req.id, walk, ports, emit);
        }
        kind => JobRequest { kind, ..req },
    };
    let body = match &req.kind {
        JobKind::LastVersion { current } => JobResult::LastVersionChecked {
            outcome: crate::io::last_version::check_and_record(&*ports.fs, current),
        },
        JobKind::RecoveryScan => JobResult::RecoveryFound {
            dirs: ports.fs.list_recovery_dirs().unwrap_or_default(),
            swaps: ports.fs.list_swaps().unwrap_or_default(),
        },
        JobKind::WorkspaceRoot {
            explicit,
            args,
            cwd,
            markers,
        } => crate::workspace::root::detect_root(&*ports.fs, explicit.as_ref(), args, cwd, markers),
        JobKind::Open {
            path,
            opts,
            known_ids,
        } => run_open(req.id, path, *opts, known_ids, ports, cancel, emit),
        JobKind::OpenStdin { opts } => run_open_stdin(req.id, *opts, ports, cancel, emit),
        JobKind::Save {
            path,
            snapshot,
            encoding,
            bom,
            escape,
            expected,
            strategy,
            clear_readonly,
            create_link_target,
            preserved,
            escape_merge_ok,
        } => run_save(
            SaveParams {
                path,
                snapshot,
                encoding: *encoding,
                bom: *bom,
                escape: *escape,
                expected: *expected,
                strategy: *strategy,
                clear_readonly: *clear_readonly,
                create_link_target: *create_link_target,
                preserved,
                escape_merge_ok: escape_merge_ok.as_ref(),
            },
            ports,
            cancel,
        ),
        JobKind::ReplaceUnmappable {
            snapshot,
            encoding,
            escape,
            preserved,
        } => match crate::io::unmap::build_replacement(
            snapshot, *encoding, *escape, preserved, cancel,
        ) {
            Ok(Some((changes, targets, counts))) => JobResult::UnmappableReplacement {
                changes,
                targets,
                counts,
            },
            // 対象が無い (文書が変わって表現不能が消えた等): 空の置換として返す
            Ok(None) => JobResult::UnmappableReplacement {
                changes: eve_text::ChangeSet::identity(eve_text::TextRead::len_bytes(snapshot)),
                targets: Vec::new(),
                counts: crate::io::unmap::ReplaceCounts::default(),
            },
            Err(()) => JobResult::Failed {
                err: JobError::Cancelled,
            },
        },
        JobKind::FindNext {
            snapshot,
            query,
            from,
            forward,
            resume,
        } => {
            let p = crate::search::FindJob {
                snapshot,
                query,
                from: *from,
                forward: *forward,
                resume,
            };
            // 時計を渡す (核の縮めと処理の速さの下限、03 §12.3.1)
            match crate::search::find_next(&p, Some(&*ports.clock), cancel) {
                Ok(found) => JobResult::FindNextDone { found },
                Err(e) => match e.limit() {
                    Some(limit) => JobResult::SearchLimited { limit },
                    None => JobResult::Failed {
                        err: JobError::Cancelled,
                    },
                },
            }
        }
        JobKind::ConvertEol { snapshot, eol } => {
            match crate::document::eol::build_eol_conversion(snapshot, *eol, cancel) {
                Some(changes) => JobResult::ConvertEolDone { changes },
                None => JobResult::Failed {
                    err: JobError::Cancelled,
                },
            }
        }
        JobKind::TextTransform {
            snapshot,
            op,
            ranges,
        } => {
            match crate::document::transform::build_text_transform(snapshot, *op, ranges, cancel) {
                Ok(built) => JobResult::TextTransformDone {
                    changes: built.changes,
                    sort_skipped_cr_lf: built.sort_skipped_cr_lf,
                },
                Err(crate::document::transform::TransformError::Cancelled) => JobResult::Failed {
                    err: JobError::Cancelled,
                },
                Err(crate::document::transform::TransformError::OutOfMemory { requested }) => {
                    JobResult::Failed {
                        err: JobError::OutOfMemory { requested },
                    }
                }
            }
        }
        JobKind::ReplaceAll {
            snapshot,
            query,
            replacement,
        } => match crate::search::build_replace_all_in(
            snapshot,
            query,
            replacement,
            Some(&*ports.clock),
            cancel,
        ) {
            Ok(Some(b)) => JobResult::ReplaceAllDone {
                changes: b.changes,
                count: b.count,
                folded: b.folded,
            },
            Ok(None) => JobResult::Failed {
                err: JobError::Cancelled,
            },
            Err(e) => match e.limit() {
                Some(limit) => JobResult::SearchLimited { limit },
                None => JobResult::Failed {
                    err: JobError::Cancelled,
                },
            },
        },
        JobKind::ReplaceOne {
            snapshot,
            query,
            from,
            range,
            replacement,
        } => match crate::search::replace_one_job(
            snapshot,
            query,
            *from,
            *range,
            replacement,
            Some(&*ports.clock),
            cancel,
        ) {
            Ok(insert) => JobResult::ReplaceOneDone { insert },
            Err(e) => match e.limit() {
                Some(limit) => JobResult::SearchLimited { limit },
                None => JobResult::Failed {
                    err: JobError::Cancelled,
                },
            },
        },
        JobKind::Search {
            snapshot,
            query,
            from,
            max_matches,
            count_limit,
        } => {
            crate::search::run_search(
                crate::search::SearchJob {
                    job: req.id,
                    snapshot,
                    query,
                    from: *from,
                    max_matches: *max_matches,
                    count_limit: *count_limit,
                },
                &*ports.clock,
                cancel,
                emit,
            );
            return JobStep::Done;
        }
        JobKind::WriteRecovery { doc } => match ports.fs.write_recovery(doc) {
            Ok(path) => JobResult::RecoveryWritten { path },
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::Swap { doc } => match ports.fs.write_swap(doc) {
            Ok(()) => JobResult::SwapWritten,
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::SwapRead { entry } => match ports.fs.read_swap(entry) {
            Ok(body) => JobResult::SwapRead { body },
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::SwapRemove { entry } => match ports.fs.remove_swap(entry) {
            Ok(()) => JobResult::SwapRemoved,
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::LeftoverAct { leftover, op } => {
            match crate::io::leftover::act(&*ports.fs, leftover, *op) {
                Ok(()) => JobResult::LeftoverDone,
                Err(err) => JobResult::Failed {
                    err: JobError::Fs(err),
                },
            }
        }
        JobKind::SwapDiscard { doc, path } => match ports.fs.discard_swap(*doc, path.as_ref()) {
            Ok(()) => JobResult::SwapDiscarded,
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::ReadTheme {
            dir,
            name,
            origin,
            verify,
        } => {
            let unstable = std::cell::Cell::new(false);
            let read = |n: &str| -> Result<Option<String>, String> {
                let (file, stable) =
                    read_config_verified(&*ports.fs, &dir.join(format!("{n}.toml")), *verify);
                if !stable {
                    unstable.set(true);
                }
                match file {
                    Ok(Some(b)) => String::from_utf8(b)
                        .map(Some)
                        .map_err(|_| "not valid UTF-8".to_owned()),
                    Ok(None) => Ok(None),
                    Err(e) => Err(e),
                }
            };
            let (theme, reports) =
                eve_config::theme_file::load_theme_at(name, origin.as_ref(), &read);
            JobResult::ThemeRead {
                name: name.clone(),
                theme,
                reports,
                unstable: unstable.get(),
            }
        }
        JobKind::ReadConfig {
            files,
            keymap,
            locales,
            verify,
        } => {
            let mut unstable = false;
            let mut read = |f: &FsPath| {
                let (file, stable) = read_config_verified(&*ports.fs, f, *verify);
                unstable |= !stable;
                file
            };
            let config = files.iter().map(&mut read).collect();
            let keymap = keymap.as_ref().map(&mut read);
            JobResult::ConfigRead {
                config,
                keymap,
                locales: locales.as_ref().map(|(dir, chosen)| {
                    crate::io::config_reload::scan_locales(&*ports.fs, dir, *chosen)
                }),
                unstable,
            }
        }
        JobKind::ResolveConfigWatch { targets } => JobResult::ConfigWatchResolved {
            dirs: crate::io::watch_config::resolve_config_watch(&*ports.fs, targets),
        },
        JobKind::PrecompileLanguages {
            set,
            workspace,
            workspace_files,
        } => {
            let mut reports = set.precompile();
            if let Some(ws) = workspace {
                // ワークスペース層の集まりにはユーザー層の定義も入っているので、診断はワークスペース層のファイルの分だけ
                let more = ws
                    .precompile()
                    .into_iter()
                    .filter(|(f, _)| workspace_files.contains(f));
                eve_config::merge_reports(&mut reports, more);
            }
            JobResult::LanguagesPrecompiled {
                reports,
                set: set.clone(),
                workspace: workspace.clone(),
            }
        }
        JobKind::ReadLanguages {
            dir,
            config,
            workspace,
            precompile,
            workspace_files,
            verify,
        } => {
            let stamps = |d: &FsPath| crate::io::watch_config::toml_stamps(&*ports.fs, d);
            let before = dir.as_ref().filter(|_| *verify).map(stamps);
            let (mut defs, mut reports) = match dir {
                Some(d) => crate::io::languages::read_language_dir(&*ports.fs, d),
                None => (Vec::new(), Vec::new()),
            };
            let unstable = before.is_some_and(|b| dir.as_ref().map(stamps) != Some(b));
            let mut all = config.clone();
            all.append(&mut defs);
            let (set, more) = eve_config::LanguageSet::build(&all);
            eve_config::merge_reports(&mut reports, more);
            // ワークスペース層を重ねた集まり。診断はワークスペース層のファイルのものだけ (ユーザー層の分は上と同じ)
            let workspace_set = (!workspace.is_empty()).then(|| {
                let (ws, more) = eve_config::LanguageSet::build_layers(&all, workspace);
                let ws_files: Vec<&str> = workspace.iter().map(|d| d.source.as_str()).collect();
                eve_config::merge_reports(
                    &mut reports,
                    more.into_iter()
                        .filter(|(f, _)| ws_files.contains(&f.as_str())),
                );
                std::sync::Arc::new(ws)
            });
            if *precompile {
                eve_config::merge_reports(&mut reports, set.precompile());
                if let Some(ws) = &workspace_set {
                    let more = ws
                        .precompile()
                        .into_iter()
                        .filter(|(f, _)| workspace_files.contains(f));
                    eve_config::merge_reports(&mut reports, more);
                }
            }
            JobResult::LanguagesRead {
                set: std::sync::Arc::new(set),
                workspace_set,
                reports,
                unstable,
            }
        }
        JobKind::ReadWorkspaceConfig {
            root,
            conditions,
            safe_dirs,
            verify,
        } => {
            let files = crate::io::workspace_config::workspace_files(root);
            let stamps = || {
                files
                    .iter()
                    .map(|f| crate::io::watch_config::read_stamp(&*ports.fs, f))
                    .collect::<Vec<_>>()
            };
            let before = verify.then(stamps);
            let mut read = crate::io::workspace_config::read_workspace_config(
                &*ports.fs,
                root,
                *conditions,
                safe_dirs,
            );
            read.unstable = before.is_some_and(|b| b != stamps());
            JobResult::WorkspaceConfigRead(read)
        }
        JobKind::Metadata {
            path,
            purpose,
            known_ids,
        } => match ports.fs.metadata(path) {
            Ok(mut meta) => {
                // 名前を付けて保存の保存先は、同じファイルの判定 (03 §12.7.6 の 2) に canonical のパスと、識別が古いと
                // 確かめた文書の一覧も返す。`path` 自身を canonicalize できなければ識別を使わない (03 §12.7.6 の 0)
                let (canonical, stale) = if *purpose == MetaPurpose::SaveAsTarget {
                    let (canonical, source) =
                        crate::io::same_file::canonical_of(ports.fs.as_ref(), path);
                    if source != crate::io::same_file::CanonicalSource::Direct {
                        meta.file_id_unique = false;
                    }
                    let stale = crate::io::same_file::stale_known_ids(
                        ports.fs.as_ref(),
                        meta.file_id,
                        known_ids,
                    );
                    (canonical, stale)
                } else {
                    (None, Vec::new())
                };
                if cancel.is_cancelled() {
                    JobResult::Failed {
                        err: JobError::Cancelled,
                    }
                } else {
                    // 未変更の保存の可否と外部変更の確認は、16 MiB 以下なら内容ハッシュでも照合する (05 §5.5)。読めなければ付けない。
                    // 監視の照合は、読むと呼び戻しが起きるファイル (オンライン専用) では取らない (照合でファイルを呼び戻さない、
                    // 03 §9.5.1 の WATCH-5)
                    let hash = if matches!(
                        purpose,
                        MetaPurpose::UnchangedSave | MetaPurpose::ExternalCheck
                    ) || (*purpose == MetaPurpose::WatchCheck && !meta.offline)
                    {
                        crate::io::content_hash::hash_file(ports.fs.as_ref(), path, meta.len)
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    let stamp = FileStamp::from_meta(&meta, hash);
                    JobResult::Meta {
                        meta,
                        stamp,
                        canonical,
                        stale,
                    }
                }
            }
            // 名前を付けて保存の保存先が無い: 新しく作るファイルの canonical (親を canonicalize してファイル名を付けた
            // もの) も返す。ほかのまだ無いファイルとして開いた文書と同じ保存先かを見る (03 §9.7 (a) の 1b)
            Err(err)
                if *purpose == MetaPurpose::SaveAsTarget
                    && err.kind == crate::io::fs::FsErrorKind::NotFound =>
            {
                if cancel.is_cancelled() {
                    JobResult::Failed {
                        err: JobError::Cancelled,
                    }
                } else {
                    JobResult::TargetAbsent {
                        canonical: crate::io::same_file::canonical_of(ports.fs.as_ref(), path).0,
                        err,
                    }
                }
            }
            Err(err) => JobResult::Failed {
                err: JobError::Fs(err),
            },
        },
        JobKind::WorkspaceScan { .. }
        | JobKind::FinderMatch { .. }
        | JobKind::WorkspaceSearch { .. }
        | JobKind::ReleaseCandidates { .. }
        | JobKind::ReadEditorConfig { .. }
        | JobKind::LeftoverScan { .. } => {
            unreachable!("区切って譲るジョブと解放のジョブは上で処理した")
        }
    };
    emit(JobOutput { job: req.id, body });
    JobStep::Done
}

/// 設定ファイルの大きさの上限 (これを超えるものは設定ではないとみなして読まない)。
const CONFIG_FILE_MAX: usize = 4 << 20;

/// 設定ファイルを読む。`verify` なら、読む前と読んだ後の大きさと更新日時を比べ、同じだったか (`true`) も返す (07 §6 の
/// RLD-3。`verify` でなければ常に `true`)。
fn read_config_verified(
    fs: &dyn crate::io::fs::FileSystem,
    path: &FsPath,
    verify: bool,
) -> (ConfigFile, bool) {
    if !verify {
        return (read_config_file(fs, path), true);
    }
    let before = crate::io::watch_config::read_stamp(fs, path);
    let file = read_config_file(fs, path);
    let stable = crate::io::watch_config::read_stamp(fs, path) == before;
    (file, stable)
}

fn read_config_file(fs: &dyn crate::io::fs::FileSystem, path: &FsPath) -> ConfigFile {
    let mut r = match fs.open_read(path) {
        Ok(r) => r,
        Err(e) if e.kind == crate::io::fs::FsErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(crate::io::error_keys::fs_reason(&e)),
    };
    let mut out = Vec::new();
    loop {
        match r.next_chunk() {
            Ok(Some(c)) => {
                out.extend_from_slice(c);
                if out.len() > CONFIG_FILE_MAX {
                    return Err("too large".to_owned());
                }
            }
            Ok(None) => return Ok(Some(out)),
            Err(e) => return Err(format!("{e:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::fs::*;
    use crate::io::paths::Paths;
    use crate::jobs::SaveStrategy;
    use crate::time::{Clock, Tick};
    use eve_encoding::{Encoding, EscapePolicy};
    use eve_text::Text;
    use eve_view::{JobId, Revision};
    use std::sync::Arc;

    struct StubFs(Result<FileMeta, FsErrorKind>);
    impl FileSystem for StubFs {
        fn metadata(&self, _: &FsPath) -> Result<FileMeta, FsError> {
            self.0.clone().map_err(FsError::new)
        }
        fn canonicalize(&self, p: &FsPath) -> Result<FsPath, FsError> {
            Ok(p.clone())
        }
        fn open_read(&self, _: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
            Err(FsError::new(FsErrorKind::Other))
        }
        fn write_atomic(
            &self,
            _: &FsPath,
            _: &mut dyn ReadChunks,
            _: &SaveOptions,
        ) -> Result<SaveReport, FsError> {
            Err(FsError::new(FsErrorKind::Other))
        }
    }
    struct StubClock;
    impl Clock for StubClock {
        fn now(&self) -> Tick {
            Tick(0)
        }
    }
    struct StubPaths;
    impl Paths for StubPaths {
        fn config_dir(&self) -> FsPath {
            FsPath::from("/c")
        }
        fn state_dir(&self) -> FsPath {
            FsPath::from("/s")
        }
        fn data_dir(&self) -> FsPath {
            FsPath::from("/d")
        }
        fn runtime_dir(&self) -> FsPath {
            FsPath::from("/r")
        }
        fn normalize(&self, raw: &str) -> Result<FsPath, FsError> {
            Ok(FsPath::from(raw))
        }
    }

    fn meta() -> FileMeta {
        FileMeta {
            kind: FileKind::File,
            len: 3,
            mtime: FileTime::default(),
            readonly: false,
            file_id: None,
            nlink: 1,
            link: None,
            fs_kind: FsKind::Local,
            owner_is_me: None,
            offline: false,
            file_id_unique: false,
        }
    }

    fn ports(r: Result<FileMeta, FsErrorKind>) -> JobPorts {
        JobPorts {
            stdin: None,
            fs: Arc::new(StubFs(r)),
            clock: Arc::new(StubClock),
            paths: Arc::new(StubPaths),
        }
    }

    fn req() -> JobRequest {
        JobRequest {
            id: JobId(7),
            doc: None,
            base: Revision(0),
            kind: JobKind::Metadata {
                path: FsPath::from("/a"),
                purpose: MetaPurpose::ExternalCheck,
                known_ids: Vec::new(),
            },
        }
    }

    fn run(p: &JobPorts, c: &CancelToken) -> Vec<JobOutput> {
        let mut out = Vec::new();
        assert!(run_job(req(), p, c, &mut |r| out.push(r)).is_done());
        out
    }

    #[test]
    fn メタ情報のジョブは_stamp_を返す() {
        let out = run(&ports(Ok(meta())), &CancelToken::new());
        assert_eq!(out.len(), 1);
        let JobOutput { job, body } = &out[0];
        match body {
            JobResult::Meta { stamp, .. } => {
                assert_eq!(*job, JobId(7));
                assert_eq!(stamp.len, 3);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn 失敗は_failed_で返る() {
        let out = run(&ports(Err(FsErrorKind::NotFound)), &CancelToken::new());
        assert!(
            matches!(&out[0].body, JobResult::Failed { err: JobError::Fs(e), .. } if e.kind == FsErrorKind::NotFound)
        );
    }

    #[test]
    fn 開始前のキャンセルは_cancelled() {
        let c = CancelToken::new();
        c.cancel();
        let out = run(&ports(Ok(meta())), &c);
        assert_eq!(out.len(), 1);
        assert!(matches!(
            &out[0].body,
            JobResult::Failed {
                err: JobError::Cancelled,
                ..
            }
        ));
    }

    /// `write_atomic` の途中で取消しが届き (利用者が「保存を中止して終了」を選んだ)、そのあと Port が `kind` で失敗する FS。
    struct CancelledMidSave {
        cancel: CancelToken,
        kind: FsErrorKind,
        detail: Option<crate::FsErrorDetail>,
    }
    impl FileSystem for CancelledMidSave {
        fn metadata(&self, _: &FsPath) -> Result<FileMeta, FsError> {
            Ok(meta())
        }
        fn canonicalize(&self, p: &FsPath) -> Result<FsPath, FsError> {
            Ok(p.clone())
        }
        fn open_read(&self, _: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
            Err(FsError::new(FsErrorKind::Other))
        }
        fn write_atomic(
            &self,
            _: &FsPath,
            _: &mut dyn ReadChunks,
            _: &SaveOptions,
        ) -> Result<SaveReport, FsError> {
            self.cancel.cancel();
            Err(FsError {
                detail: self.detail.clone(),
                ..FsError::new(self.kind.clone())
            })
        }
    }

    fn save_cancelled_mid(kind: FsErrorKind) -> JobResult {
        save_cancelled_mid_with(kind, None)
    }

    fn save_cancelled_mid_with(
        kind: FsErrorKind,
        detail: Option<crate::FsErrorDetail>,
    ) -> JobResult {
        let cancel = CancelToken::new();
        let p = JobPorts {
            stdin: None,
            fs: Arc::new(CancelledMidSave {
                cancel: cancel.clone(),
                kind,
                detail,
            }),
            clock: Arc::new(StubClock),
            paths: Arc::new(StubPaths),
        };
        let r = JobRequest {
            id: JobId(9),
            doc: None,
            base: Revision(0),
            kind: JobKind::Save {
                path: FsPath::from("/a"),
                snapshot: Text::from("abc").snapshot(),
                encoding: Encoding::Utf8,
                bom: false,
                escape: EscapePolicy::Restore,
                expected: Expect::Any,
                strategy: SaveStrategy::default(),
                clear_readonly: false,
                create_link_target: false,
                preserved: crate::document::PreservedMap::new(),
                escape_merge_ok: None,
            },
        };
        let mut out = Vec::new();
        assert!(run_job(r, &p, &cancel, &mut |x| out.push(x)).is_done());
        out.pop().expect("終端の結果").body
    }

    // 05 §4.1 手順 5、NFR-301 AC-2 (docs/review/v0.3-findings.md の SAF-04)
    #[test]
    fn 置換を始めた後の失敗は_取消しが届いていても失敗のまま返す() {
        let backup = FsPath::from("/.a.eve-bak-1");
        let moved = FsErrorKind::ReplacedMovedToBackup {
            backup: backup.clone(),
        };
        let r = save_cancelled_mid(moved);
        assert!(
            matches!(&r, JobResult::Failed { err: JobError::Fs(e), .. }
                if e.kind == FsErrorKind::ReplacedMovedToBackup { backup: backup.clone() }),
            "{r:?}"
        );
        let r = save_cancelled_mid(FsErrorKind::InPlaceFailed { backup: None });
        assert!(
            matches!(&r, JobResult::Failed { err: JobError::Fs(e), .. }
                if matches!(e.kind, FsErrorKind::InPlaceFailed { .. })),
            "{r:?}"
        );
        // 置換に失敗し、元のファイルが無傷と確かめられない (03 §9.7.1 の (a) の表)
        let r = save_cancelled_mid_with(
            FsErrorKind::Other,
            Some(crate::FsErrorDetail::TargetUncertain),
        );
        assert!(
            matches!(&r, JobResult::Failed { err: JobError::Fs(e), .. } if e.target_suspect()),
            "{r:?}"
        );
    }

    // 05 §4.1 の「空の T の上への置き換え」の 4: 作りかけの空のファイルが残ったことは、取消しの後でも知らせる (Issue #635)
    #[test]
    fn 空のファイルが残った失敗は_取消しが届いていても失敗のまま返す() {
        let left = crate::FsErrorDetail::EmptyFileLeft { in_use: true };
        let r = save_cancelled_mid_with(FsErrorKind::Other, Some(left.clone()));
        assert!(
            matches!(&r, JobResult::Failed { err: JobError::Fs(e), .. } if e.detail == Some(left)),
            "{r:?}"
        );
    }

    #[test]
    fn 何も書いていない失敗は_取消しが届いていれば取消しとして返す() {
        let r = save_cancelled_mid(FsErrorKind::Conflict { current: None });
        assert!(
            matches!(
                r,
                JobResult::Failed {
                    err: JobError::Cancelled,
                    ..
                }
            ),
            "{r:?}"
        );
    }
}
