//! eve-core が使う文言キー (MessageKey、04 §15.2 の目録。docs/review/v0.3-findings.md の STR-B4 (3))。
//! 製品のコードはキーを文字列で書かず、ここの定数を使う。`msg.*` / `info.*` はメッセージの基の名前
//! (`.text` / `.hint` を付けずに `push_message` などに渡す名前)。どの定数も同梱の `ja` と `en` にあることを
//! 試験で確かめる (キーが無いと文言の代わりにキー名が出る)。

pub(crate) const HINT_UI_CANCEL: &str = "hint.ui.cancel";
pub(crate) const INFO_APP_RELEASE_SUMMARY: &str = "info.app.release_summary";
pub(crate) const INFO_APP_UPDATED: &str = "info.app.updated";
pub(crate) const INFO_BRACKET_NO_MATCH: &str = "info.bracket.no_match";
pub(crate) const INFO_BRACKET_NONE: &str = "info.bracket.none";
pub(crate) const INFO_BRACKET_TOO_FAR: &str = "info.bracket.too_far";
pub(crate) const INFO_COMMENT_NO_LINES: &str = "info.comment.no_lines";
pub(crate) const INFO_COMMENT_UNSUPPORTED: &str = "info.comment.unsupported";
pub(crate) const INFO_CONFIG_DIAGNOSTIC_NO_FILE: &str = "info.config.diagnostic_no_file";
pub(crate) const INFO_CONFIG_LOCALE_RESTART: &str = "info.config.locale_restart";
pub(crate) const INFO_CONFIG_NO_DIAGNOSTICS: &str = "info.config.no_diagnostics";
pub(crate) const INFO_CONFIG_RELOAD_RESTART: &str = "info.config.reload_restart";
pub(crate) const INFO_CONFIG_RELOAD_UNCHANGED: &str = "info.config.reload_unchanged";
pub(crate) const INFO_CONFIG_RELOADED: &str = "info.config.reloaded";
pub(crate) const INFO_CONFIG_UNSUPPORTED: &str = "info.config.unsupported";
pub(crate) const INFO_CURSOR_LIMIT: &str = "info.cursor.limit";
pub(crate) const INFO_LANG_CHANGED: &str = "info.lang.changed";
pub(crate) const INFO_EOL_CONVERTED: &str = "info.eol.converted";
pub(crate) const INFO_EOL_UNCHANGED: &str = "info.eol.unchanged";
pub(crate) const INFO_EXTERNAL_UNCHANGED: &str = "info.external.unchanged";
pub(crate) const INFO_GOTO_LINE_CLAMPED: &str = "info.goto_line.clamped";
pub(crate) const INFO_HINT_BAR_HIDDEN: &str = "info.hint_bar.hidden";
pub(crate) const INFO_HINT_BAR_SHOWN: &str = "info.hint_bar.shown";
pub(crate) const INFO_HISTORY_COPIED: &str = "info.history.copied";
pub(crate) const INFO_JUMP_NO_BACK: &str = "info.jump.no_back";
pub(crate) const INFO_JUMP_NO_FORWARD: &str = "info.jump.no_forward";
pub(crate) const INFO_LEFTOVER_DELETED: &str = "info.leftover.deleted";
pub(crate) const INFO_LEFTOVER_RESTORED: &str = "info.leftover.restored";
pub(crate) const INFO_MOUSE_DISABLED: &str = "info.mouse.disabled";
pub(crate) const INFO_MOUSE_ENABLED: &str = "info.mouse.enabled";
pub(crate) const INFO_OPEN_ALREADY_OPEN: &str = "info.open.already_open";
pub(crate) const INFO_OPEN_CANCELLED: &str = "info.open.cancelled";
pub(crate) const INFO_OPEN_GUESS_UNSUPPORTED: &str = "info.open.guess_unsupported";
pub(crate) const INFO_OPEN_LONG_LINE: &str = "info.open.long_line";
pub(crate) const INFO_OPEN_NEW_FILE: &str = "info.open.new_file";
pub(crate) const INFO_OPEN_PARTIAL_END: &str = "info.open.partial_end";
pub(crate) const INFO_OPEN_PRESERVE_OFF: &str = "info.open.preserve_off";
pub(crate) const INFO_OPEN_PRESERVE_PARTIAL: &str = "info.open.preserve_partial";
pub(crate) const INFO_OPEN_SAME_FILE: &str = "info.open.same_file";
pub(crate) const INFO_OPEN_REDETECTED: &str = "info.open.redetected";
pub(crate) const INFO_PANE_COLLAPSED: &str = "info.pane.collapsed";
pub(crate) const INFO_PANE_NO_ROOM: &str = "info.pane.no_room";
pub(crate) const INFO_PANE_SINGLE_PANE: &str = "info.pane.single_pane";
pub(crate) const INFO_PASTE_AS_BYTES: &str = "info.paste.as_bytes";
pub(crate) const INFO_PASTE_DISCARDED: &str = "info.paste.discarded";
pub(crate) const INFO_PASTE_ESCAPE_AS_TEXT: &str = "info.paste.escape_as_text";
pub(crate) const INFO_PASTE_FIRST_LINE_ONLY: &str = "info.paste.first_line_only";
pub(crate) const INFO_PASTE_MULTI_TOO_LARGE: &str = "info.paste.multi_too_large";
pub(crate) const INFO_PASTE_NOTATION_AS_TEXT: &str = "info.paste.notation_as_text";
pub(crate) const INFO_PASTE_PUA_AS_TEXT: &str = "info.paste.pua_as_text";
pub(crate) const INFO_PASTE_SEARCH_NOTATION: &str = "info.paste.search_notation";
pub(crate) const INFO_PROMPT_TARGET_CLOSED: &str = "info.prompt.target_closed";
pub(crate) const INFO_QUIT_ANSWER_FIRST: &str = "info.quit.answer_first";
pub(crate) const INFO_QUIT_STOPPED: &str = "info.quit.stopped";
pub(crate) const INFO_QUIT_WAITING_RECOVERY: &str = "info.quit.waiting_recovery";
pub(crate) const INFO_READ_ONLY_RELEASED: &str = "info.read_only.released";
pub(crate) const INFO_READ_ONLY_RELEASED_INVALID_BYTES: &str =
    "info.read_only.released_invalid_bytes";
pub(crate) const INFO_READ_ONLY_SET: &str = "info.read_only.set";
pub(crate) const INFO_RELOAD_BUSY: &str = "info.reload.busy";
pub(crate) const INFO_RELOAD_DONE: &str = "info.reload.done";
pub(crate) const INFO_RELOAD_DONE_READ_ONLY: &str = "info.reload.done_read_only";
pub(crate) const INFO_REOPEN_HISTORY_CLEARED: &str = "info.reopen.history_cleared";
pub(crate) const INFO_SAVE_ABORTED: &str = "info.save.aborted";
pub(crate) const INFO_SAVE_DONE: &str = "info.save.done";
pub(crate) const INFO_SAVE_ESCAPE_MERGE_CANCELLED: &str = "info.save.escape_merge_cancelled";
pub(crate) const INFO_SAVE_ESCAPE_MERGED: &str = "info.save.escape_merged";
pub(crate) const INFO_SAVE_IN_PLACE: &str = "info.save.in_place";
pub(crate) const INFO_SAVE_IN_PROGRESS: &str = "info.save.in_progress";
pub(crate) const INFO_SAVE_PARTIAL_SAVED: &str = "info.save.partial_saved";
pub(crate) const INFO_SAVE_TO_RECOVERY: &str = "info.save.to_recovery";
pub(crate) const INFO_SAVE_UNCHANGED: &str = "info.save.unchanged";
pub(crate) const INFO_SAVE_ALL_DONE: &str = "info.save_all.done";
pub(crate) const INFO_SAVE_ALL_DONE_SKIPPED: &str = "info.save_all.done_skipped";
pub(crate) const INFO_SAVE_ALL_NONE: &str = "info.save_all.none";
pub(crate) const INFO_SELECT_NO_MORE_MATCHES: &str = "info.select.no_more_matches";
pub(crate) const INFO_SELECT_NO_WORD: &str = "info.select.no_word";
pub(crate) const INFO_SELECT_QUERY_TOO_LONG: &str = "info.select.query_too_long";
pub(crate) const INFO_SELECT_TOO_MANY_MATCHES: &str = "info.select.too_many_matches";
pub(crate) const INFO_SEARCH_NO_SELECTION: &str = "info.search.no_selection";
pub(crate) const INFO_SEARCH_REPLACE_EMPTY_QUERY: &str = "info.search.replace_empty_query";
pub(crate) const INFO_SEARCH_REPLACE_NO_MATCH: &str = "info.search.replace_no_match";
pub(crate) const INFO_SEARCH_REPLACED: &str = "info.search.replaced";
pub(crate) const INFO_SEARCH_REPLACED_FOLDED: &str = "info.search.replaced_folded";
pub(crate) const INFO_SEARCH_REPLACED_FOLDED_LINES_ADDED: &str =
    "info.search.replaced_folded_lines_added";
pub(crate) const INFO_SEARCH_REPLACED_FOLDED_LINES_REMOVED: &str =
    "info.search.replaced_folded_lines_removed";
pub(crate) const INFO_SEARCH_REPLACED_LINES_ADDED: &str = "info.search.replaced_lines_added";
pub(crate) const INFO_SEARCH_REPLACED_LINES_REMOVED: &str = "info.search.replaced_lines_removed";
pub(crate) const INFO_SEARCH_WRAPPED_BACKWARD: &str = "info.search.wrapped_backward";
pub(crate) const INFO_SEARCH_WRAPPED_FORWARD: &str = "info.search.wrapped_forward";
pub(crate) const INFO_STDIN_STOPPED: &str = "info.stdin.stopped";
pub(crate) const INFO_STDIN_TERMINAL: &str = "info.stdin.terminal";
pub(crate) const INFO_SWAP_APPLIED_READ_ONLY: &str = "info.swap.applied_read_only";
pub(crate) const INFO_SWAP_DISCARDED: &str = "info.swap.discarded";
pub(crate) const INFO_SWAP_ENCODING_MISMATCH: &str = "info.swap.encoding_mismatch";
pub(crate) const INFO_SWAP_RECOVERED: &str = "info.swap.recovered";
pub(crate) const INFO_UNDO_HISTORY_TRIMMED: &str = "info.undo.history_trimmed";
pub(crate) const MSG_CLI_DIRECTORY_IGNORED: &str = "msg.cli.directory_ignored";
pub(crate) const MSG_CLIPBOARD_FALLBACK: &str = "msg.clipboard.fallback";
pub(crate) const MSG_CONFIG_PROBLEM: &str = "msg.config.problem";
pub(crate) const MSG_CONFIG_PROBLEMS: &str = "msg.config.problems";
pub(crate) const MSG_CONFIG_RELOAD_KEPT: &str = "msg.config.reload_kept";
pub(crate) const MSG_CONFIG_RELOAD_BUSY_KEPT: &str = "msg.config.reload_busy_kept";
pub(crate) const MSG_EDIT_READ_ONLY: &str = "msg.edit.read_only";
pub(crate) const MSG_EDIT_READ_ONLY_BINARY: &str = "msg.edit.read_only_binary";
pub(crate) const MSG_EDIT_READ_ONLY_INVALID_BYTES: &str = "msg.edit.read_only_invalid_bytes";
pub(crate) const MSG_EDIT_READ_ONLY_LOADING: &str = "msg.edit.read_only_loading";
pub(crate) const MSG_EDIT_READ_ONLY_PUA_COLLISION: &str = "msg.edit.read_only_pua_collision";
pub(crate) const MSG_EDIT_READ_ONLY_STATEFUL: &str = "msg.edit.read_only_stateful";
pub(crate) const MSG_EOL_CONVERT_STALE: &str = "msg.eol.convert_stale";
pub(crate) const MSG_EXTERNAL_CHECK_FAILED: &str = "msg.external.check_failed";
pub(crate) const MSG_FINDER_DANGLING_LINK: &str = "msg.finder.dangling_link";
pub(crate) const MSG_FINDER_MATCH_FAILED: &str = "msg.finder.match_failed";
pub(crate) const MSG_FINDER_NOT_FOUND: &str = "msg.finder.not_found";
pub(crate) const MSG_LEFTOVER_FAILED: &str = "msg.leftover.failed";
pub(crate) const MSG_LEFTOVER_TMP_OPENED: &str = "msg.leftover.tmp_opened";
pub(crate) const MSG_OPEN_BUSY: &str = "msg.open.busy";
pub(crate) const MSG_OPEN_CHANGED_DURING_LOAD: &str = "msg.open.changed_during_load";
pub(crate) const MSG_OPEN_FAILED: &str = "msg.open.failed";
pub(crate) const MSG_OPEN_INTERRUPTED_NEW: &str = "msg.open.interrupted_new";
pub(crate) const MSG_OPEN_INTERRUPTED_NEW_EMPTY: &str = "msg.open.interrupted_new_empty";
pub(crate) const MSG_OPEN_INTERRUPTED_SAVE: &str = "msg.open.interrupted_save";
pub(crate) const MSG_OPEN_INTERRUPTED_SAVE_INCOMPLETE: &str =
    "msg.open.interrupted_save_incomplete";
pub(crate) const MSG_OPEN_INTERRUPTED_SAVE_NO_BACKUP: &str = "msg.open.interrupted_save_no_backup";
pub(crate) const MSG_OPEN_NOT_A_FILE: &str = "msg.open.not_a_file";
pub(crate) const MSG_OPEN_OUT_OF_MEMORY: &str = "msg.open.out_of_memory";
pub(crate) const MSG_OPEN_PARENT_MISSING: &str = "msg.open.parent_missing";
pub(crate) const MSG_OPEN_PARTIAL_UNAVAILABLE: &str = "msg.open.partial_unavailable";
pub(crate) const MSG_OPEN_PERMISSION_DENIED: &str = "msg.open.permission_denied";
pub(crate) const MSG_OPEN_RESERVED_NAME: &str = "msg.open.reserved_name";
pub(crate) const MSG_RECOVERY_FOUND: &str = "msg.recovery.found";
pub(crate) const MSG_RECOVERY_FOUND_RESCUE: &str = "msg.recovery.found_rescue";
pub(crate) const MSG_RELOAD_MISSING: &str = "msg.reload.missing";
pub(crate) const MSG_SAVE_ABORTED_SUSPECT: &str = "msg.save.aborted_suspect";
pub(crate) const MSG_SAVE_ABORTED_SUSPECT_BACKUP: &str = "msg.save.aborted_suspect_backup";
pub(crate) const MSG_SAVE_ATTRIBUTES_NOT_COPIED: &str = "msg.save.attributes_not_copied";
pub(crate) const MSG_SAVE_BACKUP_NOT_REMOVED: &str = "msg.save.backup_not_removed";
pub(crate) const MSG_SAVE_BUSY: &str = "msg.save.busy";
pub(crate) const MSG_SAVE_CHANGED_AFTER_SAVE: &str = "msg.save.changed_after_save";
pub(crate) const MSG_SAVE_CHECK_FAILED: &str = "msg.save.check_failed";
pub(crate) const MSG_SAVE_DANGLING_LINK: &str = "msg.save.dangling_link";
pub(crate) const MSG_SAVE_DISK_FULL: &str = "msg.save.disk_full";
pub(crate) const MSG_SAVE_DISK_FULL_SUSPECT: &str = "msg.save.disk_full_suspect";
pub(crate) const MSG_SAVE_EMPTY_FILE_LEFT: &str = "msg.save.empty_file_left";
pub(crate) const MSG_SAVE_EMPTY_FILE_LEFT_IN_USE: &str = "msg.save.empty_file_left_in_use";
pub(crate) const MSG_SAVE_ENCODING_UNSUPPORTED_ISO2022: &str =
    "msg.save.encoding_unsupported_iso2022";
pub(crate) const MSG_SAVE_FAILED: &str = "msg.save.failed";
pub(crate) const MSG_SAVE_FSYNC_FAILED: &str = "msg.save.fsync_failed";
pub(crate) const MSG_SAVE_IN_PLACE_FAILED: &str = "msg.save.in_place_failed";
pub(crate) const MSG_SAVE_IN_PLACE_FAILED_NO_BACKUP: &str = "msg.save.in_place_failed_no_backup";
pub(crate) const MSG_SAVE_INFLIGHT_FLAG_NOT_WRITTEN: &str = "msg.save.inflight_flag_not_written";
pub(crate) const MSG_SAVE_INVALID_PATH: &str = "msg.save.invalid_path";
pub(crate) const MSG_SAVE_MOVED_TO_BACKUP: &str = "msg.save.moved_to_backup";
pub(crate) const MSG_SAVE_NEW_FILE_UNSUPPORTED: &str = "msg.save.new_file_unsupported";
pub(crate) const MSG_SAVE_PARENT_MISSING: &str = "msg.save.parent_missing";
pub(crate) const MSG_SAVE_PERMISSION_DENIED: &str = "msg.save.permission_denied";
pub(crate) const MSG_SAVE_PERMISSION_NARROWED: &str = "msg.save.permission_narrowed";
pub(crate) const MSG_SAVE_READ_ONLY_FS: &str = "msg.save.read_only_fs";
pub(crate) const MSG_SAVE_RECOVERY_FAILED: &str = "msg.save.recovery_failed";
pub(crate) const MSG_SAVE_RECOVERY_FAILED_REOPENED: &str = "msg.save.recovery_failed_reopened";
pub(crate) const MSG_SAVE_TMP_NOT_REMOVED: &str = "msg.save.tmp_not_removed";
pub(crate) const MSG_SAVE_VERIFY_FAILED: &str = "msg.save.verify_failed";
pub(crate) const MSG_SAVE_VERIFY_FAILED_SUSPECT: &str = "msg.save.verify_failed_suspect";
pub(crate) const MSG_SAVE_AS_NOT_A_FILE: &str = "msg.save_as.not_a_file";
pub(crate) const MSG_SAVE_AS_NOW_OPEN_IN_OTHER: &str = "msg.save_as.now_open_in_other";
pub(crate) const MSG_SAVE_AS_OPEN_IN_OTHER: &str = "msg.save_as.open_in_other";
pub(crate) const MSG_SAVE_AS_SAME_FILE_READ_ONLY: &str = "msg.save_as.same_file_read_only";
pub(crate) const MSG_SAVE_AS_TARGET_READ_ONLY: &str = "msg.save_as.target_read_only";
pub(crate) const MSG_SEARCH_INVALID_REGEX_TEXT: &str = "msg.search.invalid_regex.text";
pub(crate) const MSG_SEARCH_MULTILINE_TOO_LARGE: &str = "msg.search.multiline_too_large";
pub(crate) const MSG_SEARCH_MULTILINE_TOO_LARGE_TEXT: &str = "msg.search.multiline_too_large.text";
pub(crate) const MSG_SEARCH_PATTERN_TOO_HEAVY: &str = "msg.search.pattern_too_heavy";
pub(crate) const MSG_SEARCH_PATTERN_TOO_HEAVY_TEXT: &str = "msg.search.pattern_too_heavy.text";
pub(crate) const MSG_SEARCH_REPLACE_INVALID_REGEX: &str = "msg.search.replace_invalid_regex";
pub(crate) const MSG_SEARCH_REPLACE_STALE: &str = "msg.search.replace_stale";
pub(crate) const MSG_STDIN_FAILED: &str = "msg.stdin.failed";
pub(crate) const MSG_STDIN_OUT_OF_MEMORY: &str = "msg.stdin.out_of_memory";
pub(crate) const MSG_STDIN_READ_FAILED: &str = "msg.stdin.read_failed";
pub(crate) const MSG_STDIN_TRUNCATED: &str = "msg.stdin.truncated";
pub(crate) const MSG_STDIN_UNREADABLE: &str = "msg.stdin.unreadable";
pub(crate) const MSG_STDIN_UNSAVEABLE: &str = "msg.stdin.unsaveable";
pub(crate) const MSG_STDIN_UNSAVEABLE_COPY: &str = "msg.stdin.unsaveable_copy";
pub(crate) const MSG_SWAP_CHANGED_SINCE_OFFER: &str = "msg.swap.changed_since_offer";
pub(crate) const MSG_SWAP_FOUND: &str = "msg.swap.found";
pub(crate) const MSG_SWAP_OTHER_INSTANCE: &str = "msg.swap.other_instance";
pub(crate) const MSG_SWAP_READ_FAILED: &str = "msg.swap.read_failed";
pub(crate) const MSG_SWAP_REMOVE_FAILED: &str = "msg.swap.remove_failed";
pub(crate) const MSG_SWAP_TOO_LARGE: &str = "msg.swap.too_large";
pub(crate) const MSG_SWAP_UNREADABLE: &str = "msg.swap.unreadable";
pub(crate) const MSG_WORKSPACE_NOT_REREAD: &str = "msg.workspace.not_reread";
pub(crate) const MSG_WORKSPACE_ROOT_INVALID: &str = "msg.workspace.root_invalid";
pub(crate) const MSG_WORKSPACE_SCAN_FAILED: &str = "msg.workspace.scan_failed";
pub(crate) const MSG_WORKSPACE_SEARCH_FAILED: &str = "msg.workspace.search_failed";
pub(crate) const STATUS_BOX_LONG: &str = "status.box.long";
pub(crate) const STATUS_BOX_SHORT: &str = "status.box.short";
pub(crate) const STATUS_BOX_MODE_LONG: &str = "status.box_mode.long";
pub(crate) const STATUS_BOX_MODE_SHORT: &str = "status.box_mode.short";
pub(crate) const STATUS_CURSORS_LONG: &str = "status.cursors.long";
pub(crate) const STATUS_CURSORS_SHORT: &str = "status.cursors.short";
pub(crate) const STATUS_DEGRADED_LONG_LINE_LONG: &str = "status.degraded.long_line.long";
pub(crate) const STATUS_DEGRADED_LONG_LINE_SHORT: &str = "status.degraded.long_line.short";
pub(crate) const STATUS_DEGRADED_PANES_LONG: &str = "status.degraded.panes.long";
pub(crate) const STATUS_DEGRADED_PANES_SHORT: &str = "status.degraded.panes.short";
pub(crate) const STATUS_ENCODING_BOM: &str = "status.encoding.bom";
pub(crate) const STATUS_EOL_MIXED: &str = "status.eol_mixed";
pub(crate) const STATUS_EXTERNAL_CHANGE_LONG: &str = "status.external_change.long";
pub(crate) const STATUS_EXTERNAL_CHANGE_SHORT: &str = "status.external_change.short";
pub(crate) const STATUS_LOADING_LONG: &str = "status.loading.long";
pub(crate) const STATUS_LOADING_SHORT: &str = "status.loading.short";
pub(crate) const STATUS_LOADING_BYTES_LONG: &str = "status.loading_bytes.long";
pub(crate) const STATUS_LOADING_BYTES_SHORT: &str = "status.loading_bytes.short";
pub(crate) const STATUS_PARTIAL_LONG: &str = "status.partial.long";
pub(crate) const STATUS_PARTIAL_SHORT: &str = "status.partial.short";
pub(crate) const STATUS_POSITION_LONG: &str = "status.position.long";
pub(crate) const STATUS_POSITION_SHORT: &str = "status.position.short";
pub(crate) const STATUS_READ_ONLY_LONG: &str = "status.read_only.long";
pub(crate) const STATUS_READ_ONLY_SHORT: &str = "status.read_only.short";
pub(crate) const STATUS_SAVING_LONG: &str = "status.saving.long";
pub(crate) const STATUS_SAVING_SHORT: &str = "status.saving.short";
pub(crate) const STATUS_SELECTION: &str = "status.selection";
pub(crate) const STATUS_UNTITLED: &str = "status.untitled";
pub(crate) const UI_BUFFER_LIST_NO_MATCH: &str = "ui.buffer_list.no_match";
pub(crate) const UI_BUFFER_LIST_PLACEHOLDER: &str = "ui.buffer_list.placeholder";
pub(crate) const UI_BUFFER_LIST_TITLE: &str = "ui.buffer_list.title";
pub(crate) const UI_CONFIG_DIAGNOSTICS_ITEM: &str = "ui.config_diagnostics.item";
pub(crate) const UI_CONFIG_DIAGNOSTICS_ITEM_NO_HINT: &str = "ui.config_diagnostics.item_no_hint";
pub(crate) const UI_CONFIG_DIAGNOSTICS_NO_MATCH: &str = "ui.config_diagnostics.no_match";
pub(crate) const UI_CONFIG_DIAGNOSTICS_PLACEHOLDER: &str = "ui.config_diagnostics.placeholder";
pub(crate) const UI_CONFIG_DIAGNOSTICS_TITLE: &str = "ui.config_diagnostics.title";
pub(crate) const UI_CONFIG_ORIGIN_CLI: &str = "ui.config_origin.cli";
pub(crate) const UI_CONFIG_ORIGIN_CONDITION: &str = "ui.config_origin.condition";
pub(crate) const UI_CONFIG_ORIGIN_DEFAULT: &str = "ui.config_origin.default";
pub(crate) const UI_CONFIG_ORIGIN_EDITORCONFIG: &str = "ui.config_origin.editorconfig";
pub(crate) const UI_CONFIG_ORIGIN_LANGUAGE_BUILTIN: &str = "ui.config_origin.language_builtin";
pub(crate) const UI_CONFIG_ORIGIN_LANGUAGE_FILE: &str = "ui.config_origin.language_file";
pub(crate) const UI_CONFIG_ORIGIN_USER: &str = "ui.config_origin.user";
pub(crate) const UI_CONFIG_ORIGIN_WORKSPACE: &str = "ui.config_origin.workspace";
pub(crate) const UI_CONFIG_ORIGIN_LANGUAGE_WORKSPACE: &str = "ui.config_origin.language_workspace";
pub(crate) const UI_CONFIG_SHOW_ITEM: &str = "ui.config_show.item";
pub(crate) const UI_CONFIG_SHOW_NO_MATCH: &str = "ui.config_show.no_match";
pub(crate) const UI_CONFIG_SHOW_PLACEHOLDER: &str = "ui.config_show.placeholder";
pub(crate) const UI_CONFIG_SHOW_TITLE: &str = "ui.config_show.title";
pub(crate) const UI_LANG_SET_AUTO: &str = "ui.lang_set.auto";
pub(crate) const UI_LANG_SET_CURRENT: &str = "ui.lang_set.current";
pub(crate) const UI_LANG_SET_TITLE: &str = "ui.lang_set.title";
pub(crate) const UI_CONFIRM_CANCEL: &str = "ui.confirm.cancel";
pub(crate) const UI_CONFIRM_NAV_HINT: &str = "ui.confirm.nav_hint";
pub(crate) const UI_CONFIRM_QUIT_SAVING_OTHERS: &str = "ui.confirm.quit_saving.others";
pub(crate) const UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_COPY: &str =
    "ui.confirm.read_only.invalid_bytes.detail_copy";
pub(crate) const UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_DELETE: &str =
    "ui.confirm.read_only.invalid_bytes.detail_delete";
pub(crate) const UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_MERGE: &str =
    "ui.confirm.read_only.invalid_bytes.detail_merge";
pub(crate) const UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_RESTORE: &str =
    "ui.confirm.read_only.invalid_bytes.detail_restore";
pub(crate) const UI_CONFIRM_LEFTOVER_TMP_ONLY_COPY: &str = "ui.confirm.leftover_tmp.only_copy";
pub(crate) const UI_CONFIRM_SAVE_ESCAPE_MERGE_ITEM: &str = "ui.confirm.save.escape_merge.item";
pub(crate) const UI_CONFIRM_SAVE_ESCAPE_MERGE_MORE: &str = "ui.confirm.save.escape_merge.more";
pub(crate) const UI_CONFIRM_SAVE_UNMAPPABLE_REPLACE_ITEM: &str =
    "ui.confirm.save.unmappable_replace.item";
pub(crate) const UI_CONFIRM_SAVE_UNMAPPABLE_REPLACE_MORE: &str =
    "ui.confirm.save.unmappable_replace.more";
pub(crate) const UI_CONFIRM_SAVE_OVERWRITE_LINK: &str = "ui.confirm.save.overwrite.link";
pub(crate) const UI_CONFIRM_SAVE_ALL_FAILED_NEEDS_CONFIRM: &str =
    "ui.confirm.save_all_failed.needs_confirm";
pub(crate) const UI_CONFIRM_SWAP_RECOVERY_CHANGED: &str = "ui.confirm.swap_recovery.changed";
pub(crate) const UI_CONFIRM_SWAP_RECOVERY_SENSITIVE: &str = "ui.confirm.swap_recovery.sensitive";
pub(crate) const UI_CONFIRM_UNSAVED_PARTIAL_SUFFIX: &str = "ui.confirm.unsaved.partial_suffix";
pub(crate) const UI_HELP_FOOTER: &str = "ui.help.footer";
pub(crate) const UI_HELP_INTRO_PALETTE: &str = "ui.help.intro.palette";
pub(crate) const UI_HELP_INTRO_QUIT: &str = "ui.help.intro.quit";
pub(crate) const UI_HELP_INTRO_SAVE: &str = "ui.help.intro.save";
pub(crate) const UI_HELP_KEYS_DISABLED: &str = "ui.help.keys.disabled";
pub(crate) const UI_HELP_KEYS_NOTE: &str = "ui.help.keys.note";
pub(crate) const UI_HELP_KEYS_UNREACHABLE: &str = "ui.help.keys.unreachable";
pub(crate) const UI_HELP_SECTION_COMMANDS: &str = "ui.help.section.commands";
pub(crate) const UI_HELP_SECTION_INTRO: &str = "ui.help.section.intro";
pub(crate) const UI_HELP_SECTION_KEYS: &str = "ui.help.section.keys";
pub(crate) const UI_HELP_SECTION_SEARCH: &str = "ui.help.section.search";
pub(crate) const UI_HELP_SECTION_TERMINAL: &str = "ui.help.section.terminal";
pub(crate) const UI_HELP_SEARCH_ANCHORS: &str = "ui.help.search.anchors";
pub(crate) const UI_HELP_SEARCH_CLASS_NEWLINE: &str = "ui.help.search.class_newline";
pub(crate) const UI_HELP_SEARCH_COMPAT_EXCLUDE: &str = "ui.help.search.compat_exclude";
pub(crate) const UI_HELP_SEARCH_COMPAT_INTRO: &str = "ui.help.search.compat_intro";
pub(crate) const UI_HELP_SEARCH_COMPAT_MARK: &str = "ui.help.search.compat_mark";
pub(crate) const UI_HELP_SEARCH_COMPAT_MATCH: &str = "ui.help.search.compat_match";
pub(crate) const UI_HELP_SEARCH_COMPAT_OFF: &str = "ui.help.search.compat_off";
pub(crate) const UI_HELP_SEARCH_COMPAT_PAIRS: &str = "ui.help.search.compat_pairs";
pub(crate) const UI_HELP_SEARCH_COMPAT_REGEX: &str = "ui.help.search.compat_regex";
pub(crate) const UI_HELP_SEARCH_COMPAT_REPLACE: &str = "ui.help.search.compat_replace";
pub(crate) const UI_HELP_SEARCH_COMPAT_YEN_KEY: &str = "ui.help.search.compat_yen_key";
pub(crate) const UI_HELP_SEARCH_DOT_ALL: &str = "ui.help.search.dot_all";
pub(crate) const UI_HELP_SEARCH_INTRO: &str = "ui.help.search.intro";
pub(crate) const UI_HELP_SEARCH_LIMIT: &str = "ui.help.search.limit";
pub(crate) const UI_HELP_SEARCH_NEWLINE: &str = "ui.help.search.newline";
pub(crate) const UI_HELP_SEARCH_NEWLINE_RUN: &str = "ui.help.search.newline_run";
pub(crate) const UI_HELP_SEARCH_OTHER_TOOLS: &str = "ui.help.search.other_tools";
pub(crate) const UI_HELP_SEARCH_SINGLE_LINE: &str = "ui.help.search.single_line";
pub(crate) const UI_HELP_SEARCH_SUGAR: &str = "ui.help.search.sugar";
pub(crate) const UI_HELP_TERMINAL_ALT: &str = "ui.help.terminal.alt";
pub(crate) const UI_HELP_TERMINAL_AUTO_PAIRS_PASTE: &str = "ui.help.terminal.auto_pairs_paste";
pub(crate) const UI_HELP_TERMINAL_CHORD: &str = "ui.help.terminal.chord";
pub(crate) const UI_HELP_TERMINAL_CTRL_SHIFT_L: &str = "ui.help.terminal.ctrl_shift_l";
pub(crate) const UI_HELP_TERMINAL_IME: &str = "ui.help.terminal.ime";
pub(crate) const UI_HELP_TERMINAL_MULTI_CURSOR_PASTE: &str = "ui.help.terminal.multi_cursor_paste";
pub(crate) const UI_HELP_TERMINAL_README: &str = "ui.help.terminal.readme";
pub(crate) const UI_HELP_TERMINAL_REDRAW: &str = "ui.help.terminal.redraw";
pub(crate) const UI_HELP_TERMINAL_STDIN_KEYS: &str = "ui.help.terminal.stdin_keys";
pub(crate) const UI_HELP_TERMINAL_STDIN_POWERSHELL: &str = "ui.help.terminal.stdin_powershell";
pub(crate) const UI_HELP_TERMINAL_STDIN_REDRAW: &str = "ui.help.terminal.stdin_redraw";
pub(crate) const UI_HELP_TERMINAL_STDIN_WRITER: &str = "ui.help.terminal.stdin_writer";
pub(crate) const UI_FINDER_FOOTER_INCOMPLETE: &str = "ui.finder.footer_incomplete";
pub(crate) const UI_FINDER_FOOTER_NO_ROOT: &str = "ui.finder.footer_no_root";
pub(crate) const UI_FINDER_FOOTER_SCANNING: &str = "ui.finder.footer_scanning";
pub(crate) const UI_FINDER_FOOTER_TRUNCATED: &str = "ui.finder.footer_truncated";
pub(crate) const UI_FINDER_FOOTER_WAITING: &str = "ui.finder.footer_waiting";
pub(crate) const UI_FINDER_NO_MATCH: &str = "ui.finder.no_match";
pub(crate) const UI_FINDER_PLACEHOLDER: &str = "ui.finder.placeholder";
pub(crate) const UI_FINDER_TITLE: &str = "ui.finder.title";
pub(crate) const UI_FINDER_UNREADABLE_SUFFIX: &str = "ui.finder.unreadable_suffix";
pub(crate) const UI_HELP_TITLE: &str = "ui.help.title";
pub(crate) const UI_HISTORY_EMPTY: &str = "ui.history.empty";
pub(crate) const UI_HISTORY_FOOTER: &str = "ui.history.footer";
pub(crate) const UI_HISTORY_LEVEL_ERROR: &str = "ui.history.level.error";
pub(crate) const UI_HISTORY_LEVEL_INFO: &str = "ui.history.level.info";
pub(crate) const UI_HISTORY_LEVEL_WARN: &str = "ui.history.level.warn";
pub(crate) const UI_HISTORY_TITLE: &str = "ui.history.title";
pub(crate) const UI_LOAD_STATE_LOADING: &str = "ui.load_state.loading";
pub(crate) const UI_PALETTE_ARG_ENCODING: &str = "ui.palette.arg.encoding";
pub(crate) const UI_PALETTE_ARG_EOL: &str = "ui.palette.arg.eol";
pub(crate) const UI_PALETTE_ARG_TITLE: &str = "ui.palette.arg_title";
pub(crate) const UI_PALETTE_DISABLED: &str = "ui.palette.disabled";
pub(crate) const UI_PALETTE_FOOTER: &str = "ui.palette.footer";
pub(crate) const UI_PALETTE_NO_MATCH: &str = "ui.palette.no_match";
pub(crate) const UI_PALETTE_PLACEHOLDER: &str = "ui.palette.placeholder";
pub(crate) const UI_PALETTE_TITLE: &str = "ui.palette.title";
pub(crate) const UI_PROMPT_SAVE_AS_PARTIAL: &str = "ui.prompt.save_as.partial";
pub(crate) const UI_READ_ONLY_REASON_BINARY: &str = "ui.read_only_reason.binary";
pub(crate) const UI_READ_ONLY_REASON_FILE_ATTRIBUTE: &str = "ui.read_only_reason.file_attribute";
pub(crate) const UI_READ_ONLY_REASON_INVALID_BYTES: &str = "ui.read_only_reason.invalid_bytes";
pub(crate) const UI_READ_ONLY_REASON_INVALID_BYTES_COLLISION: &str =
    "ui.read_only_reason.invalid_bytes_collision";
pub(crate) const UI_READ_ONLY_REASON_LARGE_FILE_VIEWER: &str =
    "ui.read_only_reason.large_file_viewer";
pub(crate) const UI_READ_ONLY_REASON_LOAD_INCOMPLETE: &str = "ui.read_only_reason.load_incomplete";
pub(crate) const UI_READ_ONLY_REASON_NO_WRITE_PERMISSION: &str =
    "ui.read_only_reason.no_write_permission";
pub(crate) const UI_READ_ONLY_REASON_STATEFUL: &str =
    "ui.read_only_reason.stateful_encoding_with_invalid_bytes";
pub(crate) const UI_READ_ONLY_REASON_USER_REQUESTED: &str = "ui.read_only_reason.user_requested";
pub(crate) const UI_SEARCH_COUNT_APPROX: &str = "ui.search.count.approx";
pub(crate) const UI_SEARCH_COUNT_AT_LEAST: &str = "ui.search.count.at_least";
pub(crate) const UI_SEARCH_COUNT_COMPAT_MATCH_SUFFIX: &str = "ui.search.count.compat_match_suffix";
pub(crate) const UI_SEARCH_COUNT_COMPAT_SUFFIX: &str = "ui.search.count.compat_suffix";
pub(crate) const UI_SEARCH_COUNT_EXACT: &str = "ui.search.count.exact";
pub(crate) const UI_SEARCH_COUNT_NO_MATCH: &str = "ui.search.count.no_match";
pub(crate) const UI_SEARCH_COUNT_RUNNING: &str = "ui.search.count.running";
pub(crate) const UI_SEARCH_LABEL: &str = "ui.search.label";
pub(crate) const UI_SEARCH_REPLACE_ALL_BUTTON: &str = "ui.search.replace_all_button";
pub(crate) const UI_SEARCH_REPLACE_LABEL: &str = "ui.search.replace_label";
pub(crate) const UI_TOO_SMALL: &str = "ui.too_small";
pub(crate) const UI_WORKSPACE_SEARCH_FOOTER_DONE: &str = "ui.workspace_search.footer_done";
pub(crate) const UI_WORKSPACE_SEARCH_FOOTER_FAILED: &str = "ui.workspace_search.footer_failed";
pub(crate) const UI_WORKSPACE_SEARCH_FOOTER_RUNNING: &str = "ui.workspace_search.footer_running";
pub(crate) const UI_WORKSPACE_SEARCH_FOOTER_TRUNCATED: &str =
    "ui.workspace_search.footer_truncated";
pub(crate) const UI_WORKSPACE_SEARCH_ITEM: &str = "ui.workspace_search.item";
pub(crate) const UI_WORKSPACE_SEARCH_NO_MATCH: &str = "ui.workspace_search.no_match";
pub(crate) const UI_WORKSPACE_SEARCH_PLACEHOLDER: &str = "ui.workspace_search.placeholder";
pub(crate) const UI_WORKSPACE_SEARCH_SKIPPED_SUFFIX: &str = "ui.workspace_search.skipped_suffix";
pub(crate) const UI_WORKSPACE_SEARCH_TITLE: &str = "ui.workspace_search.title";

// ファイル監視 (v0.5 の M33 の段 8。03 §9.5.1、04 §15.2)
pub(crate) const INFO_EXTERNAL_CHANGED: &str = "info.external.changed";
pub(crate) const INFO_EXTERNAL_CHANGED_MANY: &str = "info.external.changed_many";
pub(crate) const INFO_EXTERNAL_DELETED: &str = "info.external.deleted";
pub(crate) const INFO_EXTERNAL_RELOADED: &str = "info.external.reloaded";
pub(crate) const INFO_WATCH_UNAVAILABLE: &str = "info.watch.unavailable";
pub(crate) const STATUS_EXTERNAL_DELETED_LONG: &str = "status.external_deleted.long";
pub(crate) const STATUS_EXTERNAL_DELETED_SHORT: &str = "status.external_deleted.short";
pub(crate) const UI_BUFFER_LIST_EXTERNAL_CHANGED: &str = "ui.buffer_list.external_changed";
pub(crate) const UI_BUFFER_LIST_EXTERNAL_DELETED: &str = "ui.buffer_list.external_deleted";
pub(crate) const UI_WATCH_REASON_DENIED: &str = "ui.watch.reason.denied";
pub(crate) const UI_WATCH_REASON_LIMIT: &str = "ui.watch.reason.limit";
pub(crate) const UI_WATCH_REASON_NETWORK: &str = "ui.watch.reason.network";
pub(crate) const UI_WATCH_REASON_NOT_FOUND: &str = "ui.watch.reason.not_found";
pub(crate) const UI_WATCH_REASON_FAILED: &str = "ui.watch.reason.failed";
pub(crate) const UI_WATCH_REASON_UNSUPPORTED_FS: &str = "ui.watch.reason.unsupported_fs";
// テキスト変換 (v0.5 の M34、03 §15.8・04 §8.16)
pub(crate) const INFO_TRANSFORM_SORT_SKIPPED_CR_LF: &str = "info.transform.sort_skipped_cr_lf";
pub(crate) const INFO_TRANSFORM_UNCHANGED: &str = "info.transform.unchanged";
pub(crate) const MSG_TRANSFORM_FAILED: &str = "msg.transform.failed";
pub(crate) const MSG_TRANSFORM_STALE: &str = "msg.transform.stale";
pub(crate) const MSG_TRANSFORM_TARGET_GONE: &str = "msg.transform.target_gone";
pub(crate) const STATUS_TRANSFORMING_LONG: &str = "status.transforming.long";
pub(crate) const STATUS_TRANSFORMING_SHORT: &str = "status.transforming.short";
// 保存時の変換 (v0.5 の M34 の段 3、03 §9.3.1・04 §8.16)
pub(crate) const INFO_SAVE_SUFFIX_TRANSFORMED: &str = "info.save.suffix.transformed";
pub(crate) const INFO_SAVE_TRANSFORMED_TRIMMED: &str = "info.save.transformed.trimmed";
pub(crate) const INFO_SAVE_TRANSFORMED_FINAL_NEWLINE: &str = "info.save.transformed.final_newline";
pub(crate) const INFO_SAVE_SUFFIX_TRANSFORM_SKIPPED_LARGE: &str =
    "info.save.suffix.transform_skipped_large";
pub(crate) const INFO_SAVE_SUFFIX_TRANSFORM_KEPT: &str = "info.save.suffix.transform_kept";
pub(crate) const INFO_SAVE_SUFFIX_TRANSFORM_REMAINS: &str = "info.save.suffix.transform_remains";
pub(crate) const INFO_SAVE_SUFFIX_TRANSFORM_REVERTED: &str = "info.save.suffix.transform_reverted";
// 元のファイルが無傷と言えない失敗の付記 (03 §9.7、Issue #732)
pub(crate) const INFO_SAVE_SUFFIX_TARGET_SUSPECT: &str = "info.save.suffix.target_suspect";
pub(crate) const INFO_SAVE_SUFFIX_TARGET_SUSPECT_BACKUP: &str =
    "info.save.suffix.target_suspect_backup";
pub(crate) const INFO_SAVE_SUFFIX_TMP_MAY_REMAIN: &str = "info.save.suffix.tmp_may_remain";
pub(crate) const INFO_SAVE_TRANSFORMED_SEPARATOR: &str = "info.save.transformed.separator";
pub(crate) const INFO_SAVE_ALL_SUFFIX_TRANSFORMED: &str = "info.save_all.suffix.transformed";

/// すべての定数 (キーの順。試験に使う)。
#[cfg(test)]
const ALL: &[&str] = &[
    UI_CONFIG_ORIGIN_EDITORCONFIG,
    UI_CONFIG_ORIGIN_WORKSPACE,
    UI_CONFIG_ORIGIN_LANGUAGE_WORKSPACE,
    HINT_UI_CANCEL,
    INFO_APP_RELEASE_SUMMARY,
    INFO_APP_UPDATED,
    INFO_BRACKET_NO_MATCH,
    INFO_BRACKET_NONE,
    INFO_BRACKET_TOO_FAR,
    INFO_COMMENT_NO_LINES,
    INFO_COMMENT_UNSUPPORTED,
    INFO_CONFIG_DIAGNOSTIC_NO_FILE,
    INFO_CONFIG_LOCALE_RESTART,
    INFO_CONFIG_NO_DIAGNOSTICS,
    INFO_CONFIG_RELOAD_RESTART,
    INFO_CONFIG_RELOAD_UNCHANGED,
    INFO_CONFIG_RELOADED,
    INFO_CONFIG_UNSUPPORTED,
    INFO_CURSOR_LIMIT,
    INFO_LANG_CHANGED,
    INFO_EOL_CONVERTED,
    INFO_EOL_UNCHANGED,
    INFO_EXTERNAL_UNCHANGED,
    INFO_GOTO_LINE_CLAMPED,
    INFO_HINT_BAR_HIDDEN,
    INFO_HINT_BAR_SHOWN,
    INFO_HISTORY_COPIED,
    INFO_JUMP_NO_BACK,
    INFO_JUMP_NO_FORWARD,
    INFO_LEFTOVER_DELETED,
    INFO_LEFTOVER_RESTORED,
    INFO_MOUSE_DISABLED,
    INFO_MOUSE_ENABLED,
    INFO_OPEN_ALREADY_OPEN,
    INFO_OPEN_CANCELLED,
    INFO_OPEN_GUESS_UNSUPPORTED,
    INFO_OPEN_LONG_LINE,
    INFO_OPEN_NEW_FILE,
    INFO_OPEN_PARTIAL_END,
    INFO_OPEN_PRESERVE_OFF,
    INFO_OPEN_PRESERVE_PARTIAL,
    INFO_OPEN_REDETECTED,
    INFO_OPEN_SAME_FILE,
    INFO_PANE_COLLAPSED,
    INFO_PANE_NO_ROOM,
    INFO_PANE_SINGLE_PANE,
    INFO_PASTE_AS_BYTES,
    INFO_PASTE_DISCARDED,
    INFO_PASTE_ESCAPE_AS_TEXT,
    INFO_PASTE_FIRST_LINE_ONLY,
    INFO_PASTE_MULTI_TOO_LARGE,
    INFO_PASTE_NOTATION_AS_TEXT,
    INFO_PASTE_PUA_AS_TEXT,
    INFO_PASTE_SEARCH_NOTATION,
    INFO_PROMPT_TARGET_CLOSED,
    INFO_READ_ONLY_RELEASED,
    INFO_READ_ONLY_RELEASED_INVALID_BYTES,
    INFO_READ_ONLY_SET,
    INFO_RELOAD_BUSY,
    INFO_RELOAD_DONE,
    INFO_RELOAD_DONE_READ_ONLY,
    INFO_REOPEN_HISTORY_CLEARED,
    INFO_SAVE_ABORTED,
    INFO_SAVE_DONE,
    INFO_SAVE_ESCAPE_MERGE_CANCELLED,
    INFO_SAVE_ESCAPE_MERGED,
    INFO_SAVE_IN_PLACE,
    INFO_SAVE_IN_PROGRESS,
    INFO_SAVE_PARTIAL_SAVED,
    INFO_SAVE_TO_RECOVERY,
    INFO_SAVE_UNCHANGED,
    INFO_SAVE_ALL_DONE,
    INFO_SAVE_ALL_DONE_SKIPPED,
    INFO_SAVE_ALL_NONE,
    INFO_SELECT_NO_MORE_MATCHES,
    INFO_SELECT_NO_WORD,
    INFO_SELECT_QUERY_TOO_LONG,
    INFO_SELECT_TOO_MANY_MATCHES,
    INFO_SEARCH_NO_SELECTION,
    INFO_SEARCH_REPLACE_EMPTY_QUERY,
    INFO_SEARCH_REPLACE_NO_MATCH,
    INFO_SEARCH_REPLACED,
    INFO_SEARCH_REPLACED_FOLDED,
    INFO_SEARCH_REPLACED_FOLDED_LINES_ADDED,
    INFO_SEARCH_REPLACED_FOLDED_LINES_REMOVED,
    INFO_SEARCH_REPLACED_LINES_ADDED,
    INFO_SEARCH_REPLACED_LINES_REMOVED,
    INFO_SEARCH_WRAPPED_BACKWARD,
    INFO_SEARCH_WRAPPED_FORWARD,
    INFO_STDIN_STOPPED,
    INFO_STDIN_TERMINAL,
    INFO_SWAP_APPLIED_READ_ONLY,
    INFO_SWAP_DISCARDED,
    INFO_SWAP_ENCODING_MISMATCH,
    INFO_SWAP_RECOVERED,
    INFO_UNDO_HISTORY_TRIMMED,
    MSG_CLI_DIRECTORY_IGNORED,
    MSG_CLIPBOARD_FALLBACK,
    MSG_CONFIG_PROBLEM,
    MSG_CONFIG_PROBLEMS,
    MSG_CONFIG_RELOAD_KEPT,
    MSG_EDIT_READ_ONLY,
    MSG_EDIT_READ_ONLY_BINARY,
    MSG_EDIT_READ_ONLY_INVALID_BYTES,
    MSG_EDIT_READ_ONLY_LOADING,
    MSG_EDIT_READ_ONLY_PUA_COLLISION,
    MSG_EDIT_READ_ONLY_STATEFUL,
    MSG_EOL_CONVERT_STALE,
    MSG_EXTERNAL_CHECK_FAILED,
    MSG_FINDER_DANGLING_LINK,
    MSG_FINDER_MATCH_FAILED,
    MSG_FINDER_NOT_FOUND,
    MSG_LEFTOVER_FAILED,
    MSG_LEFTOVER_TMP_OPENED,
    MSG_OPEN_BUSY,
    MSG_OPEN_CHANGED_DURING_LOAD,
    MSG_OPEN_FAILED,
    MSG_OPEN_INTERRUPTED_NEW,
    MSG_OPEN_INTERRUPTED_NEW_EMPTY,
    MSG_OPEN_INTERRUPTED_SAVE,
    MSG_OPEN_INTERRUPTED_SAVE_INCOMPLETE,
    MSG_OPEN_INTERRUPTED_SAVE_NO_BACKUP,
    MSG_OPEN_NOT_A_FILE,
    MSG_OPEN_OUT_OF_MEMORY,
    MSG_OPEN_PARENT_MISSING,
    MSG_OPEN_PARTIAL_UNAVAILABLE,
    MSG_OPEN_PERMISSION_DENIED,
    MSG_OPEN_RESERVED_NAME,
    MSG_RECOVERY_FOUND,
    MSG_RECOVERY_FOUND_RESCUE,
    MSG_RELOAD_MISSING,
    MSG_SAVE_ABORTED_SUSPECT,
    MSG_SAVE_ABORTED_SUSPECT_BACKUP,
    MSG_SAVE_ATTRIBUTES_NOT_COPIED,
    MSG_SAVE_BACKUP_NOT_REMOVED,
    MSG_SAVE_BUSY,
    MSG_SAVE_CHANGED_AFTER_SAVE,
    MSG_SAVE_CHECK_FAILED,
    MSG_SAVE_DANGLING_LINK,
    MSG_SAVE_DISK_FULL,
    MSG_SAVE_DISK_FULL_SUSPECT,
    MSG_SAVE_EMPTY_FILE_LEFT,
    MSG_SAVE_EMPTY_FILE_LEFT_IN_USE,
    MSG_SAVE_ENCODING_UNSUPPORTED_ISO2022,
    MSG_SAVE_FAILED,
    MSG_SAVE_FSYNC_FAILED,
    MSG_SAVE_IN_PLACE_FAILED,
    MSG_SAVE_IN_PLACE_FAILED_NO_BACKUP,
    MSG_SAVE_INFLIGHT_FLAG_NOT_WRITTEN,
    MSG_SAVE_INVALID_PATH,
    MSG_SAVE_MOVED_TO_BACKUP,
    MSG_SAVE_NEW_FILE_UNSUPPORTED,
    MSG_SAVE_PARENT_MISSING,
    MSG_SAVE_PERMISSION_DENIED,
    MSG_SAVE_PERMISSION_NARROWED,
    MSG_SAVE_READ_ONLY_FS,
    MSG_SAVE_RECOVERY_FAILED,
    MSG_SAVE_TMP_NOT_REMOVED,
    MSG_SAVE_VERIFY_FAILED,
    MSG_SAVE_VERIFY_FAILED_SUSPECT,
    MSG_SAVE_AS_NOT_A_FILE,
    MSG_SAVE_AS_NOW_OPEN_IN_OTHER,
    MSG_SAVE_AS_OPEN_IN_OTHER,
    MSG_SAVE_AS_SAME_FILE_READ_ONLY,
    MSG_SAVE_AS_TARGET_READ_ONLY,
    MSG_SEARCH_INVALID_REGEX_TEXT,
    MSG_SEARCH_MULTILINE_TOO_LARGE,
    MSG_SEARCH_MULTILINE_TOO_LARGE_TEXT,
    MSG_SEARCH_PATTERN_TOO_HEAVY,
    MSG_SEARCH_PATTERN_TOO_HEAVY_TEXT,
    MSG_SEARCH_REPLACE_INVALID_REGEX,
    MSG_SEARCH_REPLACE_STALE,
    MSG_STDIN_FAILED,
    MSG_STDIN_OUT_OF_MEMORY,
    MSG_STDIN_READ_FAILED,
    MSG_STDIN_TRUNCATED,
    MSG_STDIN_UNREADABLE,
    MSG_STDIN_UNSAVEABLE,
    MSG_SWAP_CHANGED_SINCE_OFFER,
    MSG_SWAP_FOUND,
    MSG_SWAP_OTHER_INSTANCE,
    MSG_SWAP_READ_FAILED,
    MSG_SWAP_REMOVE_FAILED,
    MSG_SWAP_TOO_LARGE,
    MSG_SWAP_UNREADABLE,
    MSG_WORKSPACE_NOT_REREAD,
    MSG_WORKSPACE_ROOT_INVALID,
    MSG_WORKSPACE_SCAN_FAILED,
    MSG_WORKSPACE_SEARCH_FAILED,
    STATUS_BOX_LONG,
    STATUS_BOX_SHORT,
    STATUS_BOX_MODE_LONG,
    STATUS_BOX_MODE_SHORT,
    STATUS_CURSORS_LONG,
    STATUS_CURSORS_SHORT,
    STATUS_DEGRADED_LONG_LINE_LONG,
    STATUS_DEGRADED_LONG_LINE_SHORT,
    STATUS_DEGRADED_PANES_LONG,
    STATUS_DEGRADED_PANES_SHORT,
    STATUS_ENCODING_BOM,
    STATUS_EOL_MIXED,
    STATUS_EXTERNAL_CHANGE_LONG,
    STATUS_EXTERNAL_CHANGE_SHORT,
    STATUS_LOADING_LONG,
    STATUS_LOADING_SHORT,
    STATUS_LOADING_BYTES_LONG,
    STATUS_LOADING_BYTES_SHORT,
    STATUS_PARTIAL_LONG,
    STATUS_PARTIAL_SHORT,
    STATUS_POSITION_LONG,
    STATUS_POSITION_SHORT,
    STATUS_READ_ONLY_LONG,
    STATUS_READ_ONLY_SHORT,
    STATUS_SAVING_LONG,
    STATUS_SAVING_SHORT,
    STATUS_SELECTION,
    STATUS_UNTITLED,
    UI_BUFFER_LIST_NO_MATCH,
    UI_BUFFER_LIST_PLACEHOLDER,
    UI_BUFFER_LIST_TITLE,
    UI_CONFIG_DIAGNOSTICS_ITEM,
    UI_CONFIG_DIAGNOSTICS_ITEM_NO_HINT,
    UI_CONFIG_DIAGNOSTICS_NO_MATCH,
    UI_CONFIG_DIAGNOSTICS_PLACEHOLDER,
    UI_CONFIG_DIAGNOSTICS_TITLE,
    UI_CONFIG_ORIGIN_CLI,
    UI_CONFIG_ORIGIN_CONDITION,
    UI_CONFIG_ORIGIN_DEFAULT,
    UI_CONFIG_ORIGIN_LANGUAGE_BUILTIN,
    UI_CONFIG_ORIGIN_LANGUAGE_FILE,
    UI_CONFIG_ORIGIN_USER,
    UI_CONFIG_SHOW_ITEM,
    UI_CONFIG_SHOW_NO_MATCH,
    UI_CONFIG_SHOW_PLACEHOLDER,
    UI_CONFIG_SHOW_TITLE,
    UI_LANG_SET_AUTO,
    UI_LANG_SET_CURRENT,
    UI_LANG_SET_TITLE,
    UI_CONFIRM_CANCEL,
    UI_CONFIRM_NAV_HINT,
    UI_CONFIRM_QUIT_SAVING_OTHERS,
    UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_COPY,
    UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_DELETE,
    UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_MERGE,
    UI_CONFIRM_READ_ONLY_INVALID_BYTES_DETAIL_RESTORE,
    UI_CONFIRM_LEFTOVER_TMP_ONLY_COPY,
    UI_CONFIRM_SAVE_ESCAPE_MERGE_ITEM,
    UI_CONFIRM_SAVE_ESCAPE_MERGE_MORE,
    UI_CONFIRM_SAVE_UNMAPPABLE_REPLACE_ITEM,
    UI_CONFIRM_SAVE_UNMAPPABLE_REPLACE_MORE,
    UI_CONFIRM_SAVE_OVERWRITE_LINK,
    UI_CONFIRM_SAVE_ALL_FAILED_NEEDS_CONFIRM,
    UI_CONFIRM_SWAP_RECOVERY_CHANGED,
    UI_CONFIRM_SWAP_RECOVERY_SENSITIVE,
    UI_CONFIRM_UNSAVED_PARTIAL_SUFFIX,
    UI_HELP_FOOTER,
    UI_HELP_INTRO_PALETTE,
    UI_HELP_INTRO_QUIT,
    UI_HELP_INTRO_SAVE,
    UI_HELP_KEYS_DISABLED,
    UI_HELP_KEYS_NOTE,
    UI_HELP_KEYS_UNREACHABLE,
    UI_HELP_SECTION_COMMANDS,
    UI_HELP_SECTION_INTRO,
    UI_HELP_SECTION_KEYS,
    UI_HELP_SECTION_SEARCH,
    UI_HELP_SECTION_TERMINAL,
    UI_HELP_SEARCH_ANCHORS,
    UI_HELP_SEARCH_CLASS_NEWLINE,
    UI_HELP_SEARCH_COMPAT_EXCLUDE,
    UI_HELP_SEARCH_COMPAT_INTRO,
    UI_HELP_SEARCH_COMPAT_MARK,
    UI_HELP_SEARCH_COMPAT_MATCH,
    UI_HELP_SEARCH_COMPAT_OFF,
    UI_HELP_SEARCH_COMPAT_PAIRS,
    UI_HELP_SEARCH_COMPAT_REGEX,
    UI_HELP_SEARCH_COMPAT_REPLACE,
    UI_HELP_SEARCH_COMPAT_YEN_KEY,
    UI_HELP_SEARCH_DOT_ALL,
    UI_HELP_SEARCH_INTRO,
    UI_HELP_SEARCH_LIMIT,
    UI_HELP_SEARCH_NEWLINE,
    UI_HELP_SEARCH_NEWLINE_RUN,
    UI_HELP_SEARCH_OTHER_TOOLS,
    UI_HELP_SEARCH_SINGLE_LINE,
    UI_HELP_SEARCH_SUGAR,
    UI_HELP_TERMINAL_ALT,
    UI_HELP_TERMINAL_AUTO_PAIRS_PASTE,
    UI_HELP_TERMINAL_CHORD,
    UI_HELP_TERMINAL_CTRL_SHIFT_L,
    UI_HELP_TERMINAL_IME,
    UI_HELP_TERMINAL_MULTI_CURSOR_PASTE,
    UI_HELP_TERMINAL_README,
    UI_HELP_TERMINAL_REDRAW,
    UI_HELP_TERMINAL_STDIN_KEYS,
    UI_HELP_TERMINAL_STDIN_POWERSHELL,
    UI_HELP_TERMINAL_STDIN_REDRAW,
    UI_HELP_TERMINAL_STDIN_WRITER,
    UI_FINDER_FOOTER_INCOMPLETE,
    UI_FINDER_FOOTER_NO_ROOT,
    UI_FINDER_FOOTER_SCANNING,
    UI_FINDER_FOOTER_TRUNCATED,
    UI_FINDER_FOOTER_WAITING,
    UI_FINDER_NO_MATCH,
    UI_FINDER_PLACEHOLDER,
    UI_FINDER_TITLE,
    UI_FINDER_UNREADABLE_SUFFIX,
    UI_HELP_TITLE,
    UI_HISTORY_EMPTY,
    UI_HISTORY_FOOTER,
    UI_HISTORY_LEVEL_ERROR,
    UI_HISTORY_LEVEL_INFO,
    UI_HISTORY_LEVEL_WARN,
    UI_HISTORY_TITLE,
    UI_LOAD_STATE_LOADING,
    UI_PALETTE_ARG_ENCODING,
    UI_PALETTE_ARG_EOL,
    UI_PALETTE_ARG_TITLE,
    UI_PALETTE_DISABLED,
    UI_PALETTE_FOOTER,
    UI_PALETTE_NO_MATCH,
    UI_PALETTE_PLACEHOLDER,
    UI_PALETTE_TITLE,
    UI_PROMPT_SAVE_AS_PARTIAL,
    UI_READ_ONLY_REASON_BINARY,
    UI_READ_ONLY_REASON_FILE_ATTRIBUTE,
    UI_READ_ONLY_REASON_INVALID_BYTES,
    UI_READ_ONLY_REASON_INVALID_BYTES_COLLISION,
    UI_READ_ONLY_REASON_LARGE_FILE_VIEWER,
    UI_READ_ONLY_REASON_LOAD_INCOMPLETE,
    UI_READ_ONLY_REASON_NO_WRITE_PERMISSION,
    UI_READ_ONLY_REASON_STATEFUL,
    UI_READ_ONLY_REASON_USER_REQUESTED,
    UI_SEARCH_COUNT_APPROX,
    UI_SEARCH_COUNT_AT_LEAST,
    UI_SEARCH_COUNT_COMPAT_MATCH_SUFFIX,
    UI_SEARCH_COUNT_COMPAT_SUFFIX,
    UI_SEARCH_COUNT_EXACT,
    UI_SEARCH_COUNT_NO_MATCH,
    UI_SEARCH_COUNT_RUNNING,
    UI_SEARCH_LABEL,
    UI_SEARCH_REPLACE_ALL_BUTTON,
    UI_SEARCH_REPLACE_LABEL,
    UI_TOO_SMALL,
    UI_WORKSPACE_SEARCH_FOOTER_DONE,
    UI_WORKSPACE_SEARCH_FOOTER_FAILED,
    UI_WORKSPACE_SEARCH_FOOTER_RUNNING,
    UI_WORKSPACE_SEARCH_FOOTER_TRUNCATED,
    UI_WORKSPACE_SEARCH_ITEM,
    UI_WORKSPACE_SEARCH_NO_MATCH,
    UI_WORKSPACE_SEARCH_PLACEHOLDER,
    UI_WORKSPACE_SEARCH_SKIPPED_SUFFIX,
    UI_WORKSPACE_SEARCH_TITLE,
    INFO_EXTERNAL_CHANGED,
    INFO_EXTERNAL_CHANGED_MANY,
    INFO_EXTERNAL_DELETED,
    INFO_EXTERNAL_RELOADED,
    INFO_WATCH_UNAVAILABLE,
    STATUS_EXTERNAL_DELETED_LONG,
    STATUS_EXTERNAL_DELETED_SHORT,
    UI_BUFFER_LIST_EXTERNAL_CHANGED,
    UI_BUFFER_LIST_EXTERNAL_DELETED,
    UI_WATCH_REASON_DENIED,
    UI_WATCH_REASON_LIMIT,
    UI_WATCH_REASON_NETWORK,
    UI_WATCH_REASON_NOT_FOUND,
    UI_WATCH_REASON_FAILED,
    UI_WATCH_REASON_UNSUPPORTED_FS,
    INFO_TRANSFORM_SORT_SKIPPED_CR_LF,
    INFO_TRANSFORM_UNCHANGED,
    MSG_TRANSFORM_FAILED,
    MSG_TRANSFORM_STALE,
    MSG_TRANSFORM_TARGET_GONE,
    STATUS_TRANSFORMING_LONG,
    STATUS_TRANSFORMING_SHORT,
    INFO_SAVE_SUFFIX_TRANSFORMED,
    INFO_SAVE_TRANSFORMED_TRIMMED,
    INFO_SAVE_TRANSFORMED_FINAL_NEWLINE,
    INFO_SAVE_SUFFIX_TRANSFORM_SKIPPED_LARGE,
    INFO_SAVE_SUFFIX_TRANSFORM_KEPT,
    INFO_SAVE_SUFFIX_TRANSFORM_REMAINS,
    INFO_SAVE_SUFFIX_TRANSFORM_REVERTED,
    INFO_SAVE_SUFFIX_TARGET_SUSPECT,
    INFO_SAVE_SUFFIX_TARGET_SUSPECT_BACKUP,
    INFO_SAVE_SUFFIX_TMP_MAY_REMAIN,
    INFO_SAVE_TRANSFORMED_SEPARATOR,
    INFO_SAVE_ALL_SUFFIX_TRANSFORMED,
];

#[cfg(test)]
mod tests {
    use eve_config::Catalog;

    #[test]
    fn どの文言キーも同梱の言語ファイルにある() {
        for (lang, cat) in [("ja", Catalog::builtin_ja()), ("en", Catalog::builtin_en())] {
            let missing: Vec<&str> = super::ALL
                .iter()
                .copied()
                .filter(|k| !cat.contains(k) && !cat.contains(&format!("{k}.text")))
                .collect();
            assert!(missing.is_empty(), "{lang} に無いキー: {missing:?}");
        }
    }
}
