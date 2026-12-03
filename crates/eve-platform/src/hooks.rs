//! テスト専用のフック (docs/09 §3.6 (6)、05 §4.4 手順 10)。どれも配布ビルド (feature `test-hooks` も `cfg(test)` も無い) では
//! 何もしない (空の関数)。
//!
//! - `hit` / `value`: feature `test-hooks` のとき、環境変数 `EVE_TEST_HOOK=<切断点>[=<値>]` で指した切断点に到達したら、プロセスを
//!   **後始末なしで強制終了** (Windows は `TerminateProcess`、Unix は `SIGKILL`) する。
//! - `fail` (Unix): システムコールの失敗の差し替え (errno)。単体試験は `inject_errno`、別プロセスの試験は
//!   `EVE_TEST_HOOK=fail_<点>=<errno>` (docs/review/v0.3-findings.md の STR-T10)。
//! - `point`: 単体試験 (`cfg(test)`) が `on_point` で積んだ動作を、呼び出し点で 1 回だけ走らせる (同じプロセスの中で、
//!   判定と開く間に差し替えを起こす。07 §12.1 の OWN-6)。呼び出し点は `read_checked_before_open` (ディレクトリを判定した後、
//!   ファイルを開く前)・`in_place_before_write` (直接上書きの、最後に取消しを見る前)・
//!   `in_place_flag_discarded` (直接上書きを書く前にやめて、フラグを消した後、バックアップを消す前)・
//!   `after_replace` (原子的保存の置換 (新規ファイルの移動を含む) の後、事後の確かめの前。05 §4.1 手順 7)・
//!   `after_in_place_write` (直接上書きの書込と後片付けの後、事後の確かめの前)・`after_excl_create` (新規ファイルの第 3 の退路で
//!   空の T を作った後、調べ直す前)・`replace_empty_failed` (その置き換えに失敗するたび、再試行・空の T の片付けの前)・
//!   `replace_failed` (既存の T の置換に失敗するたび、T が無傷かを見る前)・`replace_waited` (その再試行の待ちの後、T を見直す前)・
//!   `in_place_open_failed` (直接上書きで T を開くのに失敗するたび、再試行の前)。

/// 呼び出し点 `name` を通った。単体試験がこのスレッドで `on_point` に積んだ動作があれば、ここで 1 回だけ走らせる。
#[inline]
pub(crate) fn point(name: &str) {
    #[cfg(test)]
    {
        let f = ACTIONS.with(|v| {
            let mut v = v.borrow_mut();
            let i = v.iter().position(|(p, _)| p == name)?;
            Some(v.remove(i).1)
        });
        if let Some(f) = f {
            f();
        }
    }
    let _ = name;
}

#[cfg(test)]
type Action = Box<dyn FnOnce()>;

#[cfg(test)]
thread_local! {
    static ACTIONS: std::cell::RefCell<Vec<(String, Action)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// このスレッドで、次に呼び出し点 `name` を通るときに `f` を走らせる (1 回だけ)。
#[cfg(test)]
pub(crate) fn on_point(name: &str, f: impl FnOnce() + 'static) {
    ACTIONS.with(|v| v.borrow_mut().push((name.to_owned(), Box::new(f))));
}

/// 切断点 `name` に到達した。環境変数が `name` (または `name=<値>`) なら、ここでプロセスを終了する。
#[inline]
pub(crate) fn hit(name: &str) {
    #[cfg(feature = "test-hooks")]
    {
        if active(name).is_some() {
            kill_now();
        }
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = name;
    }
}

/// 切断点 `name=<値>` の値 (例: `kill_mid_inplace_write=<バイト数>`)。フックが指されていなければ `None`。
#[inline]
pub(crate) fn value(name: &str) -> Option<u64> {
    #[cfg(feature = "test-hooks")]
    {
        active(name).and_then(|v| v.parse().ok())
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = name;
        None
    }
}

/// システムコールの失敗の差し替え (docs/review/v0.3-findings.md の STR-T10)。呼び出し点 `point` で、試験が指した errno の
/// エラーを返す (呼び出し側は本物の呼び出しをせずにそれを返す)。配布ビルドでは常に `None`。
///
/// - 単体試験 (`cfg(test)`): `inject_errno(point, errno)` で、**そのスレッドの次の 1 回だけ** 失敗させる (並行する試験と混ざらない)。
/// - feature `test-hooks`: 環境変数 `EVE_TEST_HOOK=fail_<point>=<errno>` で、その点を毎回失敗させる (別プロセスの試験用)。
///   errno は数で書く (読めなければ panic する: 黙って何も差し替えずに試験が通るのを防ぐ)。
///
/// Unix の保存 (`unix_fs.rs` と、`inplace.rs` の T を開く所) と読込 (`fs_common.rs` の `open_read`) だけが使う。呼び出し点 (名前は
/// OS に依らない): `replace` (既存の T の置換の rename)・`in_place_open` (直接上書きで T を開く)・`open_read` (読むために開く)・
/// `rename_noreplace` (新規ファイルの上書きしない移動。Linux は `renameat2`)・
/// `link` / `unlink_after_link` (その退路)・`excl_create` / `replace_empty` / `unlink_empty` (第 3 の退路の空の T の作成・
/// 置き換えの rename・片付け)・`fsync` (一時ファイル)・`fsync_dir` (ディレクトリ)・
/// `fsync_flag_dir` (保存中フラグの置き場所)・`fsync_dir_tmp` (第 3 の退路の前の、一時ファイルのフォルダ)・`stat_empty` (第 3 の退路で
/// 空の T を調べ直す)・`fchown` (root の所有者の複製。本文を書く前)・`fchown_group` (グループの複製)・
/// `unlink_tmp` (中断の後片付けの一時ファイルの削除)。
/// 注意: 差し替えるのはその点の 1 回の呼び出しだけで、中断の後片付け (`abort` の一時ファイルの削除) は本物のまま走る
/// (`unlink_after_link` を失敗させても、後片付けの削除は成功する。本物の失敗では後片付けも失敗し得る)。
#[cfg(unix)]
#[inline]
pub(crate) fn fail(point: &str) -> Option<std::io::Error> {
    #[cfg(test)]
    if let Some(e) = take_injected(point) {
        return Some(std::io::Error::from_raw_os_error(e));
    }
    #[cfg(feature = "test-hooks")]
    if let Some(v) = active(&format!("fail_{point}")) {
        let errno = v.parse().unwrap_or_else(|_| {
            panic!("EVE_TEST_HOOK の fail_{point}= には errno を数で書きます: {v:?}")
        });
        return Some(std::io::Error::from_raw_os_error(errno));
    }
    let _ = point;
    None
}

#[cfg(all(test, unix))]
thread_local! {
    static INJECTED: std::cell::RefCell<Vec<(String, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `inject_errno` の結果。落とすときに、差し替えが使われたか (その点を通ったか) を確かめる (使われずに試験が通るのを防ぐ)。
#[cfg(all(test, unix))]
#[must_use = "差し替えが使われたかを、落とすときに確かめる"]
pub(crate) struct Injected {
    point: String,
}

#[cfg(all(test, unix))]
impl Drop for Injected {
    fn drop(&mut self) {
        let pending = INJECTED.with(|v| v.borrow().iter().any(|(p, _)| *p == self.point));
        if pending && !std::thread::panicking() {
            INJECTED.with(|v| v.borrow_mut().retain(|(p, _)| *p != self.point));
            panic!(
                "差し替え {} が使われなかった (その呼び出し点を通っていない)",
                self.point
            );
        }
    }
}

/// このスレッドで、次に `point` を通るときに `errno` で失敗させる (1 回だけ)。
#[cfg(all(test, unix))]
pub(crate) fn inject_errno(point: &str, errno: i32) -> Injected {
    INJECTED.with(|v| v.borrow_mut().push((point.to_owned(), errno)));
    Injected {
        point: point.to_owned(),
    }
}

#[cfg(all(test, unix))]
fn take_injected(point: &str) -> Option<i32> {
    INJECTED.with(|v| {
        let mut v = v.borrow_mut();
        let i = v.iter().position(|(p, _)| p == point)?;
        Some(v.remove(i).1)
    })
}

/// uid の差し替え (単体試験だけ)。他人の所有・root の分岐 (05 §4.1 手順 1・4、SAF-36 / 37) を、uid を変えずに確かめる。
/// 点は `euid` (実効 uid) と `tmp_uid` (一時ファイルの fstat の `st_uid)。配布ビルドと別プロセスの試験では常に` `None` (本物の値)。
#[cfg(unix)]
#[inline]
pub(crate) fn uid_override(point: &str) -> Option<u32> {
    #[cfg(test)]
    if let Some(u) = UIDS.with(|v| {
        v.borrow()
            .iter()
            .rev()
            .find(|(p, _)| p == point)
            .map(|(_, u)| *u)
    }) {
        return Some(u);
    }
    let _ = point;
    None
}

#[cfg(all(test, unix))]
thread_local! {
    static UIDS: std::cell::RefCell<Vec<(String, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `pretend_uid` の結果。落とすと差し替えを戻す。
#[cfg(all(test, unix))]
#[must_use = "落とすと差し替えを戻す"]
pub(crate) struct PretendUid {
    point: String,
}

#[cfg(all(test, unix))]
impl Drop for PretendUid {
    fn drop(&mut self) {
        UIDS.with(|v| v.borrow_mut().retain(|(p, _)| *p != self.point));
    }
}

/// このスレッドで、点 `point` (`euid` / `tmp_uid`) の uid を `uid` とみなす (落とすまで)。
#[cfg(all(test, unix))]
pub(crate) fn pretend_uid(point: &str, uid: u32) -> PretendUid {
    UIDS.with(|v| v.borrow_mut().push((point.to_owned(), uid)));
    PretendUid {
        point: point.to_owned(),
    }
}

/// 今の FS を 9p (WSL の `DrvFs`) とみなすか (単体試験だけ。配布ビルドと別プロセスの試験では常に偽)。
#[cfg(unix)]
#[inline]
pub(crate) fn on_9p_override() -> bool {
    #[cfg(test)]
    return ON_9P.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

#[cfg(all(test, unix))]
thread_local! {
    static ON_9P: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `pretend_9p` の結果。落とすと差し替えを戻す。
#[cfg(all(test, unix))]
#[must_use = "落とすと差し替えを戻す"]
pub(crate) struct Pretend9p(());

#[cfg(all(test, unix))]
impl Drop for Pretend9p {
    fn drop(&mut self) {
        ON_9P.with(|v| v.set(false));
    }
}

/// このスレッドで、どのパスも 9p (WSL の `DrvFs`) の上にあるとみなす (落とすまで)。
#[cfg(all(test, unix))]
pub(crate) fn pretend_9p() -> Pretend9p {
    ON_9P.with(|v| v.set(true));
    Pretend9p(())
}

/// フックが `name` を指していれば、その値の文字列 (値なしは空)。
#[cfg(feature = "test-hooks")]
fn active(name: &str) -> Option<String> {
    lookup(&std::env::var("EVE_TEST_HOOK").ok()?, name)
}

/// `EVE_TEST_HOOK` の値 `spec` の中の `name` の値 (値なしは空)。値は `,` 区切りで複数指定できる
/// (`panic_command,recovery_timeout=0`)。環境変数を読まない純粋な関数 (試験で `set_var` せずに確かめる)。
#[cfg(any(test, feature = "test-hooks"))]
fn lookup(spec: &str, name: &str) -> Option<String> {
    spec.split(',').find_map(|h| {
        let (n, v) = h.split_once('=').unwrap_or((h, ""));
        (n == name).then(|| v.to_owned())
    })
}

/// プロセスを今すぐ終了する (Drop も `atexit` も走らせない。`TerminateProcess` による強制終了の再現。Unix は `SIGKILL`)。
#[cfg(feature = "test-hooks")]
pub(crate) fn kill_now() -> ! {
    crate::sys::kill_self()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 環境変数は読まずに、値の解釈だけを確かめる (`set_var` は同じプロセスで並行に走る保存の試験に効いてしまう)。
    #[test]
    fn 環境変数の値の解釈() {
        let spec = "kill_mid_inplace_write=1234,panic_command,fail_replace=18";
        assert_eq!(
            lookup(spec, "kill_mid_inplace_write").as_deref(),
            Some("1234")
        );
        assert_eq!(lookup(spec, "panic_command").as_deref(), Some(""));
        assert_eq!(lookup(spec, "fail_replace").as_deref(), Some("18"));
        assert_eq!(lookup(spec, "kill_after_backup"), None);
        assert_eq!(lookup("", "panic_command"), None);
    }

    #[cfg(unix)]
    #[test]
    fn 差し替えは指した点の次の_1_回だけ() {
        let g = inject_errno("fsync", libc::EIO);
        assert!(fail("replace").is_none(), "別の点には効かない");
        assert_eq!(
            fail("fsync").and_then(|e| e.raw_os_error()),
            Some(libc::EIO)
        );
        assert!(fail("fsync").is_none(), "1 回だけ");
        drop(g);
    }

    #[cfg(unix)]
    #[test]
    #[should_panic(expected = "使われなかった")]
    fn 使われなかった差し替えは試験を落とす() {
        let _g = inject_errno("fsync_dir", libc::EIO);
    }
}
