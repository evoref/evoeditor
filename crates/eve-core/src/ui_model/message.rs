//! メッセージ行 (docs/04 §8.9、docs/07 §17、01 FR-505)。MessageKey と引数を選択中の言語で文字列に解決し、
//! 現在のメッセージとして持つ。Frame の `MessageModel` は `layout` が作る。

use eve_config::Catalog;
use eve_view::{EditorEvent, MessageLevel};

use crate::editor::state::EditorState;
use crate::ui_model::keys;

/// 表示中のメッセージ (解決済みの文言)。
#[derive(Clone, Debug)]
pub(crate) struct ShownMessage {
    pub level: MessageLevel,
    pub text: String,
    pub hint: Option<String>,
    /// 文言キー (同じ理由の拒否を 1 回にまとめる判定に使う、04 §15.2)。
    pub key: String,
    /// 表示した時刻 (Warning は最低 1 秒表示する、04 §8.9)。
    pub shown_at: crate::time::Tick,
}

/// 読み取り専用の理由の文言キー (`ui.read_only_reason.*`、04 §15.2)。`InvalidBytes` は、私用文字と衝突した文書 (b)
/// (`pua_escape == DisabledCollision`) では文言を分ける (03 §8.3.1 の「読み取り専用のときの案内」)。標準入力を途中まで
/// しか読んでいない (`LoadIncomplete`、v0.4 の M25) は `ui.read_only_reason.load_incomplete`。
pub(crate) fn read_only_reason_key(
    doc: &crate::document::Document,
    r: crate::document::ReadOnlyReason,
) -> Option<&'static str> {
    use crate::document::ReadOnlyReason as R;
    Some(match r {
        R::FileAttribute => keys::UI_READ_ONLY_REASON_FILE_ATTRIBUTE,
        R::UserRequested => keys::UI_READ_ONLY_REASON_USER_REQUESTED,
        R::NoWritePermission => keys::UI_READ_ONLY_REASON_NO_WRITE_PERMISSION,
        R::InvalidBytes
            if doc.format.pua_escape == eve_encoding::PuaEscapeMode::DisabledCollision =>
        {
            keys::UI_READ_ONLY_REASON_INVALID_BYTES_COLLISION
        }
        R::InvalidBytes => keys::UI_READ_ONLY_REASON_INVALID_BYTES,
        R::StatefulEncodingWithInvalidBytes => keys::UI_READ_ONLY_REASON_STATEFUL,
        R::Binary => keys::UI_READ_ONLY_REASON_BINARY,
        R::LargeFileViewer => keys::UI_READ_ONLY_REASON_LARGE_FILE_VIEWER,
        R::LoadIncomplete => keys::UI_READ_ONLY_REASON_LOAD_INCOMPLETE,
    })
}

/// 履歴に残すメッセージの上限 (04 §8.9、02 §14.1 MR8)。
pub(crate) const HISTORY_MAX: usize = 1_000;

/// 履歴の 1 件 (解決済みの文言)。時刻は起動からの経過 (core は壁時計を持たない)。
#[derive(Clone, Debug)]
pub(crate) struct LoggedMessage {
    pub level: MessageLevel,
    pub text: String,
    pub hint: Option<String>,
    pub at: crate::time::Tick,
}

impl EditorState {
    /// 選択中の言語の文言カタログ (ユーザーの言語ファイルを重ねた表、07 §17.4)。
    pub fn catalog(&self) -> &Catalog {
        &self.settings.catalog
    }

    /// 選択中の言語を補う言語の **同梱の** カタログ (重ねる前の表)。言語ファイル自身の診断に使う (07 §17.4)。
    pub fn builtin_catalog(&self) -> &'static Catalog {
        Catalog::builtin(self.settings.locale)
    }

    /// `{key:<command_id>}` のキー表記を引く (解決済みキーマップの第一割当)。`Editor` がキーマップの変更ごとに更新する。
    pub(crate) fn key_label(&self, command: &str) -> Option<String> {
        self.keys.key_labels.get(command).cloned()
    }

    /// メッセージ・ヒントに出すキーの表記 (`labels`、コマンド ID → 表記) と割当の列 (`seqs`) を差し替える。
    pub fn set_key_bindings(
        &mut self,
        labels: std::collections::BTreeMap<String, String>,
        seqs: std::collections::BTreeMap<String, Vec<eve_view::KeyStroke>>,
    ) {
        self.keys.key_labels = labels;
        self.keys.key_seqs = seqs;
    }

    /// すべての割当を更新する (ヘルプのキー一覧用)。
    pub(crate) fn set_all_key_bindings(
        &mut self,
        all: std::collections::BTreeMap<String, Vec<crate::ui_model::help::KeyEntry>>,
    ) {
        self.keys.key_all = all;
    }

    pub(crate) fn key_sequence(&self, command: &str) -> Option<Vec<eve_view::KeyStroke>> {
        self.keys.key_seqs.get(command).cloned()
    }

    /// `MessageKey` を解決して表示する。`msg.*` は `.text` と `.hint`、それ以外は 1 つの文。
    /// 外向きには `EditorEvent::MessageShown` (キーだけ) も積む。
    /// メッセージ `key` の本文だけを解決する (確認ダイアログの本文に入れる。`hint` は含めない)。
    pub(crate) fn message_text(&self, key: &str, args: &[(&str, &str)]) -> String {
        let cat = self.catalog();
        let label = |c: &str| self.key_label(c);
        let text_key = format!("{key}.text");
        if cat.contains(&text_key) {
            cat.render(&text_key, args, &label)
        } else {
            cat.render(key, args, &label)
        }
    }

    /// 読み取り専用の文書を編集しようとした: 理由つきで拒否したことを示す (`msg.edit.read_only`、FR-116 AC-1)。
    /// v0.4 の M23 から、理由ごとにメッセージを分ける (03 §8.3.1 の「読み取り専用のときの案内」、04 §15.2): 解除できない
    /// 理由があればそれ (衝突の文書 (b)・ISO-2022-JP・バイナリは専用のメッセージ。ほかは `msg.edit.read_only` に
    /// その理由)、無ければ `InvalidBytes` (切替で、確認の後に編集できる)、どちらでもなければ `msg.edit.read_only`。
    pub(crate) fn notify_read_only(&mut self) {
        self.notify_read_only_of(self.active_document());
    }

    /// `notify_read_only` の文書を指定する形 (前に出ていない文書に当てる非同期の編集の結果。03 §15.8 の TXT-6)。
    pub(crate) fn notify_read_only_of(&mut self, doc: Option<eve_view::DocumentId>) {
        use crate::document::ReadOnlyReason as R;
        let doc = doc.and_then(|d| self.document(d));
        // 読込中 (`Loading` / 先行表示の `Partial`) は理由ではなく状態: 読込を待つか取り消すかを案内する専用の
        // メッセージ (03 §9.2.1 の「できない操作」、04 §15.2 の `msg.edit.read_only_loading`)
        if doc.is_some_and(|d| d.load_state != crate::document::LoadState::Ready) {
            self.show_message(
                eve_view::MessageLevel::Warn,
                keys::MSG_EDIT_READ_ONLY_LOADING,
                &[],
            );
            return;
        }
        let blocking = doc.and_then(crate::document::Document::blocking_read_only_reason);
        let key = match blocking {
            // 解除できない `InvalidBytes`: 衝突の文書 (b) は専用のメッセージ。由来の文字コードの無い文書 (文字コードの違う
            // 復旧の後など) は、切替の案内をしない一般のメッセージ (`{reason}` は「不正なバイトを含むファイル」)
            Some(R::InvalidBytes)
                if doc.is_some_and(|d| {
                    d.format.pua_escape == eve_encoding::PuaEscapeMode::DisabledCollision
                }) =>
            {
                keys::MSG_EDIT_READ_ONLY_PUA_COLLISION
            }
            Some(R::StatefulEncodingWithInvalidBytes) => keys::MSG_EDIT_READ_ONLY_STATEFUL,
            Some(R::Binary) => keys::MSG_EDIT_READ_ONLY_BINARY,
            Some(_) => keys::MSG_EDIT_READ_ONLY,
            None if doc.is_some_and(|d| d.read_only.contains(R::InvalidBytes)) => {
                keys::MSG_EDIT_READ_ONLY_INVALID_BYTES
            }
            None => keys::MSG_EDIT_READ_ONLY,
        };
        // `{reason}` は解除できない理由、無ければ優先順で先頭の理由
        let reason = doc
            .and_then(|d| {
                let r = d
                    .blocking_read_only_reason()
                    .or_else(|| d.read_only.primary())?;
                read_only_reason_key(d, r)
            })
            .map(|k| self.catalog().render(k, &[], &|_| None))
            .unwrap_or_default();
        self.show_message(eve_view::MessageLevel::Warn, key, &[("reason", &reason)]);
    }

    /// カタログのキー `key` の文言を `args` で埋めてメッセージに出し、履歴に積む。`<key>.text` / `<key>.hint` があればその 2 つを使う。
    pub fn show_message(&mut self, level: MessageLevel, key: &str, args: &[(&str, &str)]) {
        let (text, hint) = self.resolve_message(self.catalog(), key, args);
        self.push_message(level, key, text, hint);
    }

    /// ファイル監視の知らせ (情報、03 §9.5.1 の WATCH-6 / WATCH-7)。表示中のメッセージが警告・エラーなら、それを置き換えずに
    /// 履歴にだけ積む (読まれていない警告・エラーを、利用者の操作に依らない監視の知らせで消さない)。
    pub(crate) fn show_watch_message(&mut self, key: &str, args: &[(&str, &str)]) {
        self.show_background_message(MessageLevel::Info, key, args);
    }

    /// 利用者の操作に依らず、ジョブの結果で非同期に届く知らせ (監視の知らせ、`.editorconfig` とワークスペース層の診断の
    /// 要約。07 §10.3 の段 6 の細目)。表示中のメッセージが警告・エラーなら、それを置き換えずに履歴にだけ積む。
    pub(crate) fn show_background_message(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
    ) {
        let (text, hint) = self.resolve_message(self.catalog(), key, args);
        self.push_background_message(level, key, text, hint);
    }

    /// `show_background_message` の、補う言語の **同梱の** カタログで解決するもの (言語ファイルの診断の要約、07 §17.4)。
    pub(crate) fn show_builtin_background_message(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
    ) {
        let (text, hint) = self.resolve_message(self.builtin_catalog(), key, args);
        self.push_background_message(level, key, text, hint);
    }

    /// 表示中のメッセージが警告・エラーか (非同期の知らせで置き換えない)。
    pub(crate) fn message_is_alert(&self) -> bool {
        self.ui
            .message
            .as_ref()
            .is_some_and(|m| m.level != MessageLevel::Info)
    }

    /// 解決した非同期の知らせを出す: 表示中が警告・エラーなら履歴にだけ積み、そうでなければ `push_message` と同じ。
    fn push_background_message(
        &mut self,
        level: MessageLevel,
        key: &str,
        text: String,
        hint: Option<String>,
    ) {
        if !self.message_is_alert() {
            self.push_message(level, key, text, hint);
            return;
        }
        self.log_message(level, text, hint);
    }

    /// 解決したメッセージを履歴に積む (表示は変えない。上限を超えたら古いものから捨てる)。
    fn log_message(&mut self, level: MessageLevel, text: String, hint: Option<String>) {
        if self.ui.message_log.len() >= HISTORY_MAX {
            self.ui.message_log.pop_front();
        }
        self.ui.message_log.push_back(LoggedMessage {
            level,
            text,
            hint,
            at: self.now,
        });
    }

    /// 答えずに置き換わった確認の内容 `text` (解決済み) を、エラーの非同期の知らせとして残す。表示中の警告・エラーを置き換えずに
    /// 履歴にだけ積んだときは、読まれていないものがあると分かるように未読に数える。`key` は確認の本文のキー。
    ///
    /// spec: 03 §9.7, 04 §8.9
    pub(crate) fn show_replaced_alert(&mut self, key: &str, text: String) {
        let hidden = self.message_is_alert();
        self.push_background_message(MessageLevel::Error, key, text, None);
        if hidden {
            self.count_hidden_message();
        }
    }

    /// 貼り付けを捨てた知らせ (情報)。表示中の警告・エラーは置き換えず、履歴にだけ積んで未読に数える。
    ///
    /// spec: 04 §6.6, 04 §8.9
    pub(crate) fn show_info_keeping_alert(&mut self, key: &str) {
        let hidden = self.message_is_alert();
        self.show_background_message(MessageLevel::Info, key, &[]);
        if hidden {
            self.count_hidden_message();
        }
    }

    /// 表示せずに履歴にだけ積んだ知らせを、未読に数える。
    ///
    /// spec: 04 §8.9
    fn count_hidden_message(&mut self) {
        self.ui.unread = self.ui.unread.saturating_add(1);
        self.mark_dirty_render();
    }

    /// `show_background_message` に付記 `suffix` (無ければ付けない) を足したもの。表示中のメッセージが警告・エラーなら
    /// 置き換えずに履歴にだけ積む (積んだ保存要求の再実行の完了、03 §9.7 の「深さ 1 の待ち行列の細目」)。
    pub(crate) fn show_background_message_with_suffix(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
        suffix: Option<&str>,
    ) {
        let (text, hint) = self.resolve_message(self.catalog(), key, args);
        let text = match suffix {
            Some(s) => format!("{text} {s}"),
            None => text,
        };
        self.push_background_message(level, key, text, hint);
    }

    /// メッセージ `key` に付記 `suffix` (無ければ付けない) を足して、表示せずに履歴にだけ積む。
    pub(crate) fn log_message_with_suffix(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
        suffix: Option<&str>,
    ) {
        let (text, hint) = self.resolve_message(self.catalog(), key, args);
        let text = match suffix {
            Some(s) => format!("{text} {s}"),
            None => text,
        };
        self.log_message(level, text, hint);
    }

    /// `show_message` の本文の後ろに `suffix` を空白をはさんで足したもの (保存時の変換の付記、04 §8.16)。対処 (`.hint`) は
    /// そのまま。
    pub(crate) fn show_message_appended(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
        suffix: &str,
    ) {
        let (text, hint) = self.resolve_message(self.catalog(), key, args);
        self.push_message(level, key, format!("{text} {suffix}"), hint);
    }

    /// `show_message` の、補う言語の **同梱の** カタログで解決するもの (言語ファイルの診断の要約。重ねた表が壊れていても
    /// 読めるように、07 §17.4)。
    pub(crate) fn show_builtin_message(
        &mut self,
        level: MessageLevel,
        key: &str,
        args: &[(&str, &str)],
    ) {
        let (text, hint) = self.resolve_message(self.builtin_catalog(), key, args);
        self.push_message(level, key, text, hint);
    }

    /// メッセージ `key` の (本文, 対処)。`<key>.text` / `<key>.hint` があればその 2 つ、無ければ 1 つの文。
    fn resolve_message(
        &self,
        cat: &Catalog,
        key: &str,
        args: &[(&str, &str)],
    ) -> (String, Option<String>) {
        let label = |c: &str| self.key_label(c);
        let text_key = format!("{key}.text");
        if cat.contains(&text_key) {
            let hint_key = format!("{key}.hint");
            (
                cat.render(&text_key, args, &label),
                cat.contains(&hint_key)
                    .then(|| cat.render(&hint_key, args, &label)),
            )
        } else {
            (cat.render(key, args, &label), None)
        }
    }

    /// 解決したメッセージを出して履歴に積む。
    fn push_message(&mut self, level: MessageLevel, key: &str, text: String, hint: Option<String>) {
        // 表示中のメッセージが読まれる前に置き換わったら、未読として数える (履歴は `ui.message_history` で見る)
        if self.ui.message.is_some() {
            self.ui.unread = self.ui.unread.saturating_add(1);
        }
        self.log_message(level, text.clone(), hint.clone());
        self.ui.message = Some(ShownMessage {
            level,
            text,
            hint,
            key: key.to_owned(),
            shown_at: self.now,
        });
        self.push_event(EditorEvent::MessageShown {
            level,
            key: key.to_owned(),
        });
        self.mark_dirty_render();
    }

    /// キー入力でメッセージを消す (04 §8.9): Info は次のキー入力で、Warning は `Esc` または (最低 1 秒表示した後の)
    /// 次のキー入力で、Error は `Esc` で消える。`Esc` の優先順位 (オーバーレイ・チョード・読込の取消が先) は呼び出し側が決める。
    /// `Esc` で警告・エラーを消したら `true` (その `Esc` はメッセージを消すことだけを行う、04 §7.5)。
    pub(crate) fn dismiss_message_on_key(&mut self, is_esc: bool) -> bool {
        let now = self.now;
        let dismiss = match &self.ui.message {
            Some(m) => match m.level {
                MessageLevel::Info => true,
                MessageLevel::Warn => {
                    is_esc || now.saturating_sub(m.shown_at) >= crate::time::Millis(1000)
                }
                _ => is_esc,
            },
            None => false,
        };
        let warn_or_error = self
            .ui
            .message
            .as_ref()
            .is_some_and(|m| m.level != MessageLevel::Info);
        if dismiss {
            self.ui.message = None;
            self.ui.unread = 0;
            self.mark_dirty_render();
        }
        dismiss && is_esc && warn_or_error
    }

    /// 表示中のメッセージの文言キー (同じ理由の拒否を 1 回にまとめる)。
    pub(crate) fn shown_message_key(&self) -> Option<&str> {
        self.ui.message.as_ref().map(|m| m.key.as_str())
    }

    /// 編集などのコマンドを実行したら Error を消す (カーソル移動では消えない)。
    pub(crate) fn dismiss_error_on_command(&mut self) {
        if self
            .ui
            .message
            .as_ref()
            .is_some_and(|m| m.level == MessageLevel::Error)
        {
            self.ui.message = None;
            self.ui.unread = 0;
            self.mark_dirty_render();
        }
    }

    pub(crate) fn unread_messages(&self) -> u16 {
        self.ui.unread
    }

    pub(crate) fn current_message(&self) -> Option<&ShownMessage> {
        self.ui.message.as_ref()
    }
}
