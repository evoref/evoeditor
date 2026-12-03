//! `EditorState`: 文書・View・Window の集合と、変更の唯一の経路 (docs/02 §5.1 / §5.2、docs/03 §6.5 の手順 7〜12)。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use eve_text::{Bias, ByteOff, LineIdx, Selection, TextRead};
use eve_view::{
    Capabilities, DocumentId, EditorEvent, Effect, JobId, OriginKind, Revision, ViewId, WindowId,
};

use crate::document::{Applied, AppliedTx, ApplyError, Document, Transaction};
use crate::io::paths::Paths;
use crate::io::pending::Pending;
use crate::jobs::JobSpawner;
use crate::time::Tick;
use crate::ui_model::keys;

use crate::command::context::CtxValue;

pub use super::window::Window;

/// 上下の余白の既定 (行)。
const SCROLL_MARGIN: usize = 3;

/// スクロール位置。`top` は先頭可視行の行頭 (03 §4.6)。折り返しと水平スクロールは TUI の版で足す。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollPos {
    /// 先頭可視行の行頭 (バイト)。
    pub top: ByteOff,
    /// 水平スクロール量 (表示列。折り返しなしのとき)。
    pub left_col: u32,
    /// `top` の論理行の中で、先頭に描く表示行の番号 (折り返し ON のとき。OFF は常に 0)。
    pub wrap_idx: u32,
}

/// 文書の表示と Selection の単位。
#[derive(Clone, Debug)]
pub struct View {
    /// 表示する文書。
    pub doc: DocumentId,
    /// この View の Selection (03 §4)。文書の変更で写像される。
    pub selection: Selection,
    /// スクロール位置。
    pub scroll: ScrollPos,
    /// 垂直移動の目標の表示列 (03 §5.2)。水平移動・編集・クリックでクリアし、垂直移動は維持する。
    pub goal_dcol: Option<u32>,
    /// 折り返しの設定 (03 §14.3)。
    pub wrap: crate::layout::WrapSettings,
    /// 折り返し位置のカーソルの帰属 (主カーソルだけ、03 §14.3.1)。
    pub cursor_affinity: crate::layout::Affinity,
    /// 「単語の一致」の印 (03 §4.5.1 の MCUR-2。`select.add_next_match` が単語から始めたとき立て、選択を変えるほかの操作で
    /// 無効になる)。
    pub(crate) word_match: Option<crate::view::multi_cursor::WordMark>,
    /// 対応括弧の強調 (03 §5.7 の BRK-5)。Frame を作る前に求め、鍵 (Revision・head など) が同じ間は探し直さない。
    pub(crate) bracket: Option<crate::view::bracket::BracketMark>,
    /// 選択の拡張の履歴 (03 §5.7 の SEL-4。`select.expand` が積み、`select.shrink` が戻す。選択を置き直すと捨てる)。
    pub(crate) expand_history: Option<crate::view::select_expand::ExpandHistory>,
    /// 矩形選択のモード (03 §4.8 の BOX-1。View ごと。`select.toggle_box` と `Esc` の層の最後で切り替える。写して作る View
    /// (分割・ペインに初めて出す文書) は切った状態)。
    pub(crate) box_mode: bool,
    /// 矩形 (03 §4.8 の BOX-2)。矩形から Selection を作ったときの文書の Revision と Selection の写しを持ち、どちらかが
    /// 変わったら (編集・Undo・写像・再読込・選択を置き直すほかの操作の後) 無いものとする。
    pub(crate) box_mark: Option<crate::view::box_select::BoxMark>,
    /// 自動で足した閉じ字の覚え (03 §15.7 の APR-3。閉じ字の位置の順)。編集の写像で追い、カーソルが対の間を離れたとき・
    /// Undo / Redo・ほかの位置への移動 (`set_selection`) で忘れる。
    pub(crate) auto_closed: Vec<crate::command::auto_pairs::AutoClosed>,
}

/// 選択を置くときに、自動で足した閉じ字の覚え (03 §15.7 の APR-3) を残すか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairMemory {
    /// 忘れる (選択を置き直す操作)。
    Forget,
    /// 残す (カーソルの移動と飛び越え。対の間を離れたかは入力の後に位置で確かめる)。
    Keep,
}

/// 表現不能の文字の強調 (文書, 作った Revision, 文書内のバイト範囲)。
pub(crate) type UnmappableMarks = (DocumentId, eve_view::Revision, Vec<(usize, usize)>);

/// エディタの状態の全体 (02 §4.1)。文書・View・Window、設定、端末の状態、出力 (Effect・EditorEvent) を持つ。
/// 文書の変更は `apply_transaction` / `undo` / `redo` だけを通る。
pub struct EditorState {
    /// Editor の「今」。Host が各メッセージの処理の前に `tick` で渡した値で、コマンドの実行中に読み直さない。
    pub(crate) now: Tick,
    /// ファイル監視の状態 (03 §9.5.1。v0.5 の M33)。監視の Port を `jobs` より先に手放す (宣言の順)。
    pub(crate) watch: crate::io::watch_doc::WatchState,
    /// ジョブの投入口 (`Ports.jobs`)。
    pub(crate) jobs: Rc<dyn JobSpawner>,
    pub(crate) paths: Arc<dyn Paths>,
    /// 内部レジスタ・ハンドルの表・貼り付けの token (クリップボード、`clipboard.rs`)。
    pub(crate) clipboard: crate::command::clipboard::ClipboardState,
    /// 端末と画面: 端末の能力・大きさ・編集面・バーの行数・マウスとヒントバーの ON / OFF・ドラッグの状態
    pub(crate) term: TermState,
    /// 出力: frontend への Effect・Host への EditorEvent・描き直しの要求・退避の更新の印
    pub(crate) out: OutputState,
    /// キーの表記: ヒント・パレット・ヘルプに出すキーの表記と、ユーザーのキーマップの項目
    pub(crate) keys: KeyLabels,
    /// UI: オーバーレイと保存の連鎖・パレット・メッセージ行とその履歴・終了の連鎖と保存中の終了・後で実行するコマンド
    pub(crate) ui: UiState,
    /// 検索: 文書内検索の状態・検索バー・再検索の予約・全件の検索のジョブ
    pub(crate) find: SearchSet,
    /// io: 投入したジョブの表・全保存・開いた後の移動先・スワップ・起動時の痕跡・確認の済んだ印・表現不能の印・ログの場所・システムの文字コード・設定の出所・閉じた文書の退避
    pub(crate) io: IoState,
    /// 設定: 設定の値・UI の言語・テーマのロールの色・ユーザーのテーマ
    pub(crate) settings: Settings,
    /// 文書の集合: 文書・View・Window・ID の採番・最近使った順
    pub(crate) docs: DocSet,
    /// ワークスペース: 決まったルートと、起動の引数のディレクトリの知らせの保留 (03 §12.7.1)
    pub(crate) workspace: crate::workspace::root::WorkspaceState,
}

/// 文書の集合: 文書・View・Window・ID の採番・最近使った順 (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct DocSet {
    pub(crate) documents: BTreeMap<DocumentId, Document>,
    pub(crate) views: BTreeMap<ViewId, View>,
    pub(crate) windows: Vec<Window>,
    pub(crate) next_id: u64,
    /// 次に振るペインの ID (文書・View・Window の ID とは別に振る。03 §9.9)。
    pub(crate) next_pane: u64,
    /// 文書ごとの、最後にフォーカスのあった View (03 §9.9 の PANE-1。ペインで初めて表示するときに写す元)。
    pub(crate) last_view: BTreeMap<DocumentId, ViewId>,
    /// 次に振る無題の通し番号 (起動ごとに 1 から。閉じても再利用しない、03 §9.8)。
    pub(crate) next_untitled: u32,
    /// 前に表示していた文書 (Window 全体の最近使った順。末尾が直近)。閉じた後に表示する文書を選ぶのに使う
    /// (ペインごとの順の次に見る、03 §9.9 の PANE-9)。
    pub(crate) recent: Vec<DocumentId>,
}

/// 設定: 設定の値・UI の言語・テーマのロールの色・ユーザーのテーマ (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct Settings {
    /// テーマのロールの表 (色深度に合う段。テーマか色深度が変わったときに作り直す、07 §8.6)。
    pub(crate) roles: std::sync::Arc<eve_view::RoleStyles>,
    /// テーマファイルから読んだテーマ (名前, テーマ)。`theme.name` が組込みでないときに使う。
    pub(crate) user_theme: Option<(String, eve_config::theme::Theme)>,
    /// 解決済みの設定 (07 §5.0 の公開キー)。起動時に Host が `Editor::set_config` で渡す。
    pub(crate) config: eve_config::Config,
    /// 公開キーの値の由来 (層・ファイル・行・条件、07 §3.5)。`config.show` が出す。起動時に Host が渡し、`config.reload` で
    /// 差し替える。
    pub(crate) config_origins: eve_config::Origins,
    /// 選択済みの UI の言語 (07 §17.1)。起動時に Host が `Editor::set_locale` で渡す。
    pub(crate) locale: eve_config::Locale,
    /// 選んだ言語の文言の表 (07 §17.4。同梱の表にユーザーの言語ファイルを重ねたもの。起動時に 1 回作り、実行中は変えない)。
    /// 言語を選ぶと、補う言語の同梱の表になる。
    pub(crate) catalog: std::sync::Arc<eve_config::Catalog>,
    /// 言語定義の集まり (組込みにユーザー層を重ねたもの、07 §9.6)。`ReadLanguages` の結果で差し替える。届くまでは組込みだけ。
    pub(crate) languages: std::sync::Arc<eve_config::LanguageSet>,
    /// 設定ファイルの `[[language]]` の定義 (起動時に Host が渡し、`config.reload` で差し替える。`ReadLanguages` に渡す)。
    pub(crate) config_languages: Vec<eve_config::LanguageDef>,
    /// 警告した、同じ層で重なった言語の組 (同じ組について 1 回、07 §9.6 の LANG-6 (d))。
    pub(crate) ambiguous_noted: BTreeSet<(String, String)>,
    /// 起動時の言語定義の読込を積んだ。
    pub(crate) languages_requested: bool,
    /// ユーザー層 (設定ファイルだけを重ねたもの。07 §3.1 の L0 + L2)。ワークスペース層を重ね直す土台と、「方向のみ」の比較の
    /// 下の層 (07 §12.3)。Host が渡さなければ `None` (ワークスペース層を読まない試験の起動)。
    pub(crate) user_layer: Option<eve_config::UserLayer>,
    /// 使っているワークスペース層 (`.eve/config.toml` を読んで分類したもの、07 §12.5)。読んでいなければ `None`。
    pub(crate) workspace_layer: Option<std::sync::Arc<eve_config::WorkspaceLayer>>,
    /// ワークスペース層の `[[language]]` の定義 (`source` は `.eve/config.toml` の絶対パス)。`ReadLanguages` に渡す。
    pub(crate) workspace_languages: Vec<eve_config::LanguageDef>,
    /// ワークスペース層の言語定義を重ねた集まり (ルートの下の文書の判定に使う、07 §3.6 の LAYER-1)。ワークスペース層に
    /// 言語定義が無ければ `None` (`languages` を使う)。
    pub(crate) workspace_language_set: Option<std::sync::Arc<eve_config::LanguageSet>>,
    /// ワークスペース層のファイルの表示名 (`.eve/config.toml`・`.eve/keymap.toml` の絶対パス。診断の一覧の `Enter` で開き、
    /// `config.reload` でユーザー層の診断と一緒に消さない)。読んでいなければ空。
    pub(crate) workspace_files: Vec<String>,
    /// `.eve/config.toml` の名前で出す、層の外の診断 (読まなかった理由・構文エラー・未対応の置き場所。分類の診断は重ねるたびに
    /// 足す)。
    pub(crate) workspace_notes: Vec<eve_config::Diagnostic>,
    /// 前回ワークスペース層を読んだときの `workspace.safe_directories` (`config.reload` で変わったら、一時の失敗でも前の層を
    /// 保たない、07 §12.5 の WSC-1)。
    pub(crate) workspace_safe_dirs: Option<Vec<String>>,
    /// `.editorconfig` の読込の通し番号 (07 §10.3 の EC-1)。
    pub(crate) editorconfig_seq: u64,
    /// 文書ごとの、最後に積んだ `.editorconfig` の読込の番号 (それより前の結果は捨てる)。
    pub(crate) editorconfig_latest: BTreeMap<DocumentId, u64>,
    /// `.editorconfig` の絶対パス → 一覧に置いた診断の中身の要約 (07 §10.3 の EC-6。`config.reload` で消さない)。
    pub(crate) editorconfig_reported: BTreeMap<String, u64>,
    /// 要約をメッセージ行に出した (`.editorconfig` の絶対パス, 中身の要約)。同じファイルの同じ中身はセッションで 1 回 (EC-6)。
    pub(crate) editorconfig_summarized: BTreeSet<(String, u64)>,
    /// `config.reload` で `.editorconfig` を読み直した回 (一時の失敗の知らせを、回ごと・ファイルごとに 1 回にする)。
    pub(crate) editorconfig_round: u64,
    /// 今の回で出した読み直しの知らせ (文言キー, `.editorconfig` のパス)。
    pub(crate) editorconfig_round_noted: BTreeSet<(&'static str, String)>,
}

/// io: 投入したジョブの表・全保存・開いた後の移動先・スワップ・起動時の痕跡・確認の済んだ印・表現不能の印・ログの場所・システムの文字コード・設定の出所・閉じた文書の退避 (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct IoState {
    /// 閉じた文書のうち、保存・退避先への書込が終わっていないものの控え (03 §9.2 の閉じる手順 (a)、§9.7.1、§9.8 の
    /// 不変条件 4)。保存が成功したら放し、失敗したら退避先に書き、それも失敗したら開き直す。
    pub(crate) closing: BTreeMap<DocumentId, crate::io::closing::ClosingDoc>,
    /// 置換中の計数と門 (「保存を中止して終了」の確定で見る。03 §9.7.1 の (c))。Host が渡すまでは、誰も上げない空の計数。
    pub(crate) replacing: crate::ReplacingCount,
    /// 設定の読込元 (`None` は設定ディレクトリの既定の 2 ファイル)。
    pub(crate) config_sources: Option<crate::io::config_reload::ConfigSources>,
    /// 最後に読み直した設定で `theme.name` を書いた所 (テーマが無いときの診断の場所、07 §8.7)。
    pub(crate) theme_name_at: Option<eve_config::KeyOrigin>,
    /// ユーザーの言語ファイルの事実 (起動時に bin が決めたもの、07 §17.4)。`config.reload` が使う。
    pub(crate) locale_files: crate::io::config_reload::LocaleFiles,
    /// `config.reload` で、選んだ言語のファイルが起動時から変わっていた (要約の後に再起動を促す)。
    pub(crate) locale_restart: bool,
    /// 未完了のジョブと、その結果の宛先。
    pub(crate) pending: BTreeMap<JobId, Pending>,
    /// 実行中の全保存 (`file.save_all`、03 §9.8)。無ければ `None`。
    pub(crate) save_all: Option<crate::io::save_all::SaveAll>,
    /// 読込が終わったらカーソルを移す位置 (行, 桁。ともに 1 始まり。起動時の `+行:桁`、07 §18.2)。
    pub(crate) open_jumps: BTreeMap<DocumentId, (usize, usize)>,
    /// 読込が終わったら一致の位置へ移る横断検索のジャンプ (03 §12.7.5 の「ジャンプ」)。
    pub(crate) ws_jumps: BTreeMap<DocumentId, crate::workspace::ws_search_ui::WsJump>,
    /// `file.open` の読込の表示の切り替え (先行表示の時点・完了の時点と、オーバーレイの間の保留。03 §9.2.1)。
    pub(crate) open_switch: BTreeMap<DocumentId, crate::io::partial_view::OpenSwitch>,
    /// 先行表示の間に `info.open.partial_end` を出した文書 (同じ文書の先行表示の間は 1 回だけ、03 §9.2.1)。
    pub(crate) partial_end_noted: BTreeSet<DocumentId>,
    /// 読込の失敗・取消しで閉じる文書のうち、オーバーレイ・検索バーの間は表示を移さずに待っているもの (文書 → 開いた
    /// 時点のペインと開く前の文書。03 §9.2.1 の「失敗・取消し・閉じる」、§9.9 の PANE-8 (b))。
    pub(crate) failed_holds: BTreeMap<DocumentId, Option<crate::io::open::OpenFrom>>,
    /// 標準入力の閉じる・終了の確認で「ここまでで開く」を選んだ後、読み終えたときの続き (文書, 続き) のうち、オーバーレイ・
    /// 検索バーの間は進めずに待っているもの (03 §9.2.2 の「閉じる・終了」。開いているほかの確認・入力を置き換えない)。
    pub(crate) stdin_conts: Vec<(DocumentId, crate::ui_model::overlay::Continuation)>,
    /// 履歴の破棄を通知した文書 (文書ごとに 1 回)。
    pub(crate) trim_notified: BTreeSet<DocumentId>,
    /// 表現不能の文字の強調 (文書, 作った Revision, 位置)。Revision が変わる (次の編集) まで残る。
    pub(crate) unmappable_marks: Option<UnmappableMarks>,
    /// swap-lite の予約 (03 §10.2)。
    pub(crate) swap: crate::io::swap::SwapState,
    /// 起動時の走査が見つけた置換途中の痕跡の提案 (新しい順。05 §4.6)。
    pub(crate) leftovers: Vec<crate::Leftover>,
    /// 区分 B / D の確認を承認した (文書, Revision)。同じ Revision の保存では確認を繰り返さない。
    pub(crate) lossy_ok: Option<(DocumentId, eve_view::Revision)>,
    /// 「読み取り専用を解除して保存」を承認した (文書, Revision)。同じ Revision の保存では確認を繰り返さない。
    pub(crate) readonly_ok: Option<(DocumentId, eve_view::Revision)>,
    /// エスケープ文字のつながりの確認で「このまま保存」を選んだ (文書, 結果の base Revision, 承認した結果) (03 §8.3.1 の
    /// 「承認」、§9.7 の `SaveApprovals`)。保存を投入するたびに、文書と今の Revision が同じならジョブに渡す。
    pub(crate) escape_merge_ok: Option<(
        DocumentId,
        eve_view::Revision,
        crate::jobs::EscapeMergeApproval,
    )>,
    /// ダングリングのリンクのリンク先への作成を承認した (文書, パス)。次の 1 回の保存で使って消す。
    pub(crate) link_create_ok: Option<(DocumentId, crate::FsPath)>,
    /// 名前を付けて保存の照合 (`CheckTarget`、03 §9.7 (a)) で得た保存先の識別 (文書 → (保存先のパス, 識別))。そのパスへの
    /// 保存が成功したら、文書の canonical をこれに替える (03 §12.7.6 の 2)。
    pub(crate) save_as_targets:
        BTreeMap<DocumentId, (crate::FsPath, crate::io::same_file::FileIdentity)>,
    /// `Esc` で取り消した読込のジョブ (結果が届くまで)。取り消し済みの読込は次の `Esc` を受け止めない (03 §12.7.6 の
    /// 細目 (9))。
    pub(crate) cancelled_loads: BTreeSet<JobId>,
    /// ほかのオーバーレイか検索バーが出ている間に届いた、名前を付けて保存の照合の結果 (届いた順。03 §12.7.6 の細目 (7))。
    pub(crate) held_save_as:
        std::collections::VecDeque<(Box<crate::io::save_as::SaveAsAsk>, crate::jobs::JobResult)>,
    /// ログファイルの場所 (設定の問題の要約に出す)。
    pub(crate) log_path: Option<String>,
    /// OS のロケール由来の文字コードのヒント。
    pub(crate) system_encoding: Option<crate::Encoding>,
    /// テキスト変換をメインスレッドで作る対象の大きさの上限 (既定は `TRANSFORM_SYNC_BYTES`。試験だけが feature
    /// `test-hooks` の口で小さくする、03 §15.9.1 の (e))。
    pub(crate) transform_sync_bytes: usize,
    /// 保存の連鎖の「変換を判定した」印 (文書ごと。03 §9.3.1 の SVT-4 (c))。連鎖の入口で「未判定」にし、保存ジョブを
    /// 投入する直前に 1 回だけ判定する。保存の成功で外す。
    pub(crate) save_transforms: BTreeMap<DocumentId, crate::io::save_transform::SaveTransform>,
    /// 保存中 (`Saving`、後続なし) に届いた同じ文書の保存要求の待ち行列 (文書ごとに深さ 1、03 §9.3 手順 4・§9.7 の全状態の
    /// 遷移表の `file.save` の列)。前の保存が `Saved` で終わったら再実行し、失敗・取消しでは捨てる。
    pub(crate) save_queue: BTreeMap<DocumentId, crate::io::save::QueuedSave>,
    /// 再実行を待つ保存要求 (届いた順)。オーバーレイ・検索バーが出ている間は再実行を保留し、閉じた後に流す (利用者が開いた
    /// 入力・確認を、再実行の確認・名前の入力で黙って置き換えない。03 §12.7.6 の細目 (7) の `held_save_as` と同じ)。
    pub(crate) held_queued_saves: Vec<(DocumentId, crate::io::save::QueuedSave)>,
    /// 前の保存の警告・エラーが表示中に再実行した文書。再実行の完了のメッセージは背景の知らせとして出し、表示中の警告を
    /// 置き換えない (履歴には残す)。
    pub(crate) quiet_save_done: BTreeSet<DocumentId>,
}

/// 検索: 文書内検索の状態・検索バー・再検索の予約・全件の検索のジョブ (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct SearchSet {
    /// 文書内検索の状態 (検索バーが開いている間)。
    pub(crate) search: Option<crate::search::search_state::SearchState>,
    /// 検索バー (開いている間)。
    pub(crate) search_bar: Option<crate::ui_model::search_bar::SearchBarState>,
    /// 編集で検索の結果が無効になった (Revision, 気づいた時刻)。入力が止まって 300 ms 後に再検索する (03 §12.2)。
    pub(crate) research: Option<(eve_view::Revision, Tick)>,
    /// 単発の検索ジョブ (進行中の 1 つだけ。`search.next` / `search.prev` と `select.add_next_match` で共有する)。
    pub(crate) find_job: Option<eve_view::JobId>,
    /// `select.all_matches` の全件の検索のジョブ (進行中の 1 つだけ。03 §4.5.1 の MCUR-3)。
    pub(crate) select_all_job: Option<eve_view::JobId>,
    /// 単発の検索ジョブを待つ間に同じ向きの次 / 前を押した回数 (行をまたぐ検索の規則。届いて移った後に続ける、03 §12.3.1)。
    pub(crate) find_presses: u32,
    /// 全件ジョブの結果を待っている次 / 前 (行をまたぐ検索の規則、03 §12.3.1 の「次 / 前」の (4))。
    pub(crate) find_wait: Option<crate::search::search_state::StepWait>,
    /// 行をまたぐ検索の規則の次 / 前の待ちを始めた時刻 (100 ms を過ぎたら件数の位置を待ちの表示にする)。
    pub(crate) find_since: Option<Tick>,
    /// 行の窓の核の大きさと連結の上限 (既定は定数。試験だけが feature `test-hooks` の口で小さくする、03 §12.3.1)。
    pub(crate) tuning: crate::search::SearchTuning,
    /// 実行中のすべて置換で、置換の文字列 1 つあたりに `<U+10FFNN>` にした私用文字の数 (03 §8.3.1。適用のときに
    /// 件数を掛けて `info.paste.pua_as_text` で知らせる。すべて置換は同時に 1 つだけ)。
    pub(crate) replace_all_pua: u64,
    /// 検索語と置換の文字列の履歴 (プロセスに 1 つ。メモリだけに持つ、03 §12.8 の SHI-1 / SHI-5)。
    pub(crate) history: crate::ui_model::search_history::SearchHistory,
}

/// UI: オーバーレイと保存の連鎖・パレット・メッセージ行とその履歴・終了の連鎖と保存中の終了・後で実行するコマンド (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct UiState {
    /// パレットから実行したコマンド (新しい順、直近 20 件。起動している間だけ、07 §11.4)。
    pub(crate) palette_recent: Vec<String>,
    /// 出ているオーバーレイ (確認・入力プロンプト)。モーダル。
    pub(crate) overlay: Option<crate::ui_model::overlay::Overlay>,
    /// 非同期に開いた確認の、1 文字のキーを受けない待ち (04 §8.3.1)。利用者の操作の中で開いた確認と、確認以外のオーバーレイでは
    /// `None`。`set_overlay` だけが作る。
    pub(crate) key_wait: Option<crate::ui_model::overlay::KeyWait>,
    /// 利用者の操作 (キー・文字・貼り付け・マウス・コマンド) の処理の中か。この間に開いた確認には待ちを当てない (04 §8.3.1 の
    /// CFW-1)。既定は偽 (入口が立てない限り、開いた確認は待つ側になる)。
    pub(crate) in_user_action: bool,
    /// 保存ジョブの完了後に続ける操作。
    pub(crate) continuations: BTreeMap<JobId, crate::ui_model::overlay::Continuation>,
    /// `Esc` で後続を取り消した保存ジョブ (03 §9.7 の `cancel_origin = User`)。取消しは送り済みで、結果を待つ。
    /// 「保存を中止して終了」(`cancel_origin = QuitAbort`) は `quit_abort` が表す。
    pub(crate) save_cancelled_by_user: BTreeSet<JobId>,
    /// 終了の連鎖 (`app.quit` で dirty な文書が 1 件以上、03 §9.8)。連鎖の外では `None`。
    pub(crate) quit_chain: Option<crate::ui_model::overlay::QuitChain>,
    /// 保存中に終了を求められている (03 §9.7 (f))。
    pub(crate) quit_wait: Option<crate::ui_model::quit_saving::QuitWait>,
    /// 終了を進めるのを保留している (ほかの保存の連鎖の確認・入力などが片付いたら進める。03 §9.7 の「終了を進める前に
    /// 待つもの」)。
    pub(crate) quit_resume: bool,
    /// 「保存を中止して終了」の最中 (保存ジョブがすべて終わったら終了する)。
    pub(crate) quit_abort: Option<crate::ui_model::quit_saving::QuitAbort>,
    /// 今の終了の要求の終了コード (`app.quit` / `app.save_and_quit` は 0、`app.quit_with_error` は 4。07 §18.4)。
    /// 終了の要求のたびに置き直す。
    pub(crate) quit_code: u8,
    /// 設定・キーマップ・テーマのファイルの診断 (ファイルの表示名, 診断)。最後に読んだときのもの
    /// (`config.show_diagnostics`、07 §4.3)。診断の無いファイルは載せない。
    pub(crate) config_diagnostics: Vec<(String, Vec<eve_config::Diagnostic>)>,
    /// 言語ファイル・言語の選択の診断の表示名 (`HostReport::LocaleDiagnostics` で渡されたもの、07 §17.4)。文言は補う言語の
    /// 同梱の表で出し、`config.reload` でも残す。表示名の文字列ではなく、渡された経路で見分ける。
    pub(crate) locale_reports: std::collections::BTreeSet<String>,
    /// 表示中のメッセージ (解決済み)。
    pub(crate) message: Option<crate::ui_model::message::ShownMessage>,
    /// 未読のメッセージの数。
    pub(crate) unread: u16,
    /// メッセージの履歴 (古い順。上限 `message::HISTORY_MAX`、04 §8.9)。
    pub(crate) message_log: std::collections::VecDeque<crate::ui_model::message::LoggedMessage>,
    /// パレットの候補 (`hidden` を除く登録済みコマンド。CommandId 順)。
    pub(crate) palette_entries: Vec<crate::ui_model::palette::PaletteEntry>,
    /// パレットで選ばれ、Editor が次に実行するコマンド。
    pub(crate) deferred_command: Option<(String, crate::command::Args)>,
}

/// キーの表記: ヒント・パレット・ヘルプに出すキーの表記と、ユーザーのキーマップの項目 (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct KeyLabels {
    /// `config.reload` の途中: 解析したキーマップと、`config.toml` で変わった項目 (Editor が受け取って差し替える)。
    pub(crate) reloaded: Option<(eve_config::KeymapFile, Vec<&'static str>)>,
    /// 今のユーザー層のキーマップの割当 (再読込で変わったかを比べる)。
    pub(crate) user_keymap_entries: Option<Vec<eve_config::KeymapEntry>>,
    /// ワークスペース層のキーマップ (`.eve/keymap.toml`、07 §7.4 の WKEY-1)。ユーザー層を替えたときに検証し直すために持つ。
    pub(crate) workspace_keymap_file: Option<eve_config::KeymapFile>,
    /// ワークスペース層の読込の途中: 届いたキーマップ (Editor が受け取って層を差し替える。`Some(None)` は層を外す) と、
    /// 診断を出すファイルの表示名 (`.eve/keymap.toml` の絶対パス)。
    pub(crate) workspace_keymap_pending: Option<(Option<eve_config::KeymapFile>, String)>,
    /// `{key:<command_id>}` の解決用のキー表記 (コマンド → 第一割当)。
    pub(crate) key_labels: BTreeMap<String, String>,
    /// コマンド → 第一割当のストローク列 (ヒントバーの逆引き)。
    pub(crate) key_seqs: BTreeMap<String, Vec<eve_view::KeyStroke>>,
    /// すべての割当をコマンドごとに集めたもの (ヘルプのキー一覧、04 §8.6)。
    pub(crate) key_all: BTreeMap<String, Vec<crate::ui_model::help::KeyEntry>>,
}

/// 出力: frontend への Effect・Host への EditorEvent・描き直しの要求・退避の更新の印 (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct OutputState {
    pub(crate) effects: Vec<Effect>,
    pub(crate) events: Vec<EditorEvent>,
    pub(crate) snapshot_updates: BTreeSet<DocumentId>,
    pub(crate) needs_render: bool,
}

/// 端末と画面: 端末の能力・大きさ・編集面・バーの行数・マウスとヒントバーの ON / OFF・ドラッグの状態 (`EditorState` の部分、docs/review/v0.3-findings.md の STR-B2)。
pub(crate) struct TermState {
    pub(crate) caps: Capabilities,
    /// Window の編集面の大きさ (セル)。ページ移動などが使う。
    pub(crate) viewport: (u16, u16),
    /// 左ボタンのドラッグ中の状態 (docs/03 §5.8.1)。
    pub(crate) mouse_drag: Option<crate::view::mouse::Drag>,
    /// 直前の左の押下 (多重クリックの数え。docs/03 §5.8.2 の CLK-1)。ほかの入力で捨てる。
    pub(crate) mouse_click: Option<crate::view::mouse::Click>,
    /// マウスの取得が有効か (`ui.mouse` の初期値。`ui.toggle_mouse` で変わる)。
    pub(crate) mouse_on: bool,
    /// ヒントバーを出すか (`ui.hint_bar` の初期値。`ui.toggle_hint_bar` で変わる、FR-504)。
    pub(crate) hint_bar_on: bool,
    /// 検索バーが取る行数 (0 か 1)。編集面はその分だけ縮む。
    pub(crate) bar_rows: u16,
    /// タブラインが取る行数 (0 か 1。FR-510、03 §9.9 の PANE-12 (b))。編集面はその分だけ縮む。
    pub(crate) tab_rows: u16,
    /// ホストが渡した編集面の大きさ (検索バーの分を引く前)。
    pub(crate) surface: (u16, u16),
    /// 全 View の可視の大きさを 1 回求めたもの (全 View のスクロールを調整する間だけ。`with_view_sizes`)。
    pub(crate) view_sizes: Option<BTreeMap<ViewId, (u16, u16)>>,
}

impl EditorState {
    /// 空の状態を作る (文書なし・既定の設定)。`caps` は端末の能力、`jobs` はジョブの投入口、`paths` は各ディレクトリ。
    pub fn new(caps: Capabilities, jobs: Rc<dyn JobSpawner>, paths: Arc<dyn Paths>) -> EditorState {
        EditorState {
            now: Tick(0),
            watch: Default::default(),
            jobs,
            paths,
            clipboard: Default::default(),
            term: TermState {
                caps,
                viewport: (80, 24),
                bar_rows: 0,
                tab_rows: 0,
                surface: (80, 24),
                view_sizes: None,
                mouse_drag: None,
                mouse_click: None,
                mouse_on: true,
                hint_bar_on: true,
            },
            out: OutputState {
                effects: Vec::new(),
                events: Vec::new(),
                snapshot_updates: BTreeSet::new(),
                needs_render: true,
            },
            keys: KeyLabels {
                key_labels: BTreeMap::new(),
                key_seqs: BTreeMap::new(),
                key_all: BTreeMap::new(),
                reloaded: None,
                user_keymap_entries: None,
                workspace_keymap_file: None,
                workspace_keymap_pending: None,
            },
            ui: UiState {
                overlay: None,
                key_wait: None,
                in_user_action: false,
                continuations: BTreeMap::new(),
                save_cancelled_by_user: BTreeSet::new(),
                quit_chain: None,
                quit_wait: None,
                quit_resume: false,
                quit_abort: None,
                quit_code: 0,
                config_diagnostics: Vec::new(),
                locale_reports: std::collections::BTreeSet::new(),
                message: None,
                unread: 0,
                message_log: std::collections::VecDeque::new(),
                palette_entries: Vec::new(),
                deferred_command: None,
                palette_recent: Vec::new(),
            },
            find: SearchSet {
                search: None,
                search_bar: None,
                research: None,
                find_job: None,
                select_all_job: None,
                find_presses: 0,
                find_wait: None,
                find_since: None,
                tuning: crate::search::SearchTuning::default(),
                replace_all_pua: 0,
                history: crate::ui_model::search_history::SearchHistory::default(),
            },
            io: IoState {
                closing: BTreeMap::new(),
                replacing: crate::ReplacingCount::default(),
                pending: BTreeMap::new(),
                save_all: None,
                open_jumps: BTreeMap::new(),
                ws_jumps: BTreeMap::new(),
                open_switch: BTreeMap::new(),
                partial_end_noted: BTreeSet::new(),
                failed_holds: BTreeMap::new(),
                stdin_conts: Vec::new(),
                trim_notified: BTreeSet::new(),
                unmappable_marks: None,
                swap: Default::default(),
                leftovers: Vec::new(),
                lossy_ok: None,
                readonly_ok: None,
                escape_merge_ok: None,
                link_create_ok: None,
                save_as_targets: BTreeMap::new(),
                held_save_as: std::collections::VecDeque::new(),
                cancelled_loads: BTreeSet::new(),
                system_encoding: None,
                transform_sync_bytes: crate::document::transform::TRANSFORM_SYNC_BYTES,
                save_transforms: BTreeMap::new(),
                save_queue: BTreeMap::new(),
                held_queued_saves: Vec::new(),
                quiet_save_done: BTreeSet::new(),
                log_path: None,
                config_sources: None,
                theme_name_at: None,
                locale_files: crate::io::config_reload::LocaleFiles::default(),
                locale_restart: false,
            },
            settings: Settings {
                config: eve_config::Config::default(),
                config_origins: eve_config::Origins::default(),
                locale: eve_config::Locale::default(),
                catalog: eve_config::Catalog::builtin_shared(eve_config::Locale::default()),
                user_theme: None,
                languages: std::sync::Arc::new(eve_config::LanguageSet::builtin()),
                config_languages: Vec::new(),
                ambiguous_noted: BTreeSet::new(),
                languages_requested: false,
                user_layer: None,
                workspace_layer: None,
                workspace_languages: Vec::new(),
                workspace_language_set: None,
                workspace_files: Vec::new(),
                workspace_notes: Vec::new(),
                workspace_safe_dirs: None,
                editorconfig_seq: 0,
                editorconfig_latest: BTreeMap::new(),
                editorconfig_reported: BTreeMap::new(),
                editorconfig_summarized: BTreeSet::new(),
                editorconfig_round: 0,
                editorconfig_round_noted: BTreeSet::new(),
                roles: std::sync::Arc::new(crate::layout::theme::resolve(
                    "default",
                    eve_view::ColorDepth::TrueColor,
                )),
            },
            docs: DocSet {
                documents: BTreeMap::new(),
                views: BTreeMap::new(),
                windows: Vec::new(),
                next_id: 1,
                next_pane: 1,
                last_view: BTreeMap::new(),
                next_untitled: 1,
                recent: Vec::new(),
            },
            workspace: crate::workspace::root::WorkspaceState::default(),
        }
    }

    /// 今の設定。
    pub fn config(&self) -> &eve_config::Config {
        &self.settings.config
    }

    /// 設定を差し替え、持っている文書の表示設定にも写す。
    pub fn set_config(&mut self, config: eve_config::Config) {
        let old_wrap = self.config_wrap();
        let theme_changed = self.settings.config.theme_name != config.theme_name
            || self.settings.config.theme_background != config.theme_background;
        let line_numbers_changed = self.settings.config.line_numbers != config.line_numbers;
        let old_gutters = line_numbers_changed.then(|| self.gutter_widths());
        self.term.mouse_on = config.mouse;
        self.term.hint_bar_on = config.hint_bar;
        self.settings.config = config;
        // 文書ごとの値 (タブの幅・字下げ) は文書の言語と設定から決め直す (07 §3.6 の LAYER-3)
        self.refresh_all_doc_settings();
        // `view.line_numbers` は即時に効く (03 §14.7 の LNO-1)。ガターの幅が変わって本文の桁数が変わった View は、折り返しの
        // 表示行を先頭の論理行の最初に戻し (§14.3.1 の「リサイズ・設定変更」)、カーソルが見えるようにする
        if let Some(old) = old_gutters {
            self.refit_gutter_changes(&old);
        }
        // 折り返しの設定は View ごとの状態で、設定の差し替えで既存の View にも写す。
        // 変わっていなければ写さない (再読込で、`view.toggle_wrap` で切り替えた状態を戻さない)
        let wrap = self.config_wrap();
        if wrap != old_wrap {
            let views: Vec<ViewId> = self.docs.views.keys().copied().collect();
            for v in views {
                self.set_wrap(v, wrap);
            }
        }
        if theme_changed {
            self.refresh_roles();
        }
        // `ui.tab_line` は即時に効く (03 §9.9 の PANE-12 (f))
        self.sync_tab_line();
        // `file.watch.enabled`・`file.reload_on_external_change` は即時に効く (監視を張る・外す、03 §9.5.1 の WATCH-1)
        self.watch_reconfigure();
        self.out.needs_render = true;
    }

    /// 各 View のガターの幅 (表示するペインの桁数で決まる、03 §14.7 の LNO-4)。
    fn gutter_widths(&self) -> BTreeMap<ViewId, u16> {
        self.all_view_sizes()
            .into_iter()
            .filter_map(|(id, (cols, _))| {
                let doc = self.docs.documents.get(&self.docs.views.get(&id)?.doc)?;
                Some((id, crate::layout::gutter_width(doc, usize::from(cols))))
            })
            .collect()
    }

    /// ガターの幅が `old` から変わった View の `wrap_idx` を 0 に戻し、カーソルが見えるようにする (03 §14.3.1 の
    /// 「リサイズ・設定変更」)。
    fn refit_gutter_changes(&mut self, old: &BTreeMap<ViewId, u16>) {
        let changed: Vec<ViewId> = self
            .gutter_widths()
            .into_iter()
            .filter(|(id, w)| old.get(id) != Some(w))
            .map(|(id, _)| id)
            .collect();
        if changed.is_empty() {
            return;
        }
        self.with_view_sizes(|st| {
            for v in changed {
                if let Some(view) = st.docs.views.get_mut(&v) {
                    view.scroll.wrap_idx = 0;
                }
                st.ensure_cursor_visible(v);
            }
        });
    }

    /// 設定 (`view.wrap` / `view.wrap_indent` / `view.wrap_kinsoku`) から作った折り返しの設定。
    pub fn config_wrap(&self) -> crate::layout::WrapSettings {
        use crate::layout::{WrapMode, WrapSettings};
        let c = &self.settings.config;
        WrapSettings {
            mode: match c.wrap {
                eve_config::WrapMode::Off => WrapMode::Off,
                eve_config::WrapMode::Soft => WrapMode::Soft,
                eve_config::WrapMode::Word => WrapMode::Word,
            },
            indent_same: c.wrap_indent == eve_config::WrapIndent::Same,
            kinsoku: c.wrap_kinsoku,
        }
    }

    /// UI の言語を選ぶ。以後の文言はその言語の同梱のカタログ (同梱していない言語は補う言語 `en`) で解決する。
    /// ユーザーの言語ファイルを重ねた表は、この後に [`EditorState::set_catalog`] で渡す。
    pub fn set_locale(&mut self, locale: eve_config::Locale) {
        self.settings.locale = locale;
        self.settings.catalog = eve_config::Catalog::builtin_shared(locale);
        self.out.needs_render = true;
    }

    /// 選んだ言語の文言の表を差し替える (同梱の表にユーザーの言語ファイルを重ねたもの、07 §17.4)。
    pub fn set_catalog(&mut self, catalog: std::sync::Arc<eve_config::Catalog>) {
        self.settings.catalog = catalog;
        self.out.needs_render = true;
    }

    /// 選択中の UI の言語。
    pub fn locale(&self) -> eve_config::Locale {
        self.settings.locale
    }

    /// 設定から決まる表示の設定 (文書ごとの値は `doc_settings` が重ねる)。空白の可視化の値は、ここからだけ写す (03 §13.2.1)。
    // spec: 03 §13.2.1
    pub(crate) fn display_settings(&self) -> crate::document::DisplaySettings {
        crate::document::DisplaySettings {
            tab_width: self.settings.config.tab_width,
            ambiguous_wide: self.settings.config.ambiguous_width == 2,
            show_whitespace: self.settings.config.show_whitespace,
            line_numbers: self.settings.config.line_numbers,
        }
    }

    /// ログファイルの場所を設定する (設定の問題の要約 `msg.config.problems` の `{log}`)。
    pub fn set_log_path(&mut self, path: Option<String>) {
        self.io.log_path = path;
    }

    /// OS のロケール由来の文字コードのヒントを設定する (`file.default_encoding = "system"` が使う、05 §6)。
    pub fn set_system_encoding(&mut self, encoding: Option<crate::Encoding>) {
        self.io.system_encoding = encoding;
    }

    /// `file.default_line_ending` の実際の改行 (`native` は OS に従う)。既存のファイルの改行の判定に使うので、ワークスペース層を
    /// 除いた値 (07 §3.6 の LAYER-4 の (1)(2)(8))。
    pub(crate) fn config_eol(&self) -> eve_text::LineEnding {
        line_ending_of(self.user_doc_values().default_line_ending.value)
    }

    /// `file.long_line_threshold` (長大行の閾値、バイト)。
    pub(crate) fn config_long_line_threshold(&self) -> usize {
        usize::try_from(self.settings.config.long_line_threshold).unwrap_or(usize::MAX)
    }

    /// 新規文書 (無題・存在しないパス)。文字コードと新しく挿入する改行は `file.default_*` (07 §5.2)。パスの無い文書として
    /// 決め (07 §3.6 の LAYER-4。無題は (1)(2)(6)(8))、存在しないパスの文書は、パスを付けた後に [`Self::set_new_file_format`]
    /// で決め直す。
    pub(crate) fn blank_document(&self) -> Document {
        let mut doc = Document::new_untitled();
        // 無題・存在しないパスで作った文書の印 (保存するまで、設定が届いたら形を決め直す、07 §3.6 の LAYER-4)
        doc.new_file = true;
        self.set_new_file_format(&mut doc);
        doc.display = self.display_settings();
        doc.indent = crate::document::IndentSettings {
            unit: self.settings.config.indent_unit,
            width: self.settings.config.indent_width,
        };
        doc
    }

    /// 新しいファイルの文書の文字コードと改行を、文書ごとの値 (07 §3.6 の LAYER-4) で決める。
    pub(crate) fn set_new_file_format(&self, doc: &mut Document) {
        use eve_config::DefaultEncoding;
        let v = self.doc_values_of(doc);
        let (encoding, has_bom) = match v.default_encoding.value {
            DefaultEncoding::Utf8 => (crate::Encoding::Utf8, false),
            // `system` は OS ロケール由来のヒント (05 §6)。ヒントが無ければ UTF-8
            DefaultEncoding::System => (
                self.io.system_encoding.unwrap_or(crate::Encoding::Utf8),
                false,
            ),
            DefaultEncoding::Utf8Bom => (crate::Encoding::Utf8, true),
            DefaultEncoding::Utf16Le => (crate::Encoding::Utf16Le, true),
            DefaultEncoding::Utf16Be => (crate::Encoding::Utf16Be, true),
            DefaultEncoding::ShiftJis => (crate::Encoding::ShiftJis, false),
            DefaultEncoding::EucJp => (crate::Encoding::EucJp, false),
            DefaultEncoding::Iso2022Jp => (crate::Encoding::Iso2022Jp, false),
        };
        doc.format.encoding = encoding;
        doc.format.has_bom = has_bom;
        doc.format.default_eol = line_ending_of(v.default_line_ending.value);
    }

    /// まだ編集も保存もしていない新しいファイルの文書 (存在しないパスで開いた文書と、標準入力でない無題の文書) の文字コードと
    /// 改行を決め直す (ワークスペース層が届いた後と、`config.reload` の後。07 §3.6 の LAYER-4。編集した後は決め直さない)。
    pub(crate) fn refresh_new_file_formats(&mut self) {
        let ids: Vec<eve_view::DocumentId> = self.docs.documents.keys().copied().collect();
        for id in ids {
            self.refresh_new_file_format(id);
        }
    }

    /// 文書 `id` が、まだ編集も保存もしていない新しいファイルの文書 (利用者が改行・文字コードを選んでいない) なら、文字コードと
    /// 改行を決め直す (07 §3.6 の LAYER-4。`.editorconfig` の値が届いたとき、EC-1)。新しいファイルの文書かは、作ったときの
    /// 経路の印 (`Document.new_file`) で決める (外部で消えて「新規として保持」した文書は、Stamp が無くても既存の本文の形を
    /// 保つ)。その文書の保存を待っている間 (未編集の保存の照合・名前を付けて保存の保存先の照合を含む) も決め直さない
    /// (保存を頼んだときに見ていた形と、書く形・文書の形が食い違わないように)。
    pub(crate) fn refresh_new_file_format(&mut self, id: DocumentId) {
        let fresh = !self.save_in_progress(id)
            && self.docs.documents.get(&id).is_some_and(|d| {
                d.new_file
                    && d.disk_stamp.is_none()
                    && !d.format_chosen
                    && d.stdin.is_none()
                    && d.load_state == crate::document::LoadState::Ready
                    && !d.is_dirty()
                    && !d.history().can_undo()
            });
        if !fresh {
            return;
        }
        let Some(mut d) = self.docs.documents.remove(&id) else {
            return;
        };
        self.set_new_file_format(&mut d);
        self.docs.documents.insert(id, d);
        self.out.needs_render = true;
    }

    /// 無題の文書の表示名 (`status.untitled` に文書の通し番号を入れたもの、03 §9.8 の「無題の採番」)。
    pub(crate) fn untitled_label(&self, doc: &Document) -> String {
        let n = doc.untitled_no.unwrap_or(1).to_string();
        self.catalog().render(
            crate::ui_model::keys::STATUS_UNTITLED,
            &[("n", &n)],
            &|_| None,
        )
    }

    /// 読込の完了などで、既に採番した文書の中身を差し替える。表示設定を写す。
    pub(crate) fn put_document(&mut self, id: DocumentId, mut doc: Document) {
        doc.display = self.display_settings();
        // 同じ文書を差し替える (読込の完了・開き直し) ときは、Revision を旧文書の続きから振る。文書ごとに単調増加にして
        // (03 §17.1)、差し替えの前に投入したジョブの結果を Revision の照合で必ず古いと判定する
        // (docs/review/v0.3-findings.md の SAF-06)
        if let Some(old) = self.docs.documents.get(&id) {
            doc.continue_revision(old.revision());
            doc.untitled_no = doc.untitled_no.or(old.untitled_no);
            // 同じファイルの判定の識別 (03 §12.7.6) は、読込の途中に `Identity` で受けたものを引き継ぐ
            doc.inherit_identity(old);
            // 言語は引き継ぐ (再読込・開き直しで判定し直さない、07 §9.6 の LANG-7)。読込中の仮の文書はまだ決めていない
            doc.language.clone_from(&old.language);
            // `.editorconfig` の値も引き継ぐ (同じパスの再読込・開き直しで読み直さない、07 §10.3 の EC-1)
            doc.editorconfig.clone_from(&old.editorconfig);
        }
        self.docs.documents.insert(id, doc);
        self.clamp_views_of(id);
        // ジャンプ履歴の項目も新しい本文に収める (03 §5.9 の JMP-4)
        self.settle_jumps_of(id);
        // 言語 (読込の完了で初めて判定する。再読込・開き直しは前の言語を保つ、07 §9.6 の LANG-7) と文書ごとの値
        self.settle_language(id);
    }

    /// 本文を差し替えた文書 `doc` の全 View の選択とスクロールを、新しい本文の範囲と書記素の境界に収める (差し替えの経路が
    /// 位置を決め直す前の安全網。どの View も範囲の外・char の境界でない位置を指したままにしない、03 §9.9 の PANE-8 (e))。
    fn clamp_views_of(&mut self, doc: DocumentId) {
        let Some(d) = self.docs.documents.get(&doc) else {
            return;
        };
        let t = d.text();
        let len = t.len_bytes();
        let clamp = |o: ByteOff| ByteOff(o.0.min(len));
        for v in self.docs.views.values_mut().filter(|v| v.doc == doc) {
            v.selection = v
                .selection
                .transform(t, |r| eve_text::Range::new(clamp(r.anchor), clamp(r.head)));
            // 本文を差し替えたので、自動で足した閉じ字の覚えは古い本文の位置 (03 §15.7 の APR-3)
            v.auto_closed.clear();
            let top = t.line_to_byte(t.byte_to_line(clamp(v.scroll.top)));
            if top != v.scroll.top {
                v.scroll.top = top;
                v.scroll.wrap_idx = 0;
            }
        }
    }

    /// 退避用の公開物が変わった文書として記録する (03 §6.5 手順 12。保存の完了・読込の完了)。
    pub(crate) fn mark_snapshot_update(&mut self, doc: DocumentId) {
        self.out.snapshot_updates.insert(doc);
    }

    /// 文書・View・Window の ID を振る (閉じた後も再利用しない)。
    pub(crate) fn fresh_id(&mut self) -> u64 {
        let id = self.docs.next_id;
        self.docs.next_id += 1;
        id
    }

    /// 編集面の大きさ (列, 行)。端末の大きさから検索バーなどの行を引いたもの (行は 1 以上)。ペインに分けた後の各 View の
    /// 可視の大きさは `view_size`。
    pub fn viewport(&self) -> (u16, u16) {
        self.term.viewport
    }

    /// タブラインの出し入れを今の文書の数と設定に合わせる (03 §9.9 の PANE-12 (b))。変われば編集面の行数が変わり、各 View の
    /// 選択は変えずに、カーソルが隠れるときだけ最小限スクロールする (`apply_viewport`)。文書の数・設定・置き換えの読込の
    /// 状態が変わり得る所 (入力・ジョブの結果・時刻の後、Frame を作る前) で呼ぶ。
    pub(crate) fn sync_tab_line(&mut self) {
        let (cols, rows) = self.term.surface;
        self.apply_viewport(cols, rows);
    }

    /// 端末の大きさ (列, 行) を設定し、バーの分を引いた編集面に反映する。大きさが変わればカーソルが見えるようにスクロールする。
    pub fn set_viewport(&mut self, cols: u16, rows: u16) {
        self.term.surface = (cols, rows);
        self.apply_viewport(cols, rows);
    }

    /// 編集面の大きさを、検索バーとタブラインの分を引いて反映する。タブラインを出すかもここで決める (出すと編集面が
    /// `TAB_LINE_MIN_SURFACE` 行を割るときは出さない、03 §9.9 の PANE-12 (b))。
    pub(crate) fn apply_viewport(&mut self, cols: u16, rows: u16) {
        let rows = rows.saturating_sub(self.term.bar_rows);
        let tab_rows = u16::from(
            self.tab_line_wanted() && rows > crate::ui_model::tab_line::TAB_LINE_MIN_SURFACE,
        );
        if self.term.tab_rows != tab_rows {
            self.term.tab_rows = tab_rows;
            self.out.needs_render = true;
        }
        let rows = rows.saturating_sub(tab_rows).max(1);
        if self.term.viewport != (cols, rows) {
            // 折り返し幅は View を表示するペインの本文の桁数で決まる。端末の桁数が同じでも、縮退表示 (03 §9.9 の PANE-4 (b))
            // に出入りするとペインの幅が変わるので、変える前と後の本文の桁数を View ごとに比べる (03 §14.3.1 の
            // 「リサイズ・設定変更」、§9.9 の PANE-12 (b))。行数だけの変化では先頭の表示行を保つ
            let before = self.all_view_sizes();
            self.term.viewport = (cols, rows);
            self.out.needs_render = true;
            // 画面の大きさが変わっても、カーソルが見えるようにする (配置は 1 回だけ求める)
            let views: Vec<ViewId> = self.docs.views.keys().copied().collect();
            self.with_view_sizes(|st| {
                for v in views {
                    // 折り返し幅が変わったので、先頭の論理行の最初の表示行に戻す (03 §14.3.1)
                    let cols_changed = before.get(&v).map(|s| s.0) != Some(st.view_size(v).0);
                    if cols_changed && let Some(view) = st.docs.views.get_mut(&v) {
                        view.scroll.wrap_idx = 0;
                    }
                    st.ensure_cursor_visible(v);
                }
            });
            // 縮退表示に入った・出た (03 §9.9 の PANE-4 (b))
            self.refresh_collapse();
        }
    }

    /// 端末の能力を差し替える。色の深さが変われば、テーマの色を解決し直す。
    pub fn set_caps(&mut self, caps: Capabilities) {
        let depth_changed = self.term.caps.color_depth != caps.color_depth;
        self.term.caps = caps;
        if depth_changed {
            self.refresh_roles();
        }
        self.out.needs_render = true;
    }

    /// Editor の「今」(Host が `tick` で渡した最後の値)。
    pub fn now(&self) -> Tick {
        self.now
    }

    // ---------- 文書・View・Window ----------

    /// 文書を追加し、それを表示する View を作る (カーソルは先頭)。文書の ID は閉じた後も再利用しない。
    pub fn add_document(&mut self, mut doc: Document) -> (DocumentId, ViewId) {
        doc.display = self.display_settings();
        if doc.path.is_none() && doc.untitled_no.is_none() {
            doc.untitled_no = Some(self.docs.next_untitled);
            self.docs.next_untitled = self.docs.next_untitled.saturating_add(1);
        }
        let doc_id = DocumentId(self.fresh_id());
        self.docs.documents.insert(doc_id, doc);
        self.settle_language(doc_id);
        let view_id = self.add_view(doc_id);
        self.out
            .events
            .push(EditorEvent::DocumentOpened { doc: doc_id });
        self.out.snapshot_updates.insert(doc_id);
        self.out.needs_render = true;
        (doc_id, view_id)
    }

    /// 新しく挿入する改行だけを変える (本文を変えないメタデータの変更。Undo の対象外・dirty にしない、03 §8.4)。
    pub fn set_default_eol(&mut self, doc: DocumentId, eol: eve_text::LineEnding) {
        if let Some(d) = self.docs.documents.get_mut(&doc) {
            d.format.default_eol = eol;
            // 明示の選択: 新しいファイルの形を設定から決め直さない (07 §3.6 の LAYER-4)
            d.format_chosen = true;
            self.out.needs_render = true;
        }
    }

    /// 文書 `doc` を表示する View を作る (カーソルは先頭)。
    pub fn add_view(&mut self, doc: DocumentId) -> ViewId {
        let id = ViewId(self.fresh_id());
        self.docs.views.insert(
            id,
            View {
                doc,
                selection: Selection::point(ByteOff(0)),
                scroll: ScrollPos::default(),
                goal_dcol: None,
                wrap: self.config_wrap(),
                cursor_affinity: Default::default(),
                word_match: None,
                bracket: None,
                expand_history: None,
                box_mode: false,
                box_mark: None,
                auto_closed: Vec::new(),
            },
        );
        id
    }

    /// 開いている文書の数。
    pub fn documents_len(&self) -> usize {
        self.docs.documents.len()
    }

    /// 文書。閉じた・無い ID は `None`。
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.docs.documents.get(&id)
    }

    /// 文書の形式・読み取り専用の理由・パスなどを更新するための可変参照 (テキストは `apply` でしか変えられない)。
    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.docs.documents.get_mut(&id)
    }

    /// 先頭可視行を設定する (行頭へ丸める)。
    pub fn set_scroll_top(&mut self, view: ViewId, pos: ByteOff) {
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let Some(d) = self.docs.documents.get(&v.doc) else {
            return;
        };
        let text = d.text();
        v.scroll.top = text.line_to_byte(text.byte_to_line(pos));
        v.scroll.wrap_idx = 0;
        self.out.needs_render = true;
    }

    /// View。無い ID は `None`。
    pub fn view(&self, id: ViewId) -> Option<&View> {
        self.docs.views.get(&id)
    }

    /// Window。無い ID は `None`。
    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.docs.windows.iter().find(|w| w.id == id)
    }

    /// Window のフォーカスのペインが表示している View。
    pub fn window_view(&self, id: WindowId) -> Option<ViewId> {
        self.window(id)?.focused_pane().map(|p| p.view)
    }

    /// 最初の Window (v0.x は 1 つ)。
    pub fn first_window(&self) -> Option<WindowId> {
        self.docs.windows.first().map(|w| w.id)
    }

    /// 入力と表示の対象の Window。v0.x は Window が 1 つだけなので最初の Window (docs/review/v0.3-findings.md の STR-B2:
    /// 単一 Window の前提をここに集める)。その中の対象のペインは `focused_pane`。
    pub(crate) fn focused_window(&self) -> Option<WindowId> {
        self.first_window()
    }

    /// `focused_window` のフォーカスのペインが表示している View (03 §9.9 の PANE-13)。
    pub(crate) fn focused_view(&self) -> Option<ViewId> {
        self.focused_window().and_then(|w| self.window_view(w))
    }

    // ---------- 出力 ----------

    /// frontend への Effect (02 §6.3) を積む。
    pub fn push_effect(&mut self, e: Effect) {
        self.out.effects.push(e);
    }

    /// 積んだ Effect を積んだ順に取り出す (空にする)。
    pub fn drain_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.out.effects)
    }

    /// Host への `EditorEvent` を積む。
    pub fn push_event(&mut self, e: EditorEvent) {
        self.out.events.push(e);
    }

    /// 積んだ `EditorEvent` を積んだ順に取り出す (空にする)。
    pub fn drain_events(&mut self) -> Vec<EditorEvent> {
        std::mem::take(&mut self.out.events)
    }

    /// 前回の呼び出しの後に、退避用の公開物 (`DocSnapshot`) が変わった文書を ID の順に取り出す (空にする。03 §6.5 手順 12)。
    pub fn take_snapshot_updates(&mut self) -> Vec<DocumentId> {
        std::mem::take(&mut self.out.snapshot_updates)
            .into_iter()
            .collect()
    }

    /// 前回の Frame の後に、描き直しが要る変化があった。
    pub fn needs_render(&self) -> bool {
        self.out.needs_render
    }

    /// Frame を生成した後に呼ぶ。
    pub fn mark_rendered(&mut self) {
        self.out.needs_render = false;
    }

    /// 描き直しを要求する。
    pub fn mark_dirty_render(&mut self) {
        self.out.needs_render = true;
    }

    // ---------- 変更の唯一の経路 ----------

    /// Transaction を適用し、全 View の Selection・スクロールを写像し、通知を積む (03 §6.5 の手順 7・10・12)。
    /// 発行 View は `tx.view`。成功なら適用後の Revision (変更の無い Transaction は今の Revision)。
    ///
    /// # Errors
    ///
    /// 文書が無い・読み取り専用・読込中なら `Rejected`、`tx` が古い Revision に基づくなら `StaleBase`、
    /// 境界が char 境界でなければ `Text`。いずれも文書は変えない。
    pub fn apply_transaction(
        &mut self,
        doc: DocumentId,
        tx: Transaction,
    ) -> Result<Revision, ApplyError> {
        let document = self
            .docs
            .documents
            .get_mut(&doc)
            .ok_or(ApplyError::Rejected)?;
        // 本文を丸ごと置き換える再読込は、ジャンプ履歴を前後の本文の同じ行:桁で写す (03 §5.9 の JMP-4)。前の本文を
        // 持っておく (`Snapshot` は木を共有するので O(1))
        let before =
            matches!(tx.origin, crate::document::Origin::Reload).then(|| document.snapshot());
        match document.apply(&tx)? {
            AppliedTx::Identity { selection } => {
                // 変更なし: 発行 View の Selection だけを更新する (goal_dcol は編集と同じく解除)
                if let (Some(view), Some(sel)) = (tx.view, selection) {
                    self.set_selection(view, sel);
                }
                Ok(self.docs.documents[&doc].revision())
            }
            AppliedTx::Changed(applied) => {
                let rev = applied.revision;
                self.after_change(doc, &applied, tx.view, before.as_ref());
                Ok(rev)
            }
        }
    }

    /// Undo。取り消すものがなければ `Ok(false)`。発行 View の Selection は `selection_before` に戻す (`view` は実行した
    /// View。発行 View の選び方は `after_history_step`)。
    ///
    /// # Errors
    ///
    /// 文書が無い・読み取り専用・読込中なら `Rejected`。
    pub fn undo(&mut self, doc: DocumentId, view: Option<ViewId>) -> Result<bool, ApplyError> {
        let document = self
            .docs
            .documents
            .get_mut(&doc)
            .ok_or(ApplyError::Rejected)?;
        // 再読込のノードの Undo は本文を丸ごと置き換える (ジャンプ履歴を同じ行:桁で写す、03 §5.9 の JMP-4)
        let before = document.snapshot();
        let applied = document.undo()?;
        Ok(applied
            .map(|a| self.after_history_step(doc, &a, view, &before))
            .is_some())
    }

    /// Redo。やり直すものがなければ `Ok(false)`。
    ///
    /// # Errors
    ///
    /// 文書が無い・読み取り専用・読込中なら `Rejected`。
    pub fn redo(&mut self, doc: DocumentId, view: Option<ViewId>) -> Result<bool, ApplyError> {
        let document = self
            .docs
            .documents
            .get_mut(&doc)
            .ok_or(ApplyError::Rejected)?;
        let before = document.snapshot();
        let applied = document.redo()?;
        Ok(applied
            .map(|a| self.after_history_step(doc, &a, view, &before))
            .is_some())
    }

    /// Undo / Redo の適用の後 (03 §7.6、§9.9 の PANE-2): ノードを記録した発行 View がどれかのペインに表示中なら、その
    /// 選択を戻す。表示中でなければ (別の文書に切り替えたペインの表に残っているだけ・ペインに属さない) 写像だけ。ノードに
    /// View が無い (View を指さずに適用した) ときは、実行した View `by` を発行 View とみなす。実行した View が発行 View で
    /// なければ、その選択は写像だけで、戻した変更の先頭が見えるようにスクロールだけする。
    fn after_history_step(
        &mut self,
        doc: DocumentId,
        a: &Applied,
        by: Option<ViewId>,
        before: &eve_text::Snapshot,
    ) {
        let issuer = match a.view {
            None => by,
            Some(v) if self.pane_of_shown_view(v).is_some() => Some(v),
            Some(_) => None,
        };
        self.after_change(doc, a, issuer, Some(before));
        if let Some(by) = by.filter(|b| Some(*b) != issuer)
            && let Some((_, after)) = a.changes.changed_ranges().next()
        {
            self.scroll_to_show(by, after.start);
        }
    }

    /// View `view` の選択を変えずに、位置 `pos` が見えるように最小限スクロールする。
    fn scroll_to_show(&mut self, view: ViewId, pos: ByteOff) {
        let Some(saved) = self
            .docs
            .views
            .get(&view)
            .map(|v| (v.selection.clone(), v.goal_dcol, v.cursor_affinity))
        else {
            return;
        };
        self.set_selection(view, Selection::point(pos));
        self.ensure_cursor_visible(view);
        if let Some(v) = self.docs.views.get_mut(&view) {
            (v.selection, v.goal_dcol, v.cursor_affinity) = saved;
        }
    }

    /// プロセス全体の Undo 履歴の上限 (`editor.undo.total_max_bytes`、NFR-203) を守る: 超えていたら、履歴が最も大きい文書から
    /// 古い順に破棄する。利用者が編集していない文書の履歴も削るが、dirty 表示は変わらない。破棄した文書ごとに 1 回通知する。
    pub(crate) fn enforce_total_undo_budget(&mut self) {
        let limit =
            usize::try_from(self.settings.config.undo_total_max_bytes).unwrap_or(usize::MAX);
        let mut docs: Vec<(DocumentId, &mut crate::Document)> = self
            .docs
            .documents
            .iter_mut()
            .map(|(id, d)| (*id, d))
            .collect();
        let trimmed = crate::trim_to_total_budget(&mut docs, limit);
        for doc in trimmed {
            if self.io.trim_notified.insert(doc) {
                self.show_message(
                    eve_view::MessageLevel::Info,
                    keys::INFO_UNDO_HISTORY_TRIMMED,
                    &[],
                );
            }
        }
    }

    /// 履歴に記録した後の会計 (03 §7.5): 文書の予算による破棄 (`pruned`) は文書ごとに 1 回だけ通知し、プロセス全体の予算を
    /// 確かめる。
    pub(crate) fn note_history_recorded(&mut self, doc: DocumentId, pruned: bool) {
        if pruned && self.io.trim_notified.insert(doc) {
            self.show_message(
                eve_view::MessageLevel::Info,
                keys::INFO_UNDO_HISTORY_TRIMMED,
                &[],
            );
        }
        self.enforce_total_undo_budget();
    }

    /// `before` は適用の前の本文 (再読込とその Undo / Redo のジャンプ履歴の写像に使う。ほかの変更では使わない)。
    fn after_change(
        &mut self,
        doc: DocumentId,
        a: &Applied,
        issuer: Option<ViewId>,
        before: Option<&eve_text::Snapshot>,
    ) {
        self.note_history_recorded(doc, a.record.as_ref().is_some_and(|r| r.pruned));
        // 選択範囲内の検索の範囲も、同じ変更で写像する (03 §12.5)
        self.map_search_scope(doc, &a.changes);
        // 待っているテキスト変換の対象の範囲も写像する (作り直しに使う、03 §15.8 の TXT-6)
        self.map_text_transform(doc, &a.changes);
        // 全ペインのジャンプ履歴の項目も写像する (03 §5.9 の JMP-4)。本文を丸ごと置き換える再読込 (その Undo / Redo を
        // 含む) は、前後の本文の同じ行:桁で写す (§9.5。全置換の ChangeSet で写すと先頭に潰れる)
        match before {
            Some(old) if matches!(a.origin, crate::document::Origin::Reload) => {
                self.remap_jumps_line_col(doc, old);
            }
            _ => self.map_jumps(doc, &a.changes),
        }
        // 行をまたぐ検索の再開の位置も、編集した行より前のものだけを残す (03 §12.3.1)
        self.map_search_marks(doc, &a.changes, a.old_revision);
        let Some(document) = self.docs.documents.get(&doc) else {
            return;
        };
        let text = document.text();
        // 折り返しの幅は、View を表示するペインの本文の幅から求める (03 §9.9 の PANE-13)
        let sizes: BTreeMap<ViewId, (u16, u16)> = self
            .docs
            .views
            .iter()
            .filter(|(_, v)| v.doc == doc && v.scroll.wrap_idx > 0)
            .map(|(id, _)| (*id, self.view_size(*id)))
            .collect();
        for (id, view) in self.docs.views.iter_mut().filter(|(_, v)| v.doc == doc) {
            if Some(*id) == issuer {
                // 発行 View: 指定された Selection (なければ自分の編集として写像)。goal_dcol はクリア
                let sel = match &a.selection {
                    Some(s) => s.clone().normalized(text),
                    None => view
                        .selection
                        .map(&a.changes, eve_text::MapPolicy::Own)
                        .normalized(text),
                };
                view.selection = sel;
                view.goal_dcol = None;
                view.cursor_affinity = Default::default();
            } else {
                // 他の View: 他者の編集として写像。goal_dcol は維持
                view.selection = view
                    .selection
                    .map(&a.changes, eve_text::MapPolicy::Other)
                    .normalized(text);
            }
            // 自動で足した閉じ字の覚えも写像する (開き字・閉じ字が消えたものは忘れる。Undo / Redo は全部忘れる、03 §15.7 の
            // APR-3)
            if !view.auto_closed.is_empty() {
                if a.is_undo {
                    view.auto_closed.clear();
                } else {
                    crate::command::auto_pairs::map_auto_closed(&mut view.auto_closed, &a.changes);
                }
            }
            // スクロール位置は同じ関数で写像し、行頭へ丸める
            let top = a.changes.map_pos(view.scroll.top, Bias::Before);
            let top_line = text.byte_to_line(top).0;
            view.scroll.top = text.line_to_byte(LineIdx(top_line));
            // 折り返し: 先頭が同じ論理行のままなら表示行の番号を新しい行数に収め、動いたら行頭の表示行に戻す
            if view.scroll.wrap_idx > 0 {
                // 長大行を含む文書は折り返さない (03 §11.5.1)
                view.scroll.wrap_idx = if view.wrap.is_on()
                    && document.format.long_lines == 0
                    && top == view.scroll.top
                {
                    let size = sizes.get(id).copied().unwrap_or(self.term.viewport);
                    let cols = crate::layout::wrap_width(document, size);
                    let n = crate::layout::line_rows(document, top_line, view.wrap, cols).len();
                    view.scroll
                        .wrap_idx
                        .min(u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX))
                } else {
                    0
                };
            }
        }
        // 編集の後もカーソルが見えるようにする (行が短くなった・画面の右端を越えた)
        if let Some(v) = issuer {
            self.ensure_cursor_visible(v);
        }
        self.out.events.push(EditorEvent::DocumentChanged {
            doc,
            revision: a.revision,
            origin_kind: OriginKind {
                origin: a.origin.tag(),
                is_undo: a.is_undo,
            },
        });
        self.out.snapshot_updates.insert(doc);
        self.out.needs_render = true;
    }

    /// フォーカスのペインが表示している文書の Undo の結合を封印する (カーソル移動の実行時)。
    pub fn seal_active_history(&mut self) {
        let doc = self.active_document();
        if let Some(d) = doc.and_then(|d| self.docs.documents.get_mut(&d)) {
            d.seal_history();
        }
    }

    /// `set_selection` と同じだが、目標列 (`goal_dcol`) を指定する (垂直移動・ページ移動が維持する)。
    /// カーソルの移動 (`cursor.*`・`select.extend_*`) が使うので、自動で足した閉じ字の覚えは捨てない (対の間を離れたかは
    /// 入力の後に位置で確かめる。03 §15.7 の APR-3)。
    pub fn set_selection_with_goal(&mut self, view: ViewId, sel: Selection, goal: Option<u32>) {
        self.put_selection(view, sel, PairMemory::Keep);
        if let Some(v) = self.docs.views.get_mut(&view) {
            v.goal_dcol = goal;
        }
    }

    /// 先頭可視行の上限 (最後の行が View の最下行に来る位置)。これより下へは動かさない。
    fn max_top_line(&self, view: ViewId) -> usize {
        let rows = self.view_size(view).1 as usize;
        self.docs
            .views
            .get(&view)
            .and_then(|v| self.docs.documents.get(&v.doc))
            .map_or(0, |d| d.text().len_lines().saturating_sub(rows.max(1)))
    }

    /// 折り返しの設定を変える。スクロールは `top` (論理行) を保ち、表示行の番号と水平スクロールを戻す (03 §14.3)。
    pub fn set_wrap(&mut self, view: ViewId, wrap: crate::layout::WrapSettings) {
        if let Some(v) = self.docs.views.get_mut(&view) {
            v.wrap = wrap;
            v.scroll.wrap_idx = 0;
            v.scroll.left_col = 0;
            v.goal_dcol = None;
            v.cursor_affinity = Default::default();
            self.out.needs_render = true;
        }
    }

    /// スクロール位置を直接置く (折り返しの表示行の番号を含む。試験と復元が使う)。
    pub fn set_scroll(&mut self, view: ViewId, scroll: ScrollPos) {
        if let Some(v) = self.docs.views.get_mut(&view) {
            v.scroll = scroll;
            self.out.needs_render = true;
        }
    }

    /// 折り返し位置のカーソルの帰属を置く (03 §14.3)。
    pub fn set_cursor_affinity(&mut self, view: ViewId, a: crate::layout::Affinity) {
        if let Some(v) = self.docs.views.get_mut(&view) {
            v.cursor_affinity = a;
            self.out.needs_render = true;
        }
    }

    /// 先頭可視行を `delta` 行ずらす (文書の範囲内に収め、短い文書を画面の外へ押し出さない)。
    pub fn scroll_lines(&mut self, view: ViewId, delta: i64) {
        if let Some(g) = self.wrap_geometry(view) {
            return self.wrapped_scroll_lines(view, g, delta);
        }
        let Some(doc) = self.docs.views.get(&view).map(|v| v.doc) else {
            return;
        };
        let max_top = self.max_top_line(view);
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let Some(d) = self.docs.documents.get(&doc) else {
            return;
        };
        let t = d.text();
        let top = t.byte_to_line(v.scroll.top).0;
        // 符号付きの変換をせずに、0..=max_top で止める
        let step = usize::try_from(delta.unsigned_abs()).unwrap_or(usize::MAX);
        let new = if delta >= 0 {
            top.saturating_add(step)
        } else {
            top.saturating_sub(step)
        }
        .min(max_top);
        v.scroll.top = t.line_to_byte(LineIdx(new));
        self.out.needs_render = true;
    }

    /// 上下の余白 (行)。`view.scroll_margin` の既定 3 (04 §10。v0.1 は定数)。小さな画面では View の行数の半分以下にする。
    fn scroll_margin(&self, view: ViewId) -> usize {
        SCROLL_MARGIN.min((self.view_size(view).1 as usize).saturating_sub(1) / 2)
    }

    /// カーソル (primary の head) が余白を除いた可視範囲に入るよう、先頭可視行を最小限に動かす。
    pub fn ensure_cursor_visible(&mut self, view: ViewId) {
        let margin = self.scroll_margin(view);
        self.ensure_cursor_visible_with_margin(view, margin);
    }

    /// `ensure_cursor_visible` の余白 (行) を指定する形。
    pub fn ensure_cursor_visible_with_margin(&mut self, view: ViewId, margin: usize) {
        self.ensure_vertical(view, margin);
        self.ensure_horizontal(view);
    }

    /// カーソルの列が見えるよう水平スクロールを調整する (折り返しなし)。
    fn ensure_horizontal(&mut self, view: ViewId) {
        if self.wrap_geometry(view).is_some() {
            // 折り返し ON は水平スクロールしない
            if let Some(v) = self.docs.views.get_mut(&view)
                && v.scroll.left_col != 0
            {
                v.scroll.left_col = 0;
                self.out.needs_render = true;
            }
            return;
        }
        let Some((col, cell_w)) = crate::layout::primary_cursor_cell(self, view) else {
            return;
        };
        let Some(doc) = self
            .docs
            .views
            .get(&view)
            .and_then(|v| self.docs.documents.get(&v.doc))
        else {
            return;
        };
        let cols = self.view_size(view).0 as usize;
        let text_cols = cols.saturating_sub(crate::layout::gutter_width(doc, cols) as usize);
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let left = v.scroll.left_col as usize;
        let new_left = if col + cell_w <= text_cols {
            0 // 行頭からカーソルまでが画面に収まるなら、スクロールしない
        } else if col < left {
            col
        } else if text_cols > 0 && col + cell_w > left + text_cols {
            // 幅のある単位 (全角・記号) の全体が見えるようにする。画面より広ければ先頭のセルを優先する
            (col + cell_w - text_cols).min(col)
        } else {
            left
        };
        if new_left != left {
            v.scroll.left_col = u32::try_from(new_left).unwrap_or(u32::MAX);
            self.out.needs_render = true;
        }
    }

    fn ensure_vertical(&mut self, view: ViewId, margin: usize) {
        if let Some(g) = self.wrap_geometry(view) {
            return self.wrapped_ensure_vertical(view, g, margin);
        }
        let rows = self.view_size(view).1 as usize;
        let Some(doc) = self.docs.views.get(&view).map(|v| v.doc) else {
            return;
        };
        let max_top = self.max_top_line(view);
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let Some(d) = self.docs.documents.get(&doc) else {
            return;
        };
        let t = d.text();
        let line = t.byte_to_line(v.selection.primary().head).0;
        let top = t.byte_to_line(v.scroll.top).0;
        let new_top = if line < top + margin {
            line.saturating_sub(margin)
        } else if rows > 0 && line + margin >= top + rows {
            (line + margin + 1)
                .saturating_sub(rows)
                .min(max_top.max(top))
        } else {
            top
        };
        if new_top != top {
            v.scroll.top = t.line_to_byte(LineIdx(new_top));
            self.out.needs_render = true;
        }
    }

    /// カーソルを含む行をビューポートの中央に置く (指定行へ移動の後、03 §5.6)。
    pub fn center_cursor(&mut self, view: ViewId) {
        if let Some(g) = self.wrap_geometry(view) {
            return self.wrapped_center_cursor(view, g);
        }
        let rows = self.view_size(view).1 as usize;
        let Some(doc) = self.docs.views.get(&view).map(|v| v.doc) else {
            return;
        };
        let max_top = self.max_top_line(view);
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let Some(d) = self.docs.documents.get(&doc) else {
            return;
        };
        let t = d.text();
        let line = t.byte_to_line(v.selection.primary().head).0;
        let new_top = line.saturating_sub(rows / 2).min(max_top);
        v.scroll.top = t.line_to_byte(LineIdx(new_top));
        self.out.needs_render = true;
    }

    /// View の Selection を設定する (書記素境界へ正規化し、`goal_dcol` はクリア)。選択を置き直す操作なので、自動で足した
    /// 閉じ字の覚えを忘れる (03 §15.7 の APR-3)。
    pub fn set_selection(&mut self, view: ViewId, sel: Selection) {
        self.put_selection(view, sel, PairMemory::Forget);
    }

    /// `set_selection` の本体。`memory` は自動で足した閉じ字の覚えを残すか (カーソルの移動と飛び越えは残す)。
    pub(crate) fn put_selection(&mut self, view: ViewId, sel: Selection, memory: PairMemory) {
        let Some(v) = self.docs.views.get_mut(&view) else {
            return;
        };
        let Some(d) = self.docs.documents.get(&v.doc) else {
            return;
        };
        v.selection = sel.normalized(d.text());
        v.goal_dcol = None;
        v.cursor_affinity = Default::default();
        // 選択を変えると「単語の一致」の印は消える (足す操作と `ui.cancel` は、この後に立て直す。03 §4.5.1 の MCUR-2 (e))
        v.word_match = None;
        // 選択の拡張の履歴も捨てる (`select.expand` / `select.shrink` は、この後に置き直す。03 §5.7 の SEL-4)
        v.expand_history = None;
        // 矩形も消す (矩形の操作は、この後に置き直す。03 §4.8 の BOX-2)。モードは残す
        v.box_mark = None;
        // 選択を置き直す操作 (クリック・検索・行へ移動など) では、自動で足した閉じ字を忘れる (03 §15.7 の APR-3)
        if memory == PairMemory::Forget {
            v.auto_closed.clear();
        }
        self.out.needs_render = true;
    }

    // ---------- 条件式の文脈 ----------

    /// `when` 句で参照できる識別子の値 (07 §7.1 / §11.6)。知らない識別子は `None` (偽)。
    pub fn context_value(&self, name: &str) -> Option<CtxValue> {
        let view = self.focused_view().and_then(|v| self.docs.views.get(&v));
        let doc = view.and_then(|v| self.docs.documents.get(&v.doc));
        let b = |x: bool| Some(CtxValue::Bool(x));
        match name {
            "doc.read_only" => doc.map_or(b(false), |d| b(!d.is_editable())),
            "doc.has_path" => b(doc.is_some_and(|d| d.path.is_some())),
            // 文書の言語 ID (07 §9.6 の LANG-9。言語を決めていない文書 (読込中) と文書が無いときは空)
            "doc.language" => Some(CtxValue::Str(
                doc.map_or("", EditorState::language_id).to_owned(),
            )),
            "doc.read_only_releasable" => b(doc.is_some_and(Document::read_only_releasable)),
            "doc.modified" => b(doc.is_some_and(Document::is_dirty)),
            "selection.empty" => b(view.is_none_or(|v| v.selection.iter().all(|r| r.is_empty()))),
            // Range が 2 つ以上 (03 §4.5.5)
            "selection.multi" => b(view.is_some_and(|v| v.selection.len() >= 2)),
            "overlay.active" => Some(CtxValue::Str(self.overlay_name().to_owned())),
            // 実行ファイルの対象 OS と frontend (07 §7.3。条件付きセクションと同じ条件の値、§3.4 の COND-6)。
            // 対象の 3 つの OS でなければ空
            "os" => Some(CtxValue::Str(
                self.config_conditions()
                    .os
                    .map_or("", eve_config::Os::name)
                    .to_owned(),
            )),
            "frontend" => Some(CtxValue::Str(
                self.config_conditions().frontend.name().to_owned(),
            )),
            // Window のペインが 2 つ以上 (03 §9.9、07 §7.3)
            "pane.split" => b(self
                .focused_window()
                .and_then(|w| self.window(w))
                .is_some_and(|w| w.panes.len() >= 2)),
            "search.active" => b(self.find.search_bar.is_some()),
            "search.replace_active" => b(self
                .find
                .search_bar
                .as_ref()
                .is_some_and(|s| s.replace.is_some())),
            // 置換欄にフォーカスがある (`Enter` が 1 件置換になる、07 §11.6)
            "search.replace_focused" => b(self
                .find
                .search_bar
                .as_ref()
                .is_some_and(|s| s.replace.is_some() && s.focus == eve_view::BarFocus::Replace)),
            // `[A] すべて置換` のボタンにフォーカスがある (`Enter` がすべて置換になる、04 §8.4、07 §7.3)
            "search.replace_all_focused" => b(self
                .find
                .search_bar
                .as_ref()
                .is_some_and(|s| s.replace.is_some() && s.focus == eve_view::BarFocus::Button)),
            "caps.can_suspend" => b(self.term.caps.can_suspend),
            "caps.mouse" => b(self.term.caps.mouse),
            // 折り返し中 (設定キー `view.wrap` とは別名、07 §7.1)
            "view.wrapped" => b(view.is_some_and(|v| {
                v.wrap.is_on()
                    && self
                        .docs
                        .documents
                        .get(&v.doc)
                        .is_some_and(|d| d.format.long_lines == 0)
            })),
            _ => None,
        }
    }
}

/// `file.default_line_ending` の値の実際の改行 (`native` は OS に従う)。
fn line_ending_of(v: eve_config::DefaultLineEnding) -> eve_text::LineEnding {
    use eve_config::DefaultLineEnding;
    match v {
        DefaultLineEnding::Lf => eve_text::LineEnding::Lf,
        DefaultLineEnding::Crlf => eve_text::LineEnding::Crlf,
        DefaultLineEnding::Cr => eve_text::LineEnding::Cr,
        DefaultLineEnding::Native if cfg!(windows) => eve_text::LineEnding::Crlf,
        DefaultLineEnding::Native => eve_text::LineEnding::Lf,
    }
}
