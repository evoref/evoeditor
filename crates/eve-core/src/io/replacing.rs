//! 置換中フラグ (docs/02 §4.4、§9.6 手順 3)。利用者のファイルの置換 (`ReplaceFileW` / rename) と、直接上書きの書込の間だけ
//! 上がる計数。プロセスをここで終わらせると元のファイルが壊れる (退避名に移ったまま、または書きかけ) ので、終了の経路はこれが
//! 0 に戻るまで待つ。`Host` が起動時に 1 つ作り、本番の `FileSystem` (eve-platform) と、終了の待ち (main・受信スレッド) と、
//! 「保存を中止して終了」の確定 (`Editor`) に配る。
//!
//! **門** (03 §9.7.1 の (c)): 応答しない保存を残して終了するとき、計数が 0 のことを確かめて門を閉じる (1 つの原子操作)。閉じた
//! 後は、応答が戻ったジョブも置換を始められない。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// 門を閉じた印 (計数の最上位ビット。計数そのものは桁あふれしない数しか増えない)。
const CLOSED: usize = 1 << (usize::BITS - 1);

#[derive(Debug, Default)]
struct Inner {
    /// 置換中の数。門を閉じたら `CLOSED` (閉じるのは 0 のときだけなので、以後は増減しない)。
    count: AtomicUsize,
    /// 置換中のファイルの表示用パス (終了時の `stderr.quit.waiting_save` の材料)。
    paths: Mutex<Vec<String>>,
}

/// 置換中の計数。clone は同じ計数を指す。待つ側はブロックしない読みだけをする。
#[derive(Clone, Debug, Default)]
pub struct ReplacingCount(Arc<Inner>);

impl ReplacingCount {
    /// 置換を始める。返したガードが drop されると下ろす。`path` は表示用のパス。門が閉じていれば `None`: 終了が確定して
    /// いるので、利用者のファイルに触れてはならない。
    ///
    /// spec: 02 §4.4, 03 §9.7.1, 05 §4.1
    #[must_use]
    pub fn guard(&self, path: &str) -> Option<ReplacingGuard> {
        // `fetch_update` は最新版で名前が変わり、MSRV には新しい名前が無いので、比較と交換で書く
        let count = &self.0.count;
        let mut n = count.load(Ordering::Acquire);
        loop {
            if n & CLOSED != 0 {
                return None;
            }
            match count.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(now) => n = now,
            }
        }
        if let Ok(mut p) = self.0.paths.lock() {
            p.push(path.to_owned());
        }
        Some(ReplacingGuard {
            inner: Arc::clone(&self.0),
            path: path.to_owned(),
        })
    }

    /// 下りている (置換中のものが無い)。
    pub fn is_zero(&self) -> bool {
        self.0.count.load(Ordering::Acquire) & !CLOSED == 0
    }

    /// 置換中のものが無ければ門を閉じて `true` (既に閉じていても `true`)。置換中なら何もせず `false`。
    ///
    /// spec: 02 §4.4, 03 §9.7.1
    #[must_use]
    pub fn close_if_idle(&self) -> bool {
        match self
            .0
            .count
            .compare_exchange(0, CLOSED, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => true,
            Err(n) => n == CLOSED,
        }
    }

    /// 置換中のファイルの表示用パス。
    pub fn paths(&self) -> Vec<String> {
        self.0.paths.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

/// 置換中であることを示す RAII ガード (作ると +1、drop で -1)。
#[derive(Debug)]
pub struct ReplacingGuard {
    inner: Arc<Inner>,
    path: String,
}

impl Drop for ReplacingGuard {
    fn drop(&mut self) {
        if let Ok(mut p) = self.inner.paths.lock()
            && let Some(i) = p.iter().position(|x| x == &self.path)
        {
            p.remove(i);
        }
        self.inner.count.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ガードの間だけ上がる() {
        let c = ReplacingCount::default();
        assert!(c.is_zero());
        let g = c.guard("a.txt").unwrap();
        let c2 = c.clone();
        assert!(!c2.is_zero(), "clone は同じ計数");
        assert_eq!(c.paths(), vec!["a.txt".to_owned()]);
        drop(g);
        assert!(c.is_zero() && c.paths().is_empty());
    }

    #[test]
    fn 複数のガード() {
        let c = ReplacingCount::default();
        let (a, b) = (c.guard("a").unwrap(), c.guard("b").unwrap());
        drop(a);
        assert!(!c.is_zero());
        assert_eq!(c.paths(), vec!["b".to_owned()]);
        drop(b);
        assert!(c.is_zero());
    }

    // spec: 03 §9.7.1 の (c)、05 §4.1 の「置換中の計数」
    // verifies: NFR-301
    #[test]
    fn 門は置換中には閉じず_閉じた後は置換を始められない() {
        let c = ReplacingCount::default();
        let g = c.guard("a.txt").unwrap();
        assert!(!c.close_if_idle(), "置換中");
        assert!(c.guard("b.txt").is_some(), "閉じていない");
        drop(g);
        let gate = c.clone();
        assert!(gate.close_if_idle() && gate.close_if_idle());
        assert!(c.guard("a.txt").is_none());
        assert!(c.is_zero() && c.paths().is_empty(), "終了の待ちは 0 と見る");
    }
}
