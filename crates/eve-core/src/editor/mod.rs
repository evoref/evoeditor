//! `Editor`: eve-core の唯一の入口 (docs/02 §4.6 / §5.4)。Host・frontend・テストのハーネスはこれだけを使う。
//! すべてメインスレッドから呼び、どのメソッドも I/O をせずブロックしない (ADR-0020)。
//!
//! 持つもの: 文書・View・Window の集合、変更の唯一の経路 (`EditorState::apply_transaction`)、
//! コマンドのレジストリと `execute`、キーマップ、編集・移動・検索・ファイル操作のコマンド。

pub(crate) mod buffer;
mod host_api;
pub(crate) mod language;
pub(crate) mod pane_cmds;
pub(crate) mod pane_tree;
pub use crate::io::config_reload::{
    CONFIG_FILE, ConfigSources, KEYMAP_FILE, LocaleFiles, LocaleScan, scan_locales,
};
pub use crate::layout::theme::resolve as resolve_theme;
pub use crate::ui_model::config_report::diagnostic_texts as config_diagnostic_texts;
pub use crate::ui_model::config_report::{
    LOCALE_CLI_SOURCE, LOCALE_ENV_SOURCE, LOCALES_PREFIX,
    diagnostic_kind as config_diagnostic_kind,
    diagnostic_texts_long as config_diagnostic_texts_long, problem_count as config_problem_count,
};
pub use host_api::{HostReport, StartupConfig};
pub(crate) mod query;
pub use crate::io::startup::{InitialFile, InitialTarget, StdinKind};
pub(crate) mod state;
pub(crate) mod text_target;
pub(crate) mod window;

use eve_view::{
    Capabilities, DocumentId, EditorEvent, Effect, InputEvent, KeyCode, KeyKind, KeyStroke,
    Modifiers, ViewId, WindowId,
};

pub use crate::command::clipboard::ClipboardSource;
pub use crate::command::context::{CONTEXT_VARS, ContextExpr, CtxValue, ParseError};
pub use crate::command::edit::normalize_eol;
pub use crate::command::{
    ArgValue, Args, CommandCtx, CommandInvocation, CommandKind, CommandRegistry, CommandResult,
    CommandSpec, Handler, InvocationSource, Permission, RejectReason,
};
pub use crate::io::snapshot::DocSnapshot;
pub use crate::keymap::{
    Binding, DisabledBinding, KeyParseError, Keymap, Layer, Resolution, format_stroke,
    parse_sequence, parse_stroke,
};
pub use crate::layout::{Affinity, WrapMode, WrapSettings};
pub use crate::search::search_state::{SearchCount, SearchStep};
pub use state::{EditorState, ScrollPos, View, Window};

use self::text_target::{TextSource, TextTarget};
use crate::command::ids;
use crate::document::Document;
use crate::jobs::Ports;
use crate::time::Tick;
use crate::ui_model::help::{KeyOrigin, KeyState};

/// eve-core の公開ファサード (02 §4.1)。Host は入力・ジョブの結果・時刻をこれに渡し、Frame・Effect・EditorEvent を受け取る。
/// メインスレッドで使い、I/O はしない (ADR-0020。I/O はジョブとして `Ports.jobs` に投入する)。
pub struct Editor {
    pub(crate) state: EditorState,
    pub(crate) registry: CommandRegistry,
    pub(crate) keymap: Keymap,
    /// チョードの保留が始まった (最後のキーを受けた) 時刻。which-key の 500 ms を数える。
    chord_since: Option<Tick>,
    /// which-key を出した (出す時刻に描き直しを一度だけ要求するため)。
    which_key_shown: bool,
}

/// 組込みのコマンドをすべて登録した登録簿 (07 §11.6。`command::ids::ALL` と一致する)。`Editor` を作らずに
/// コマンドの一覧を出す経路 (`evoeditor --list-commands`、07 §11.5) も使う。
pub fn builtin_registry() -> CommandRegistry {
    let mut r = CommandRegistry::new();
    crate::command::edit::register(&mut r);
    crate::view::motion::register(&mut r);
    crate::view::multi_cursor::register(&mut r);
    crate::view::bracket::register(&mut r);
    crate::view::select_expand::register(&mut r);
    crate::view::jump::register(&mut r);
    crate::view::box_select::register(&mut r);
    crate::io::file_cmds::register(&mut r);
    crate::io::external::register(&mut r);
    buffer::register(&mut r);
    pane_cmds::register(&mut r);
    crate::io::save_all::register(&mut r);
    crate::ui_model::help::register(&mut r);
    crate::io::config_reload::register(&mut r);
    crate::ui_model::config_report::register(&mut r);
    crate::ui_model::config_show::register(&mut r);
    language::register(&mut r);
    crate::view::view_cmds::register(&mut r);
    crate::view::mouse::register(&mut r);
    crate::command::line_ops::register(&mut r);
    crate::command::comment::register(&mut r);
    crate::command::transform::register(&mut r);
    crate::ui_model::overlay::register(&mut r);
    crate::ui_model::search_history::register(&mut r);
    crate::workspace::finder::register(&mut r);
    crate::workspace::ws_search_ui::register(&mut r);
    r
}

impl Editor {
    /// 空の `EditorState` を作る。I/O もジョブ投入もしない。
    pub fn new(ports: Ports, caps: Capabilities) -> Editor {
        let registry = builtin_registry();
        let mut state = EditorState::new(caps, ports.jobs.clone(), ports.paths.clone());
        state.set_watcher(ports.watcher.clone());
        state.set_palette_entries(
            registry
                .iter()
                .filter_map(|s| crate::ui_model::palette::PaletteEntry::new(s.id.as_str(), &s.when))
                .collect(),
        );
        let mut editor = Editor {
            state,
            registry,
            keymap: crate::keymap::default_keymap::default_keymap(),
            chord_since: None,
            which_key_shown: false,
        };
        editor.refresh_key_labels();
        editor
    }

    /// `{key:<command_id>}` の解決に使うキー表記を、今のキーマップから作り直す。
    /// キーの表記を作り直す。表記 (パレット・ヒントバー・`{key:…}`) はこの端末で届く割当から選び (04 §7.8)、
    /// ヘルプのキー一覧は全割当を、届くかの印とともに持つ。
    pub(crate) fn refresh_key_labels(&mut self) {
        let caps = self.state.term.caps.clone();
        let ok = |b: &crate::keymap::Binding| crate::keymap::reachable(b, &caps);
        let seqs = self.keymap.first_bindings_where(Self::EDITOR_CONTEXTS, &ok);
        let labels = seqs
            .iter()
            .map(|(k, v)| (k.clone(), eve_view::key_notation(v, caps.ascii_only)))
            .collect();
        self.state.set_key_bindings(labels, seqs);
        // ヘルプのキー一覧は、プレフィックスの衝突で使えなくなった割当も印を付けて出す (07 §7.7)
        let state_of = |b: &crate::keymap::Binding| {
            if ok(b) {
                KeyState::Reachable
            } else {
                KeyState::Unreachable
            }
        };
        let listed = self.keymap.listed_bindings().into_iter().map(|(layer, b)| {
            (
                b.command.as_str().to_owned(),
                b.sequence.clone(),
                state_of(b),
                KeyOrigin::of_layer(layer),
            )
        });
        let disabled = self.keymap.disabled_bindings().into_iter().map(|d| {
            (
                d.binding.command.as_str().to_owned(),
                d.binding.sequence.clone(),
                KeyState::Disabled,
                KeyOrigin::of_layer(d.layer),
            )
        });
        self.state
            .set_all_key_bindings(crate::ui_model::help::collect_all_bindings(
                listed.chain(disabled),
            ));
    }

    /// 端末の能力を差し替える (起動時と `CapabilitiesChanged`)。届く割当が変わるので、キーの表記も作り直す。
    pub fn set_caps(&mut self, caps: eve_view::Capabilities) {
        self.state.set_caps(caps);
        self.refresh_key_labels();
    }

    /// エディタの状態 (読み取り)。
    pub fn state(&self) -> &EditorState {
        &self.state
    }

    /// エディタの状態 (書込)。試験とベンチの組み立て用で、Host は使わない (`configure` / `report` を使う。02 §5.4)。
    pub fn state_mut(&mut self) -> &mut EditorState {
        &mut self.state
    }

    /// コマンドの登録簿。
    pub fn registry(&self) -> &CommandRegistry {
        &self.registry
    }

    /// コマンドを登録する。同じ ID が既にあれば置き換える。
    pub fn register(&mut self, spec: CommandSpec) {
        self.registry.register(spec);
    }

    /// 文書を追加して表示する。Window がなければ作る。ヘッドレスのテストと、読込完了後の経路が使う。
    pub fn open_document(&mut self, doc: Document) -> (DocumentId, ViewId, WindowId) {
        let (doc_id, view_id) = self.state.add_document(doc);
        let window = match self.state.focused_window() {
            Some(w) => w,
            None => self.state.add_window(view_id),
        };
        self.state.sync_tab_line();
        (doc_id, view_id, window)
    }

    /// Editor の「今」を更新する (Host が各 step の先頭・各メッセージの処理の直前・最後に呼ぶ)。
    pub fn tick(&mut self, now: Tick) {
        self.state.now = now;
        self.state.search_tick();
        self.state.swap_tick();
        self.state.quit_wait_tick();
        self.state.mouse_tick();
        self.state.finder_tick();
        self.state.watch_tick();
        if self.keymap.pending().is_empty() {
            self.chord_since = None;
            self.which_key_shown = false;
        } else if !self.which_key_shown && self.which_key_due() {
            self.which_key_shown = true;
            self.state.mark_dirty_render();
        }
        self.state.flush_open_switches();
        self.state.sync_tab_line();
    }

    /// which-key を出すまでの時間 (`ui.which_key_delay_ms`、既定 500 ms)。
    fn which_key_delay(&self) -> crate::time::Millis {
        crate::time::Millis(u64::from(self.state.config().which_key_delay_ms))
    }

    /// which-key を出す時刻に達した。
    fn which_key_due(&self) -> bool {
        self.chord_since
            .is_some_and(|t| self.state.now >= t + self.which_key_delay())
    }

    /// 次に `tick` が要る時刻。`None` なら無期限に待ってよい。
    pub fn next_deadline(&self) -> Option<Tick> {
        [
            self.state.search_deadline(),
            self.state.search_wait_deadline(),
            self.state.swap_deadline(),
            self.state.quit_wait_deadline(),
            self.state.mouse_deadline(),
            self.state.finder_deadline(),
            self.state.watch_deadline(),
            self.chord_since
                .filter(|_| !self.which_key_shown && !self.keymap.pending().is_empty())
                .map(|t| t + self.which_key_delay()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// キーマップを通さずにコマンドを実行する。権限判定フックを通る。
    pub fn execute(&mut self, inv: CommandInvocation) -> CommandResult {
        // コマンド (ペインのフォーカスの移動・オーバーレイや検索バーの開閉を含む) は多重クリックを数え直す (03 §5.8.2 の CLK-1)
        self.state.reset_click_count();
        // この中で開く確認は、利用者の操作に直接応えたもの (04 §8.3.1 の CFW-1)
        let outer = std::mem::replace(&mut self.state.ui.in_user_action, true);
        let mut res = self.registry.execute(&mut self.state, &inv);
        // パレットで選ばれたコマンドは、パレットを閉じた後に実行する
        while let Some((id, args)) = self.state.take_deferred_command() {
            res = self.registry.execute(
                &mut self.state,
                &CommandInvocation::new(&id, InvocationSource::Palette).with_args(args),
            );
        }
        // カーソルが対の間を離れた、自動で足した閉じ字を忘れる (03 §15.7 の APR-3)
        self.state.prune_auto_pairs();
        // ここから先 (保留していた終了・照合・保存の続き) で開く確認は、この操作に直接応えたものではない (CFW-1)
        self.state.ui.in_user_action = false;
        // オーバーレイを閉じたら、保留した表示の切り替えを行う (03 §9.2.1 の「表示の切り替え」)
        self.state.flush_open_switches();
        self.state.ui.in_user_action = outer;
        // 文書を開く・閉じるとタブラインの出し入れが変わる (03 §9.9 の PANE-12 (b))
        self.state.sync_tab_line();
        res
    }

    /// キーマップを差し替える (層を足した設定の反映、テスト)。保留中のストロークは破棄する。
    /// 今のキーマップ (既定とユーザーの層。一覧の出力と試験に使う。読み取りだけ)。
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// キーマップを差し替え、ヒント・パレットなどに出すキーの表記を作り直す。
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
        self.refresh_key_labels();
    }

    /// ジョブの結果を受け取る (Host が `HostMsg::Job` で呼ぶ)。
    pub fn on_job_result(&mut self, r: crate::jobs::JobOutput) {
        self.state.on_job_result(r);
        // 延ばした監視の照合を、その文書のジョブが終わったら待たずに積む (03 §9.5.1 の WATCH-5)
        self.state.watch_resume();
        // `config.reload` の結果: キーマップは Editor が持つので、ここで差し替える
        self.finish_reload_keymap();
        // ワークスペース層の読込の結果: キーマップのワークスペース層を差し替える (07 §7.4 の WKEY-1。ユーザー層の後)
        self.finish_workspace_keymap();
        // 設定の読み直しの最中に期限が来た自動の読み直し・待たせた `config.reload` を、連鎖が終わったら始める (07 §6 の RLD-2)
        self.state.config_watch_resume();
        self.state.flush_open_switches();
        self.state.sync_tab_line();
    }

    /// ファイル監視の知らせ (`HostMsg::Fs`、02 §4.4 / §5.4)。登録の結果と、監視しているディレクトリの変化を受け、文書ごとに
    /// 待ち合わせてから照合する (03 §9.5.1)。I/O はしない。
    pub fn on_fs_event(&mut self, ev: crate::io::watch::FsEvent) {
        self.state.on_fs_event(ev);
    }

    /// 起動時の開き方 (`Host::start` が最初の `Resize` の後に呼ぶ)。パスがなければ無題の文書 (FR-124)。
    pub fn open_initial(&mut self, path: Option<&str>, read_only: bool) {
        self.open_initial_with(path, read_only, None);
    }

    /// 起動時に複数のファイルを開く (FR-101、07 §18.2)。最初のファイルを表示し、残りは読込中のバッファとして足す。
    /// `read_only` と `forced` は全ファイルに掛かる。`files` が空なら無題の文書。
    pub fn open_initial_files(
        &mut self,
        files: &[InitialFile],
        read_only: bool,
        forced: Option<crate::Encoding>,
    ) {
        // 言語定義の読込は、起動時のパスを開くジョブより前に積む (07 §9.6 の LANG-2。`io` は直列)
        self.state.start_languages_read(true);
        match files.first() {
            None => self.open_initial_with(None, read_only, forced),
            Some(_) => {
                let opts = crate::OpenOptions {
                    user_read_only: read_only,
                    forced,
                    ..Default::default()
                };
                self.state.open_initial_files(files, opts);
                // ルートの検出は開くジョブの後ろに積む (`io` は直列。最初の文書の読込を遅らせない、03 §12.7.1)
                let args: Vec<&str> = files
                    .iter()
                    .filter_map(|f| match &f.target {
                        InitialTarget::Path(p) => Some(p.as_str()),
                        InitialTarget::Stdin(_) => None,
                    })
                    .collect();
                self.state.start_workspace_root(&args);
                self.state.start_recovery_scan();
                self.state.sync_tab_line();
            }
        }
    }

    /// `open_initial` に文字コードの指定 (`--encoding`、FR-111) を加えたもの。
    pub fn open_initial_with(
        &mut self,
        path: Option<&str>,
        read_only: bool,
        forced: Option<crate::Encoding>,
    ) {
        self.state.start_languages_read(true);
        match path {
            None => {
                let doc = self.state.blank_document();
                let (_, view) = self.state.add_document(doc);
                if self.state.focused_window().is_none() {
                    self.state.add_window(view);
                }
            }
            Some(p) => {
                let opts = crate::OpenOptions {
                    user_read_only: read_only,
                    forced,
                    ..Default::default()
                };
                self.state.open_path(p, opts);
                if let Some(doc) = self.state.active_document() {
                    self.state.workspace.note_startup_doc(doc);
                }
            }
        }
        // ルートの検出 (開くジョブの後ろ、03 §12.7.1)。起動時の退避の案内 (走査は io のジョブ。開く文書のメッセージの後に出る)
        self.state.start_workspace_root(path.as_slice());
        self.state.start_recovery_scan();
        self.state.sync_tab_line();
    }

    /// 入力を処理する (02 §5.4)。キーはキーマップを通してコマンドを実行し、`Text` は文字として挿入する。
    /// `Paste` の本文は改行を正規化して挿入し、制御文字もコマンドとして解釈しない。
    ///
    /// spec: 02 §5.4, 04 §8.3.1
    pub fn handle_input(&mut self, window: WindowId, ev: InputEvent) {
        if self.state.window(window).is_none() {
            return;
        }
        let keystroke = matches!(&ev, InputEvent::Key(k) if k.kind != KeyKind::Release)
            || matches!(ev, InputEvent::Text(_) | InputEvent::Paste(_));
        // 確認を開く前に打った分は数えない (開いた時刻からの待ちが覆う。04 §8.3.1 の CFW-2)
        if keystroke {
            self.state.note_confirm_keystroke();
        }
        // この中で開く確認は、利用者の操作に直接応えたもの (CFW-1)。`Focus`・`Resize`・クリップボードの応答などは操作に数えない
        self.state.ui.in_user_action =
            keystroke || matches!(ev, InputEvent::Mouse(_) | InputEvent::ChromeMouse(_));
        // 表示中の文書を監視で読み直している最中の打鍵: 読込を取り消して印にし、打った文字を読込で捨てない (03 §9.5.1 の
        // WATCH-6)
        if keystroke {
            self.state.watch_cancel_reload_on_input();
        }
        // 待っている貼り付けの応答も同じ (貼り付けの内容を読込で捨てない)
        if let InputEvent::ClipboardContent { token, .. } = &ev {
            self.state.watch_cancel_reload_on_paste(*token);
        }
        // キー・文字・貼り付け・大きさの変化・端末のフォーカスの変化は多重クリックを数え直す (03 §5.8.2 の CLK-1。マウスは
        // `on_mouse` / `on_chrome_mouse` で分ける。クリップボードの応答と能力の変化は利用者の操作ではないので数え直さない)
        if matches!(&ev, InputEvent::Key(k) if k.kind != KeyKind::Release)
            || matches!(
                ev,
                InputEvent::Text(_)
                    | InputEvent::Paste(_)
                    | InputEvent::Resize { .. }
                    | InputEvent::Focus(_)
            )
        {
            self.state.reset_click_count();
        }
        match ev {
            InputEvent::Key(k) => {
                if k.kind != KeyKind::Release {
                    let is_esc = k.code == KeyCode::Esc && k.mods.is_empty();
                    let chord_pending = !self.keymap.pending().is_empty();
                    // 保留中の Esc は保留を取り消す (メッセージは消さない、04 §8.9 の Esc の優先順位)
                    if !(is_esc && (chord_pending || self.state.overlay_kind() != "")) {
                        let esc_dismissed = self.state.dismiss_message_on_key(is_esc);
                        // 1 回の `Esc` は 1 つだけを行う (04 §7.5): オーバーレイ・検索バーが無いときに警告・エラーを
                        // 消した `Esc` は、読込の取消しなど後ろの層 (`ui.cancel`) を行わない
                        if esc_dismissed && self.state.find.search_bar.is_none() {
                            self.state.ui.in_user_action = false;
                            self.state.flush_open_switches();
                            return;
                        }
                    }
                    self.on_key(KeyStroke {
                        mods: k.mods,
                        key: k.code,
                    });
                }
            }
            InputEvent::Text(s) => {
                self.state.dismiss_message_on_key(false);
                self.on_text(&s);
            }
            InputEvent::Paste(s) => {
                self.state.dismiss_message_on_key(false);
                self.state.dismiss_error_on_command();
                // チョードの保留中の貼り付けは、保留を破棄して本文を入れる
                self.keymap.clear_pending();
                match self.state.text_target(TextSource::Paste) {
                    TextTarget::Editor => {
                        crate::command::edit::paste_text(&mut self.state, Some(&s));
                    }
                    TextTarget::Field => {
                        // 入力欄には届いた文字列のまま入れる (03 §8.3.1 の「入力欄」)
                        self.state.prompt_paste(&s);
                        self.state.notify_field_paste(&s);
                    }
                    // 確認ダイアログでは貼り付けを捨てる (選択肢が実行されないように)
                    TextTarget::Dialog | TextTarget::Discard => {}
                }
            }
            InputEvent::Mouse(m) => {
                // クリックでチョードの保留は破棄する
                self.keymap.clear_pending();
                self.state.on_mouse(m);
            }
            InputEvent::ChromeMouse(m) => {
                self.keymap.clear_pending();
                self.state.on_chrome_mouse(m);
            }
            InputEvent::Resize { cols, rows } => self.state.set_viewport(cols, rows),
            InputEvent::CapabilitiesChanged(caps) => self.set_caps(caps),
            // フォーカス復帰: 表示中の文書の外部変更を確かめる (03 §9.5)
            InputEvent::Focus(true) => self.state.on_focus_gained(),
            // フォーカスを失った: 延ばしたフォーカス復帰の確かめを捨てる (03 §9.5.1 の WATCH-8 の (b))
            InputEvent::Focus(false) => self.state.watch_focus_lost(),
            // システムクリップボードの読み取りの応答。最後の要求の token と違えば捨てる
            InputEvent::ClipboardContent { token, text } => {
                self.state.on_clipboard_content(token, text);
            }
            _ => {}
        }
        // カーソルが対の間を離れた (クリック・ドラッグなど)、自動で足した閉じ字を忘れる (03 §15.7 の APR-3)
        self.state.prune_auto_pairs();
        self.state.ui.in_user_action = false;
        // オーバーレイを閉じたら、保留した表示の切り替えを行う (03 §9.2.1 の「表示の切り替え」)
        self.state.flush_open_switches();
        self.state.sync_tab_line();
    }

    /// 編集面にフォーカスがあるときのコンテキストの参照順 (07 §7.1)。
    const EDITOR_CONTEXTS: &'static [&'static str] = crate::keymap::FOCUS_EDITOR;

    /// フォーカスの場所ごとのコンテキストの参照順 (07 §7.1)。確認ダイアログはモーダルで `global` を参照しない。
    fn contexts_for(overlay: &str) -> &'static [&'static str] {
        use crate::keymap::{
            FOCUS_DIALOG, FOCUS_FINDER, FOCUS_HELP, FOCUS_LIST, FOCUS_PALETTE, FOCUS_PROMPT,
            FOCUS_SEARCH,
        };
        match overlay {
            "dialog" => FOCUS_DIALOG,
            "prompt" => FOCUS_PROMPT,
            "palette" => FOCUS_PALETTE,
            // ヘルプ画面: 移動と閉じるだけ (入力欄は無い)
            "help" => FOCUS_HELP,
            // バッファ一覧・設定の診断の一覧: 一覧の移動と一覧内の `buffer.close` は `list`。パレットの割当 (`palette`) は見ない
            "buffer_list" | "config_diagnostics" | "config_show" => FOCUS_LIST,
            "search" => FOCUS_SEARCH,
            // ファインダ (v0.5 の M31。横断検索の結果も同じ、07 §7.1)
            "finder" | "workspace_search" => FOCUS_FINDER,
            _ => Self::EDITOR_CONTEXTS,
        }
    }

    fn on_key(&mut self, stroke: KeyStroke) {
        let state = &self.state;
        let contexts = Self::contexts_for(state.input_context());
        let res = self
            .keymap
            .resolve(contexts, stroke, &|n| state.context_value(n));
        match res {
            // 非同期に開いた確認の待ちの間の、確定・選択肢の実行のキー (04 §8.3.1 の CFW-4)
            Resolution::Run(inv) if self.state.confirm_key_held(&inv.id) => {}
            Resolution::Run(inv) => {
                self.execute(inv);
            }
            Resolution::Unbound => {
                // 修飾のない印字可能文字は Text と同じ扱い。それ以外は無視する (「未割当」の通知はメッセージ基盤と同時)
                if let KeyCode::Char(c) = stroke.key {
                    let target = self.state.text_target(TextSource::Typed);
                    let printable = match target {
                        // アクセラレータは大小を区別しない (K1)
                        TextTarget::Dialog => {
                            stroke.mods.is_empty() || stroke.mods == Modifiers::SHIFT
                        }
                        TextTarget::Editor | TextTarget::Field | TextTarget::Discard => {
                            stroke.mods.is_empty()
                        }
                    };
                    if printable {
                        self.type_text(target, c.encode_utf8(&mut [0; 4]));
                    }
                }
            }
            Resolution::Pending | Resolution::Cancelled | Resolution::UnassignedInSequence => {}
        }
        // 保留が続くなら which-key の待ちを数え直す (打つたびに 500 ms)
        self.chord_since = (!self.keymap.pending().is_empty()).then_some(self.state.now);
        self.which_key_shown = false;
    }

    fn on_text(&mut self, s: &str) {
        // チョードの保留中は、確認ダイアログでもアクセラレータより先に保留の続きとして照合する (02 §7.2 K1 / K2。
        // 2 打目の文字で選択肢が選ばれないように): 先頭の書記素を 2 打目として照合し、残りは捨てる。大文字は
        // 設定のキーと同じく `shift+小文字` にする (`char_stroke`)
        if !self.keymap.pending().is_empty() {
            let t = eve_text::Text::from(s);
            let end = eve_text::next_grapheme_boundary(&t, eve_text::ByteOff(0)).0;
            let first = s.get(..end).filter(|g| g.chars().count() == 1);
            match first.and_then(|g| g.chars().next()) {
                Some(c) => self.on_key(crate::keymap::char_stroke(c)),
                None => self.keymap.clear_pending(),
            }
            return;
        }
        let target = self.state.text_target(TextSource::Typed);
        self.type_text(target, s);
    }

    /// 打鍵の経路の文字 (`InputEvent::Text` と、割当の無い文字のキー) を、行き先 `target` に渡す。
    ///
    /// spec: 02 §7.2, 03 §15.7
    fn type_text(&mut self, target: TextTarget, s: &str) {
        match target {
            // 主体は `Typing` (自動閉じはこの経路だけに当てる。03 §15.7 の APR-2 (a))。入力欄へは `overlay_intercept` が入れる
            TextTarget::Editor | TextTarget::Field => {
                let args = Args::new().with_str("text", s);
                self.execute(
                    CommandInvocation::new(ids::EDIT_INSERT_TEXT, InvocationSource::Typing)
                        .with_args(args),
                );
            }
            // 確認ダイアログ: 複数書記素の Text はすべて捨て、1 書記素ならアクセラレータとして照合する (一致しなければ捨てる、K1)
            TextTarget::Dialog => {
                let mut it = s.chars();
                if let (Some(c), None) = (it.next(), it.next()) {
                    self.state.dialog_accelerator(c);
                }
            }
            TextTarget::Discard => {}
        }
    }

    /// 積んだ Effect を積んだ順に取り出す (02 §5.4)。Host が `Frontend::apply_effect` に渡す。
    pub fn drain_effects(&mut self) -> Vec<Effect> {
        self.state.drain_effects()
    }

    /// 積んだ `EditorEvent` を積んだ順に取り出す。
    pub fn drain_events(&mut self) -> Vec<EditorEvent> {
        self.state.drain_events()
    }

    /// 退避用の公開物を作る。dirty でない文書 (まだ保存していない標準入力の文書を除く。03 §10.1 の「対象」)・
    /// 読込中の文書・閉じた文書は `None` (スロットを空にする)。
    pub fn emergency_snapshot(&self, doc: DocumentId) -> Option<DocSnapshot> {
        self.state
            .rescue_snapshot(doc, crate::io::snapshot::SnapshotScope::Rescue)
    }

    /// `Effect::SetClipboard` の `Handle` の中身を取り出す (Host が実行時に呼ぶ、02 §4.4)。
    pub fn take_clipboard(&mut self, id: eve_view::ClipboardHandleId) -> Option<ClipboardSource> {
        self.state.take_clipboard(id)
    }

    /// ディスクにスワップが残っている文書と、書いたときのパス (無題は `None`)。Host が **正常終了のとき** に消す (03 §10.2「削除」)。
    /// 異常終了・緊急退避の終了では消さない (復旧の材料)。
    pub fn swap_leftovers(&self) -> Vec<(DocumentId, Option<crate::FsPath>)> {
        self.state.swap_leftovers()
    }

    /// 起動時の走査が見つけた置換途中の痕跡の提案 (新しい順。05 §4.6)。
    pub fn leftovers(&self) -> &[crate::Leftover] {
        &self.state.io.leftovers
    }

    /// 復旧で適用した古いスワップのうち、まだ消していないもの。Host が正常終了のときに消す。
    pub fn swap_recovered_leftovers(&self) -> Vec<crate::SwapEntry> {
        self.state.swap_recovered_leftovers()
    }

    /// 状態ディレクトリに触れるジョブ (03 §9.7.1 の (b) の表) が終わっていないか。終わっていなければ、状態ディレクトリが
    /// 応答しないかもしれないので、Host は「保存を中止して終了」の緊急退避を代替の退避先に書く (02 §11.2.1 の「応答しない
    /// 退避先」)。
    ///
    /// spec: 02 §11.2.1, 03 §9.7.1
    pub fn state_dir_busy(&self) -> bool {
        self.state.state_dir_busy()
    }

    /// 前回の呼び出しの後に、退避用の公開物 (`DocSnapshot`) が変わった文書を取り出す (03 §6.5 手順 12)。
    pub fn take_snapshot_updates(&mut self) -> Vec<DocumentId> {
        self.state.take_snapshot_updates()
    }

    /// Window の Frame を作る (可視範囲だけ。コストは文書の大きさに依存しない)。
    pub fn frame(&mut self, window: WindowId) -> Option<eve_view::Frame> {
        // タブラインの出し入れを今の文書の数に合わせてから作る (03 §9.9 の PANE-12 (b))
        self.state.sync_tab_line();
        // 対応括弧の強調を、表示中の各ペインの主のカーソルについて求め直す (03 §5.7 の BRK-5。鍵が同じ間は探さない)
        self.state.sync_bracket_marks(window);
        let mut f = crate::layout::build_frame(&self.state, window, self.keymap.pending());
        if let Some(f) = f.as_mut() {
            f.which_key = self.which_key_model();
        }
        self.state.mark_rendered();
        f
    }

    /// 保留が 500 ms を超えていれば、続けて押せるキーの一覧 (04 §7.4)。
    fn which_key_model(&self) -> Option<eve_view::WhichKeyModel> {
        if !self.which_key_due() {
            return None;
        }
        let state = &self.state;
        let contexts = Self::contexts_for(state.input_context());
        let cat = state.catalog();
        let items: Vec<eve_view::WhichKeyItem> = self
            .keymap
            .continuations(contexts, &|n| state.context_value(n))
            .into_iter()
            .map(|(key, cmd)| {
                let text = cmd
                    .as_deref()
                    .map(|c| cat.get(&format!("cmd.{c}.title")).unwrap_or(c).to_owned())
                    .unwrap_or_else(|| "…".to_owned());
                eve_view::WhichKeyItem {
                    key,
                    text: crate::layout::cell_text(&text, eve_view::CutPolicy::End),
                    more: cmd.is_none(),
                }
            })
            .collect();
        (!items.is_empty()).then(|| eve_view::WhichKeyModel {
            prefix: self.keymap.pending().to_vec(),
            items,
        })
    }

    /// 前回の Frame の後に、描き直しが要る変化があった。
    pub fn needs_render(&self) -> bool {
        self.state.needs_render()
    }
}
