//! Host が Editor に渡すもの (docs/02 §5.4、docs/review/v0.3-findings.md の STR-B3)。Host は `EditorState` に直接触らず
//! (`state_mut()` を使わず)、起動の前の設定は `Editor::configure`、起動の後に Host が知った事実は `Editor::report` で渡す。

use super::Editor;
use crate::io::config_reload::ConfigSources;

/// 起動の前に Host が渡す設定 (`start` / `run` の前)。`None` の項目は変えない。渡した順に、その場で当てる。
#[derive(Default)]
pub struct StartupConfig {
    /// ログファイルの場所 (設定の問題の要約に出す)。
    pub log_path: Option<Option<String>>,
    /// OS のロケール由来の文字コードのヒント (`file.default_encoding = "system"`、05 §6)。
    pub system_encoding: Option<Option<crate::Encoding>>,
    /// 設定の値。
    pub config: Option<eve_config::Config>,
    /// 設定の値の由来 (`config.show`、07 §3.5)。
    pub config_origins: Option<eve_config::Origins>,
    /// ユーザー層 (設定ファイルだけを重ねたもの。ワークスペース層を重ねる土台と「方向のみ」の比較の下の層、07 §12.3 / §12.5)。
    pub config_user: Option<eve_config::UserLayer>,
    /// 設定ファイルの `[[language]]` の定義 (`eve_config::Resolved::languages`、07 §9.6)。起動時の言語定義の読込に渡す。
    pub config_languages: Option<Vec<eve_config::LanguageDef>>,
    /// テーマファイルから読んだテーマ (名前、読めなければ `None`。07 §8.6)。
    pub user_theme: Option<(String, Option<eve_config::theme::Theme>)>,
    /// 設定の読込元 (`config.reload` が同じ元を読み直す、07 §6)。
    pub config_sources: Option<ConfigSources>,
    /// UI の言語 (07 §17.1)。文言の表は、その言語の同梱の表になる。
    pub locale: Option<eve_config::Locale>,
    /// 選んだ言語の文言の表 (同梱の表にユーザーの言語ファイルを重ねたもの、07 §17.4)。`locale` の後に当てる。
    pub catalog: Option<std::sync::Arc<eve_config::Catalog>>,
    /// ユーザーの言語ファイルの事実 (候補の言語・選んだ言語のファイルの起動時の大きさと更新日時。07 §17.4)。
    pub locale_files: Option<crate::io::config_reload::LocaleFiles>,
    /// `--workspace` / `-w` の値 (入力されたまま、07 §18.3)。起動 (`open_initial*`) が投入するルートの検出に渡す (03 §12.7.1)。
    pub workspace: Option<String>,
    /// 置換中の計数 (本番の `FileSystem` と同じもの)。「保存を中止して終了」が、応答しない保存を残して終了してよいかを
    /// 決めるのに使う (02 §4.4、03 §9.7.1 の (c))。
    pub replacing: Option<crate::ReplacingCount>,
}

/// 起動の後に Host が Editor に知らせる事実。
pub enum HostReport<'a> {
    /// frontend の編集面の大きさ (起動のとき。以後の大きさの変化は `InputEvent::Resize`)。
    Viewport {
        /// 列数 (表示セル)。
        cols: u16,
        /// 行数。
        rows: u16,
    },
    /// 設定ファイルの読込の診断 (最初の Frame の後にメッセージとして出す、07 §4.3)。`file` は表示名。
    ConfigDiagnostics {
        /// 設定ファイルの表示名。
        file: &'a str,
        /// そのファイルの診断。
        diagnostics: &'a [eve_config::Diagnostic],
    },
    /// ユーザーの言語ファイル・言語の選択の診断 (07 §17.4)。`ConfigDiagnostics` と同じ経路で出すが、文言は補う言語の
    /// 同梱の表で出し、`config.reload` でも一覧に残す。`file` は `locales/<lang>.toml`・`locales/`・`--locale`・`EVE_LANG`。
    LocaleDiagnostics {
        /// 表示名。
        file: &'a str,
        /// その診断。
        diagnostics: &'a [eve_config::Diagnostic],
    },
    /// システムのクリップボードを使えず、内部レジスタに切り替えた (書込・取得の失敗、非対応、上限の超過、取得の期限切れ。
    /// 02 §6.3)。core が `msg.clipboard.fallback` を同じ起動の中で最初の 1 回だけ示す (01 FR-205 AC-2)。
    ClipboardFallback {
        /// 切り替えた理由。
        reason: crate::ClipboardFallbackReason,
    },
}

impl Editor {
    /// 起動の前の設定を当てる。項目の順は `StartupConfig` の欄の順 (Host の呼び出しの順と同じになるよう、
    /// Host は 1 項目ずつ渡す)。
    pub fn configure(&mut self, c: StartupConfig) {
        let st = &mut self.state;
        if let Some(path) = c.log_path {
            st.set_log_path(path);
        }
        if let Some(enc) = c.system_encoding {
            st.set_system_encoding(enc);
        }
        if let Some(config) = c.config {
            st.set_config(config);
        }
        if let Some(origins) = c.config_origins {
            st.settings.config_origins = origins;
            // 文書ごとの値は由来 (`--set` か) で決まる (07 §3.6 の LAYER-1)
            st.refresh_all_doc_settings();
        }
        if let Some(user) = c.config_user {
            st.settings.user_layer = Some(user);
        }
        if let Some(defs) = c.config_languages {
            st.set_config_languages(defs);
        }
        if let Some((name, theme)) = c.user_theme {
            st.set_user_theme(&name, theme);
        }
        if let Some(sources) = c.config_sources {
            st.set_config_sources(sources);
        }
        if let Some(locale) = c.locale {
            st.set_locale(locale);
        }
        if let Some(catalog) = c.catalog {
            st.set_catalog(catalog);
        }
        if let Some(files) = c.locale_files {
            st.io.locale_files = files;
        }
        if let Some(w) = c.workspace {
            st.workspace.set_explicit_arg(Some(w));
        }
        if let Some(r) = c.replacing {
            st.io.replacing = r;
        }
    }

    /// Host が知った事実を渡す。
    pub fn report(&mut self, r: HostReport<'_>) {
        match r {
            HostReport::Viewport { cols, rows } => self.state.set_viewport(cols, rows),
            HostReport::ConfigDiagnostics { file, diagnostics } => {
                self.state.report_config(file, diagnostics);
            }
            HostReport::LocaleDiagnostics { file, diagnostics } => {
                self.state.report_locale(file, diagnostics);
            }
            HostReport::ClipboardFallback { reason } => {
                self.state.notify_clipboard_fallback(reason)
            }
        }
    }
}
