//! Editor ファサード、Document / View、Transaction / Undo、コマンド、検索、Job、Frame 生成、Ports の定義 (docs/02 §4.1、docs/03)。
//!
//! 入口は `Editor` (`editor`)。文書は `document`、検索は `search`、Ports とジョブの型は `fs`・`jobs`・`paths`・`time` などにある
//! (docs/02 §4.4 / §4.5 / §9.3)。

#![forbid(unsafe_code)]
// 公開 crate は公開面のすべてに文書を付ける (docs/09 §8.1、NFR-705。v0.3 から)。
#![deny(missing_docs)]

mod command;
mod document;
mod editor;
mod gitignore;
mod io;
mod jobs;
mod keymap;
mod layout;
mod time;
mod ui_model;
mod view;
mod workspace;

pub use command::arg_schema::{ArgSpec, ArgType, command_args};
pub use command::clipboard::ClipboardFallbackReason;
pub use command::edit::MULTI_PASTE_MAX_BYTES;
pub use editor::builtin_registry;
pub use jobs::cancel::CancelToken;
pub use keymap::{KEYMAP_CONTEXTS, resolve_keymap};
pub use ui_model::palette::hidden as command_hidden;
mod search;
pub use document::eol::build_eol_conversion;
pub use document::transform::{
    TRANSFORM_SYNC_BYTES, TransformBuilt, TransformError, TransformOp, build_text_transform,
};
pub use document::{
    Applied, AppliedTx, ApplyError, DisplaySettings, Document, EolStats, ExternalPending,
    HistoryStep, LONG_LINE_THRESHOLD, LoadState, NodeId, Origin, PreservedError, PreservedMap,
    ReadOnlyReason, ReadOnlyReasons, RecordOutcome, StdinDoc, TextFormat, Transaction,
    TransactionMeta, UndoBudget, UndoGroupHint, UndoHistory, count_long_lines,
    trim_to_total_budget,
};
pub use editor::{
    Affinity, ArgValue, Args, Binding, CONFIG_FILE, CONTEXT_VARS, CommandCtx, CommandInvocation,
    CommandKind, CommandRegistry, CommandResult, CommandSpec, ConfigSources, ContextExpr, CtxValue,
    DisabledBinding, DocSnapshot, Editor, EditorState, Handler, HostReport, InitialFile,
    InitialTarget, InvocationSource, KEYMAP_FILE, KeyParseError, Keymap, LOCALE_CLI_SOURCE,
    LOCALE_ENV_SOURCE, LOCALES_PREFIX, Layer, LocaleFiles, LocaleScan, ParseError, Permission,
    RejectReason, Resolution, ScrollPos, SearchCount, SearchStep, StartupConfig, StdinKind, View,
    Window, WrapMode, WrapSettings, config_diagnostic_kind, config_diagnostic_texts,
    config_diagnostic_texts_long, config_problem_count, format_stroke, normalize_eol,
    parse_sequence, parse_stroke, resolve_theme, scan_locales,
};
/// `fuzz_editorconfig` の本体 (docs/09 §3.3。eve-config の `.editorconfig` の読込と glob の照合)。cargo-fuzz のターゲット
/// (eve-core を通して使う) と、CI の proptest (eve-config の試験) が同じ関数を使う。
#[doc(hidden)]
pub use eve_config::editorconfig_fuzzing;
pub use eve_encoding::Encoding;
pub use eve_view::DocumentId;
/// `fuzz_gitignore` の本体 (docs/09 §3.3)。cargo-fuzz のターゲットと、CI の proptest が同じ関数を使う。
#[doc(hidden)]
pub use gitignore::fuzzing as gitignore_fuzzing;
pub use gitignore::{
    CaseFold, ExcludeChain, GitPath, IGNORE_CHAIN_MAX_PATTERNS, IGNORE_FILE_MAX_BYTES,
    IGNORE_FILE_MAX_PATTERNS, IGNORE_LINE_MAX_BYTES, IgnoreHit, IgnoreRules, IgnoreSource,
    ParseReport, PathKind, RepoIgnore, parse_commondir_file, parse_core_ignorecase,
    parse_gitdir_file,
};
/// `.editorconfig` の探索の本体と Windows の名前の直し方 (docs/07 §10.3)。試験と性質の検査 (proptest) が使う。
#[doc(hidden)]
pub use io::editorconfig::{
    EditorConfigRead, EditorConfigReport, align_disk_names, read_editorconfig,
};
pub use io::fs::*;
pub use io::fspath::FsPath;
pub use io::io_jobs::OpenOptions;
pub use io::languages::{
    LANGUAGE_FILE_MAX_BYTES, LANGUAGE_FILES_MAX, LANGUAGES_PREFIX, read_language_dir,
};
pub use io::last_version::{LAST_VERSION_FILE, LastVersionOutcome};
pub use io::leftover::{Leftover, LeftoverKind, LeftoverOp, LeftoverWalk};
pub use io::paths::Paths;
pub use io::replacing::{ReplacingCount, ReplacingGuard};
pub use io::rescue::{RescueError, RescueOutcome, RescueReason, RescueWriter};
pub use io::secret::is_secret_path;
pub use io::unmap::{ReplaceCounts, ReplaceTarget};
pub use io::watch::{FileWatcher, FsEvent, FsEventKind, WatchError, WatchId};
/// 設定ファイルの監視の対象 (`JobKind::ResolveConfigWatch` の入力と結果。docs/07 §6 の RLD-1)。
pub use io::watch_config::{CONFIG_RENEW_MIN, ConfigWatchDir, ConfigWatchTarget};
pub use io::watch_doc::{
    WATCH_RELOAD_MAX_BYTES, WATCH_RELOAD_MIN_INTERVAL, WATCH_SETTLE, WATCH_SETTLE_MAX,
};
pub use jobs::{
    ConfirmAsk, EscapeMergeApproval, EscapeMergeAt, JobError, JobKind, JobOutput, JobPorts,
    JobRequest, JobResult, JobSpawner, JobStep, KnownFileId, MetaPurpose, OpenNotes, Ports,
    SaveStrategy, StdinEnd, StdinSource, run_job,
};
/// 行の窓の核の大きさと連結の上限を試験から小さくする口 (feature `test-hooks` のときだけ。配布ビルドには無い、03 §12.3.1)。
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub use search::SearchTuning;
/// `fuzz_regex_search` の本体 (docs/09 §3.3)。cargo-fuzz のターゲットと、CI の proptest が同じ関数を使う。
#[doc(hidden)]
pub use search::fuzzing as search_fuzzing;
pub use search::{
    Case, FindJob, LineSpan, Matcher, QueryError, QueryPlan, ReplaceAllBuilt,
    SEARCH_CONCAT_MAX_BYTES, SEARCH_WINDOW_CORE_BYTES, ScanCtx, ScanEnd, ScanLimit, SearchJob,
    SearchQuery, build_replace_all, build_replace_all_in, find_next, replace_one, replacement_for,
    run_search, scan_bytes, scan_range, unescape_replacement,
};
pub use time::{Clock, Millis, Tick};
pub use ui_model::overlay::CONFIRM_KEY_WAIT_MS;
pub use view::mouse::DOUBLE_CLICK_MS;
pub use workspace::{
    BONUS_BOUNDARY, BONUS_CAMEL, BONUS_CONSECUTIVE, BONUS_FILENAME_PER_CHAR, FINDER_CANCEL_EVERY,
    FINDER_LIST_KEEP, FINDER_RESCORE_INTERVAL, FINDER_TOP, FIRST_CHAR_MULTIPLIER, FinderHit,
    FinderMatches, FinderQuery, MATCH_SCORE, PENALTY_GAP_EXTENSION, PENALTY_GAP_START,
    finder_match,
};
pub use workspace::{
    CANDIDATE_CHUNK, Candidate, ExcludeConfig, NoObserver, SCAN_FLUSH_INTERVAL, WALK_DIRS_PER_STEP,
    WALK_ENTRIES_PER_DIR_MAX, WALK_ENTRIES_PER_STEP, WALK_STEP_TIME, WORKSPACE_MAX_DEPTH,
    WORKSPACE_MAX_ENTRIES, WORKSPACE_MAX_FILES, WalkObserver, WalkStep, WorkspaceWalk, char_bit,
};
pub use workspace::{
    EntryFacts, OpenDocBody, OpenDocRef, WS_BYTES_PER_STEP, WS_EXCERPT_BEFORE, WS_EXCERPT_BYTES,
    WS_FILES_PER_STEP, WS_MAX_DECODE_BYTES, WS_MAX_FILE_SIZE, WS_MAX_RANGES_PER_LINE,
    WS_MAX_RESULT_LINES, WS_PROGRESS_INTERVAL, WorkspaceSearchState, WsHit, WsProgress,
};
pub use workspace::{RootSource, Workspace};
