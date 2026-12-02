//! `ManualJobSpawner`: テストのジョブ実行の唯一の実装 (docs/02 §4.4)。
//!
//! `spawn` はキューに積むだけで実行しない。テストが `run_jobs` を呼ぶと、積まれた順に **同じスレッドで** `run_job` を
//! 実行し、結果を inbox に積む。`cancel` は未実行ならキューから外して `Cancelled` を積む。標準入力の読込 (`OpenStdin`)
//! だけは、取消しが「読むのをやめて開く」意味 (終端は `StdinDone`、02 §9.3) なので、キューに残して取消しを立て、
//! `JobPorts.stdin` の `wake` を呼ぶ (本番の `JobSpawner` と同じ)。
//!
//! 区切って譲るジョブ (`JobStep::Continue`、02 §9.3。ワークスペースの走査) は、続きを同じ `JobId`・同じ `CancelToken` のまま
//! キューの末尾へ積む (本番のレーンと同じ規則 `JobStep::requeue`。続きは、それを返した区切りより前に積まれたジョブすべての
//! 後に走る)。キューは 1 本で、本番の `io` / `bg` のレーンの分かれは模さない (投入順に 1 本のキューで回す)。`run_jobs` は
//! キューが空になるまで回し、`run_one` は 1 件 (続きなら 1 区切り) だけ回す (走査の途中の状態を決定的に作れる)。キューに
//! 残った続きの取消しは、ほかの未実行のジョブと同じく、キューから外して `Cancelled` を積む。
//!
//! **`io` の直列の待ち行列** (`set_serial_io`。docs/03 §9.7.1 の試験): 本番の `io` は 1 本のワーカーで、待っているジョブを
//! 取り消しても、ワーカーがそこへ来るまで結果が届かない。既定の `cancel` は結果をすぐ積むので、応答しないジョブの後ろに並ぶ
//! 保存を作れない。直列にすると、`io` のジョブの取消しは印だけを立て、順番が来たときに `Cancelled` を返す。`stall_io` の間は、
//! 先頭の `io` のジョブが応答しないものとして、`io` のジョブを 1 件も走らせない (`bg`・標準入力のジョブは走る)。
//!
//! 先行表示 (docs/03 §9.2.1) の試験のために、`run_jobs_until_partial` は最初に `Partial` を送ったジョブの、`Partial` より
//! 後の結果を取り置く (読込の途中で止まっている状態を作る)。取り置いた結果は `release_held` で inbox に移し、その間の
//! `cancel` は取り置いた結果を捨てて `Cancelled` を積む (実際のジョブが次のチャンクの区切りで取消しに気づくのと同じ)。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use eve_core::{
    CancelToken, JobError, JobKind, JobOutput, JobPorts, JobRequest, JobResult, JobSpawner, run_job,
};
use eve_view::{DocumentId, JobId, Revision};

struct Queued {
    req: JobRequest,
    cancel: CancelToken,
}

/// 積むだけで実行しない `JobSpawner` (テスト用)。`run_jobs` で積んだ順に同じスレッドで実行する。
/// 単一スレッド専用 (`Rc` で共有する)。
pub struct ManualJobSpawner {
    ports: JobPorts,
    next_id: Cell<u64>,
    queue: RefCell<VecDeque<Queued>>,
    inbox: RefCell<VecDeque<JobOutput>>,
    /// `run_jobs_until_partial` が取り置いた結果 (先行表示の先頭より後の進捗・完了)。
    held: RefCell<Vec<JobOutput>>,
    /// `io` のジョブの取消しの結果を、順番が来るまで積まない。
    serial_io: Cell<bool>,
    /// `io` のワーカーが応答しない。
    io_stalled: Cell<bool>,
}

/// 本番で `io` の 1 本のワーカーが走らせるジョブか。
fn on_io(kind: &JobKind) -> bool {
    !kind.is_bg() && !matches!(kind, JobKind::OpenStdin { .. })
}

impl ManualJobSpawner {
    /// 空のキューで作る。`ports` は `run_job` に渡す。
    pub fn new(ports: JobPorts) -> Rc<ManualJobSpawner> {
        Rc::new(ManualJobSpawner {
            ports,
            next_id: Cell::new(1),
            queue: RefCell::default(),
            inbox: RefCell::default(),
            held: RefCell::default(),
            serial_io: Cell::new(false),
            io_stalled: Cell::new(false),
        })
    }

    /// `io` を、本番と同じ 1 本の直列の待ち行列として扱う (モジュールの注記)。
    pub fn set_serial_io(&self, on: bool) {
        self.serial_io.set(on);
    }

    /// `io` のワーカーが応答しない (`true`) / 応答が戻った (`false`)。直列として扱うので `set_serial_io(true)` も兼ねる。
    pub fn stall_io(&self, on: bool) {
        self.serial_io.set(true);
        self.io_stalled.set(on);
    }

    /// 次に走らせるジョブを取り出す (`io` が応答しない間は、`io` 以外の先頭)。
    fn take_next(&self) -> Option<Queued> {
        let mut q = self.queue.borrow_mut();
        if !self.io_stalled.get() {
            return q.pop_front();
        }
        let at = q.iter().position(|j| !on_io(&j.req.kind))?;
        q.remove(at)
    }

    /// 実行待ちのジョブの数。
    pub fn pending(&self) -> usize {
        self.queue.borrow().len()
    }

    /// 積まれたジョブを積まれた順にすべて実行する。実行した数 (区切って譲るジョブは区切りの数) を返す。
    /// 実行中に `spawn` されたジョブと、区切って譲るジョブの続きも、同じ呼び出しの中で続けて実行する。
    pub fn run_jobs(&self) -> usize {
        let mut n = 0;
        while self.run_one() {
            n += 1;
        }
        n
    }

    /// 先頭のジョブを 1 件 (区切って譲るジョブなら 1 区切り) だけ実行する。続きを返したら、キューの末尾へ積む。
    /// 実行したら `true` (キューが空なら `false`)。
    pub fn run_one(&self) -> bool {
        // 実行中に spawn / cancel されても借用が衝突しないよう、1 件取り出してから実行する
        let Some(Queued { req, cancel }) = self.take_next() else {
            return false;
        };
        let mut out = Vec::new();
        self.run_queued(Queued { req, cancel }, &mut out);
        self.inbox.borrow_mut().extend(out);
        true
    }

    /// 1 件 (1 区切り) を実行して結果を `out` に足し、続きがあればキューの末尾へ積む (`JobStep::requeue`)。
    fn run_queued(&self, job: Queued, out: &mut Vec<JobOutput>) {
        let Queued { req, cancel } = job;
        let (id, doc, base) = (req.id, req.doc, req.base);
        let step = run_job(req, &self.ports, &cancel, &mut |r| out.push(r));
        if let Some(req) = step.requeue(id, doc, base, &cancel, &mut |r| out.push(r)) {
            self.queue.borrow_mut().push_back(Queued { req, cancel });
        }
    }

    /// 積まれたジョブを積まれた順に実行し、最初に `JobResult::Partial` を送ったジョブで止まる: そのジョブの `Partial`
    /// までの結果は inbox に積み、後の結果は取り置く (`release_held` で積む)。残りのジョブは実行しない (読込ジョブは直列)。
    /// `Partial` を送ったジョブがあれば `true`。
    pub fn run_jobs_until_partial(&self) -> bool {
        loop {
            let Some(job) = self.take_next() else {
                return false;
            };
            let mut out = Vec::new();
            self.run_queued(job, &mut out);
            if let Some(at) = out
                .iter()
                .position(|o| matches!(o.body, JobResult::Partial { .. }))
            {
                let rest = out.split_off(at + 1);
                self.inbox.borrow_mut().extend(out);
                self.held.borrow_mut().extend(rest);
                return true;
            }
            self.inbox.borrow_mut().extend(out);
        }
    }

    /// 取り置いた結果を inbox に積む。
    pub fn release_held(&self) {
        let held: Vec<JobOutput> = self.held.borrow_mut().drain(..).collect();
        self.inbox.borrow_mut().extend(held);
    }

    /// 取り置いた結果の数。
    pub fn held(&self) -> usize {
        self.held.borrow().len()
    }

    /// 実行待ちのジョブをすべて取り消す (それぞれ `Cancelled` の結果が inbox に積まれる)。
    pub fn cancel_all(&self) {
        let ids: Vec<JobId> = self.queue.borrow().iter().map(|j| j.req.id).collect();
        for id in ids {
            self.cancel(id);
        }
    }

    /// 結果の inbox を空にして返す (Host の受信口の代わり)。
    pub fn take_results(&self) -> Vec<JobOutput> {
        self.inbox.borrow_mut().drain(..).collect()
    }
}

impl JobSpawner for ManualJobSpawner {
    fn spawn(&self, doc: Option<DocumentId>, base: Revision, kind: JobKind) -> JobId {
        let id = JobId(self.next_id.get());
        self.next_id.set(id.0 + 1);
        let req = JobRequest {
            id,
            doc,
            base,
            kind,
        };
        self.queue.borrow_mut().push_back(Queued {
            req,
            cancel: CancelToken::new(),
        });
        id
    }

    fn cancel(&self, job: JobId) {
        let cancelled = JobOutput {
            job,
            body: JobResult::Failed {
                err: JobError::Cancelled,
            },
        };
        let mut q = self.queue.borrow_mut();
        // 候補の一覧の解放は取り消さない (03 §12.7.7。キューに残し、走らせると `Released`。一覧をこのスレッドで手放さない)
        if q.iter()
            .any(|j| j.req.id == job && matches!(j.req.kind, JobKind::ReleaseCandidates { .. }))
        {
            return;
        }
        // 標準入力の読込:取消しを立てて待ちを起こす (キューに残し、`run_jobs` で `StdinDone { Stopped }` を返させる)
        if let Some(j) = q
            .iter()
            .find(|j| j.req.id == job && matches!(j.req.kind, JobKind::OpenStdin { .. }))
        {
            j.cancel.cancel();
            if let Some(s) = &self.ports.stdin {
                s.wake();
            }
            return;
        }
        // 直列の `io`: 印だけを立てる (順番が来たら `run_job` が `Cancelled` を返す)
        if self.serial_io.get()
            && let Some(j) = q.iter().find(|j| j.req.id == job && on_io(&j.req.kind))
        {
            j.cancel.cancel();
            return;
        }
        if let Some(pos) = q.iter().position(|j| j.req.id == job) {
            let j = q.remove(pos).expect("位置は直前に見つけた");
            j.cancel.cancel();
            self.inbox.borrow_mut().push_back(cancelled);
            return;
        }
        // 先行表示の後で取り置いたジョブ: 残りの結果の代わりに `Cancelled` を積む
        let mut held = self.held.borrow_mut();
        if held.iter().any(|o| o.job == job) {
            held.retain(|o| o.job != job);
            self.inbox.borrow_mut().push_back(cancelled);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eve_core::{FsPath, MetaPurpose};

    use super::*;
    use crate::{FixedPaths, ManualClock, MemFs};

    fn setup() -> (Rc<ManualJobSpawner>, Arc<MemFs>) {
        let clock = ManualClock::new();
        let fs = Arc::new(MemFs::new(Arc::new(clock.clone())));
        fs.add_file("/w/a.txt", b"hello");
        let ports = JobPorts {
            stdin: None,
            fs: fs.clone(),
            clock: Arc::new(clock),
            paths: Arc::new(FixedPaths::default()),
        };
        (ManualJobSpawner::new(ports), fs)
    }

    fn meta(path: &str) -> JobKind {
        JobKind::Metadata {
            path: FsPath::from(path),
            purpose: MetaPurpose::ExternalCheck,
            known_ids: Vec::new(),
        }
    }

    #[test]
    fn spawn_は実行せず_run_jobs_で積んだ順に実行する() {
        let (sp, _fs) = setup();
        let a = sp.spawn(None, Revision(0), meta("/w/a.txt"));
        let b = sp.spawn(None, Revision(0), meta("/w/none.txt"));
        assert_eq!((a, b), (JobId(1), JobId(2)), "JobId は単調増加");
        assert_eq!(sp.pending(), 2);
        assert!(sp.take_results().is_empty(), "実行前は結果がない");
        assert_eq!(sp.run_jobs(), 2);
        let r = sp.take_results();
        assert!(matches!(&r[0], JobOutput { job, body: JobResult::Meta { .. } } if *job == a));
        assert!(
            matches!(&r[1], JobOutput { job, body: JobResult::Failed { err: JobError::Fs(_) } } if *job == b)
        );
        assert_eq!(sp.pending(), 0);
    }

    // spec: 03 §9.7.1
    #[test]
    fn 直列の_io_は_応答が戻るまで取消しの結果を返さない() {
        let (sp, _fs) = setup();
        sp.stall_io(true);
        let a = sp.spawn(None, Revision(0), meta("/w/a.txt"));
        let b = sp.spawn(None, Revision(0), meta("/w/a.txt"));
        sp.cancel(b);
        assert_eq!(sp.run_jobs(), 0);
        assert!(sp.take_results().is_empty());
        sp.stall_io(false);
        assert_eq!(sp.run_jobs(), 2);
        let r = sp.take_results();
        assert!(matches!(&r[0], JobOutput { job, body: JobResult::Meta { .. } } if *job == a));
        assert!(
            matches!(&r[1], JobOutput { job, body: JobResult::Failed { err: JobError::Cancelled } } if *job == b)
        );
    }

    #[test]
    fn 未実行のジョブの取消しは_cancelled_を積む() {
        let (sp, _fs) = setup();
        let a = sp.spawn(None, Revision(0), meta("/w/a.txt"));
        let b = sp.spawn(None, Revision(0), meta("/w/a.txt"));
        sp.cancel(a);
        sp.cancel(JobId(99)); // 存在しないものは何もしない
        assert_eq!(sp.run_jobs(), 1);
        let r = sp.take_results();
        assert!(
            matches!(&r[0], JobOutput { job, body: JobResult::Failed { err: JobError::Cancelled } } if *job == a)
        );
        assert!(matches!(&r[1], JobOutput { job, body: JobResult::Meta { .. } } if *job == b));
        sp.cancel(b); // 完了済みは何もしない
        assert!(sp.take_results().is_empty());
    }
}
