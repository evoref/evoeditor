//! `MemFs`: メモリ上の `FileSystem` と障害注入 (docs/02 §4.5、docs/09 §3.4)。
//!
//! 障害注入は
//! (1) 操作ごとの次の 1 回の失敗、(2) `Busy` を k 回返してから成功、(3) `write_atomic` の各ステップでの失敗、
//! (4) N バイト書込後の `DiskFull`、(5) 読込の途中の失敗、(6) 外部からの変更 (Stamp の不一致)、を持つ。
//! 失敗したステップより後は実行せず、保存先は元のまま (一時ファイルは作らない・残さない) にする。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use eve_core::{
    CheckedObject, CheckedRead, ChunkError, Clock, DirEntry, DirLinks, DirListing, EntryKind,
    Expect, FileId, FileKind, FileMeta, FileStamp, FileSystem, FileTime, FsError, FsErrorDetail,
    FsErrorKind, FsKind, FsPath, FsyncLevel, HardlinkPolicy, InflightRecord, LinkInfo, LinkKind,
    Millis, OwnerVerdict, ReadChunks, RecoveryDirEntry, SaveMethod, SaveOptions, SaveReport,
    WORKSPACE_CONFIG_DIR,
};

use crate::ManualClock;

/// 障害を注入できる操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FsOp {
    /// `FileSystem::metadata`。
    Metadata,
    /// `FileSystem::canonicalize`。
    Canonicalize,
    /// `FileSystem::open_read`。
    OpenRead,
    /// `FileSystem::write_atomic`。
    WriteAtomic,
    /// 直接上書き (`FileSystem::write_in_place`)。
    WriteInPlace,
    /// 退避先への保存 (`FileSystem::write_recovery`)。
    WriteRecovery,
    /// スワップの書込 (`FileSystem::write_swap`)。
    WriteSwap,
    /// スワップの破棄 (`FileSystem::discard_swap`)。
    DiscardSwap,
    /// ディレクトリの列挙 (`FileSystem::read_dir`)。
    ReadDir,
    /// 所有者の検査つきの読込 (`FileSystem::read_checked`)。
    ReadChecked,
}

/// 外れたボリュームの見え方 (`MemFs::unplug`)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplugged {
    /// フォルダごと無い (外れたドライブ文字・`/media/<名前>`)。中のパスは `NotFound` + `ParentMissing`。
    NoFolder,
    /// マウント先の空のフォルダだけが在る (`/mnt/x`)。直下のパスは詳細なしの `NotFound`。
    EmptyFolder,
    /// フォルダの中を調べると `Other` で失敗する (応答しない共有・I/O エラー)。
    IoError,
}

/// 外したボリュームの中身 (`MemFs::replug` で戻す)。
struct UnpluggedVolume {
    dir: FsPath,
    how: Unplugged,
    files: BTreeMap<FsPath, Entry>,
    dirs: BTreeSet<FsPath>,
}

/// このプロセスのスワップの鍵 (パス、無題なら文書)。
type SwapKey = (Option<FsPath>, Option<eve_view::DocumentId>);

fn swap_key(path: Option<&FsPath>, doc: eve_view::DocumentId) -> SwapKey {
    match path {
        Some(p) => (Some(p.clone()), None),
        None => (None, Some(doc)),
    }
}

/// `write_atomic` のステップ (失敗を注入でき、到達したステップは `MemFs::steps` に残る)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WriteStep {
    /// 一時ファイルを作る。
    CreateTemp,
    /// 一時ファイルへ本文を書く (供給側 `ReadChunks` を読み切る)。
    WriteData,
    /// 一時ファイルの fsync (`FsyncLevel::None` では通らない)。
    Fsync,
    /// 保存先へ置き換える。
    Replace,
    /// ディレクトリの fsync (`FsyncLevel::Full` / `FileOnly`。`None` では通らない。置き換えの後。05 §4.1 手順 6)。
    DirFsync,
}

#[derive(Clone)]
struct Entry {
    data: Vec<u8>,
    mtime: FileTime,
    readonly: bool,
    id: u128,
    nlink: u32,
    /// `metadata` が返す長さの上書き (巨大ファイルの警告のテスト用。中身は小さいまま)
    fake_len: Option<u64>,
}

struct State {
    files: BTreeMap<FsPath, Entry>,
    /// シンボリックリンク (リンク → リンク先)。リンク先が無ければダングリング。
    links: BTreeMap<FsPath, FsPath>,
    dirs: BTreeSet<FsPath>,
    /// FIFO・ソケット・デバイスの代わり (`read_dir` が `EntryKind::Other` で返す。開けない)。
    specials: BTreeSet<FsPath>,
    /// 呼び戻しの属性を持つファイル (`read_dir` の `offline`)。
    offline: BTreeSet<FsPath>,
    /// ネットワークの FS とするディレクトリ (`set_network_dir`)。
    network_dirs: BTreeSet<FsPath>,
    /// 列挙できないディレクトリ (`read_dir` が `PermissionDenied`)。
    unreadable: BTreeSet<FsPath>,
    /// 列挙が途中で失敗するディレクトリと、失敗するまでに返す項目の数 (`read_dir` の `incomplete`)。
    read_dir_fail_after: BTreeMap<FsPath, usize>,
    /// 外れているボリューム (`unplug`)。
    unplugged: Vec<UnpluggedVolume>,
    /// `list_inflight` が失敗する (状態ディレクトリを列挙できない)。
    inflight_unreadable: bool,
    next_id: u128,
    seq: u32,
    chunk_size: usize,
    /// 読込のチャンクを 1 つ返すたびに進める時計と、進める時間 (遅い読込の再現。先行表示の試験、03 §9.2.1)。
    read_delay: Option<(ManualClock, Millis)>,
    fail_next: Vec<(FsOp, FsErrorKind, Option<FsErrorDetail>)>,
    /// 次の保存の成功 (`write_atomic` / `write_in_place`) に付ける警告。
    warn_next: Vec<eve_core::SaveWarning>,
    /// 次の `write_in_place` の、最初のチャンクを受け取った後に取消しを立てる。
    cancel_in_place: bool,
    busy: BTreeMap<FsOp, u32>,
    fail_step: Vec<(WriteStep, FsErrorKind)>,
    disk_full_after: Option<u64>,
    read_fail_after: Option<u64>,
    steps: Vec<WriteStep>,
    /// 保存中フラグ (テストが `add_inflight` で積む)。
    inflight: Vec<InflightRecord>,
    /// 事前バックアップのファイル (テストが `add_orphan_backup` で積む)。
    orphan_backups: Vec<eve_core::OrphanBackup>,
    /// 退避ディレクトリ (テストが `add_recovery_dir` で積む)。
    recovery: Vec<RecoveryDirEntry>,
    /// 「退避先に保存」で書いた本文。
    recovered: Vec<(FsPath, Vec<u8>)>,
    /// スワップ (文書 → 書いたときのパスと本文)。
    /// このプロセスのスワップ。鍵は本番の名前の付け方 (eve-platform の `swap_name`) と同じく、パスがあればパス、
    /// 無題なら文書。パスが変わった後に書くと別のスワップになる (旧パスのものは消すまで残る)。値は (文書, 本文)。
    swaps: BTreeMap<SwapKey, (eve_view::DocumentId, Vec<u8>)>,
    /// 文書ごとの、最後に書いたスワップの `untitled_name`。
    swap_untitled: BTreeMap<eve_view::DocumentId, Option<String>>,
    /// `write_swap` が成功した回数。
    swap_writes: u32,
    /// スワップを実装していない Port のふり (`Unsupported` を返す)。
    swap_unsupported: bool,
    /// 他のプロセスが残したスワップ (テストが `add_swap_entry` で積む)。復旧の探索が返す。
    swap_entries: Vec<(eve_core::SwapEntry, Option<eve_core::SwapBody>)>,
    /// `metadata` の `file_id_unique` (既定 `true`。`false` で FAT・`exFAT`・ネットワークの FS のふりをする、05 §5.4)。
    file_id_unique: bool,
    /// 偽の所有者 (09 §3.4 の `FakePathsOwner`): `read_checked` の判定で落とすディレクトリ・ファイルと、その理由。
    /// 印の無いものは「自分の所有で他人が書けない、判定できる FS」として通す。
    owner_verdicts: BTreeMap<FsPath, OwnerVerdict>,
    /// 読んでいる間の書込 (`write_during_read`): 次にそのパスを読んだ (`open_read`・`read_checked`) 直後に、この内容に
    /// 書き換える (読んだ側は書く前の内容を受け取り、読んだ後の `metadata` は新しい大きさと更新日時を返す)。
    write_during_read: BTreeMap<FsPath, (FsPath, Vec<u8>)>,
}

/// メモリ上の `FileSystem` (偽 Port)。ファイル・ディレクトリ・シンボリックリンクを持ち、`fail_next` などで障害を注入できる。
/// 時刻は注入した `Clock` から取る (書くたびに連番で mtime が変わる)。
pub struct MemFs {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// 次の `discard_swap` が応答しない間 (`stall_discard_swap`)。
    discard_stall: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

/// 既定のチャンク (02 §4.5: 1 MiB)。
const DEFAULT_CHUNK: usize = 1 << 20;

impl MemFs {
    /// 空の `MemFs` を作る。`clock` は mtime に使う。
    pub fn new(clock: Arc<dyn Clock>) -> MemFs {
        MemFs {
            clock,
            discard_stall: Mutex::new(None),
            state: Mutex::new(State {
                files: BTreeMap::new(),
                dirs: BTreeSet::new(),
                specials: BTreeSet::new(),
                offline: BTreeSet::new(),
                network_dirs: BTreeSet::new(),
                unreadable: BTreeSet::new(),
                read_dir_fail_after: BTreeMap::new(),
                unplugged: Vec::new(),
                inflight_unreadable: false,
                links: BTreeMap::new(),
                next_id: 1,
                seq: 0,
                chunk_size: DEFAULT_CHUNK,
                read_delay: None,
                fail_next: Vec::new(),
                warn_next: Vec::new(),
                cancel_in_place: false,
                busy: BTreeMap::new(),
                fail_step: Vec::new(),
                disk_full_after: None,
                read_fail_after: None,
                steps: Vec::new(),
                inflight: Vec::new(),
                orphan_backups: Vec::new(),
                recovery: Vec::new(),
                recovered: Vec::new(),
                swaps: BTreeMap::new(),
                swap_untitled: BTreeMap::new(),
                swap_writes: 0,
                swap_unsupported: false,
                swap_entries: Vec::new(),
                file_id_unique: true,
                owner_verdicts: BTreeMap::new(),
                write_during_read: BTreeMap::new(),
            }),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("MemFs の Mutex が壊れた")
    }

    fn now_time(&self, s: &mut State) -> FileTime {
        // 同じ ms の中の連続した書込も別の mtime になるよう、連番を ns に足す
        s.seq = s.seq.wrapping_add(1);
        let ms = self.clock.now().0;
        FileTime {
            secs: i64::try_from(ms / 1000).expect("試験の時計の秒は i64 に収まる"),
            nanos: ((ms % 1000) as u32) * 1_000_000 + s.seq % 1_000_000,
        }
    }

    // ---------- 準備と観測 ----------

    /// 次の `discard_swap` を、`until` に届く (か送り手が無くなる) まで応答させない (応答しない状態ディレクトリの再現)。
    ///
    /// # Panics
    ///
    /// 別のスレッドがこの `MemFs` を使っている間にパニックしていたとき。
    pub fn stall_discard_swap(&self, until: std::sync::mpsc::Receiver<()>) {
        *self.discard_stall.lock().expect("MemFs の Mutex が壊れた") = Some(until);
    }

    /// ファイルを作る (祖先のフォルダも作る)。既にあれば内容を置き換える (`set_file` と同じ)。
    pub fn add_file(&self, path: &str, data: &[u8]) {
        self.set_file(&FsPath::from(path), data);
    }

    /// 次に `path` を読んだ直後に、内容を `data` に書き換える (遅い書き手・同期ソフトが、読んでいる間に書いた。読んだ側は
    /// 書く前の内容を受け取る。07 §6 の RLD-3 の試験)。
    pub fn write_during_read(&self, path: &str, data: &[u8]) {
        self.write_other_during_read(path, path, data);
    }

    /// 次に `read` を読んだ直後に、ほかのファイル `write` を `data` にする (無ければ作る。読んでいる間に同じディレクトリに
    /// ファイルが増えた・変わった。07 §6 の RLD-3 の試験)。
    pub fn write_other_during_read(&self, read: &str, write: &str, data: &[u8]) {
        self.st()
            .write_during_read
            .insert(FsPath::from(read), (FsPath::from(write), data.to_vec()));
    }

    /// 読んだ直後の書込 (`write_during_read`) があれば当てる。
    fn apply_write_during_read(&self, s: &mut State, path: &FsPath) {
        let Some((target, data)) = s.write_during_read.remove(path) else {
            return;
        };
        self.put_file(s, &target, &data);
    }

    /// ディレクトリを作る (祖先も作る)。
    pub fn add_dir(&self, path: &str) {
        let mut s = self.st();
        Self::add_ancestors_and_self(&mut s, &FsPath::from(path));
    }

    fn add_ancestors_and_self(s: &mut State, path: &FsPath) {
        let mut cur = Some(path.clone());
        while let Some(p) = cur {
            cur = p.parent();
            s.dirs.insert(p);
        }
    }

    /// 外部からの変更: 内容と mtime を変える (`file_id` は保つ)。無ければ作る。
    pub fn set_file(&self, path: &FsPath, data: &[u8]) {
        let mut s = self.st();
        self.put_file(&mut s, path, data);
    }

    fn put_file(&self, s: &mut State, path: &FsPath, data: &[u8]) {
        let mtime = self.now_time(s);
        if let Some(parent) = path.parent() {
            Self::add_ancestors_and_self(s, &parent);
        }
        let (id, readonly, nlink) = match s.files.get(path) {
            Some(e) => (e.id, e.readonly, e.nlink),
            None => {
                s.next_id += 1;
                (s.next_id, false, 1)
            }
        };
        s.files.insert(
            path.clone(),
            Entry {
                data: data.to_vec(),
                mtime,
                readonly,
                id,
                nlink,
                fake_len: None,
            },
        );
    }

    /// ファイルを消す (外部からの削除。無ければ何もしない)。
    pub fn remove(&self, path: &FsPath) {
        self.st().files.remove(path);
    }

    /// `dir` をボリュームのマウント先とみなして外す (取り外し・未マウント・共有の不通の再現)。中のファイルとフォルダは見えなくなり、
    /// `replug` で戻る。
    pub fn unplug(&self, dir: &str, how: Unplugged) {
        let mut s = self.st();
        let dir = FsPath::from(dir);
        let inside = |p: &FsPath| p.as_path().starts_with(dir.as_path());
        let files = s.files.extract_if(.., |p, _| inside(p)).collect();
        let dirs = s.dirs.extract_if(.., |p| inside(p)).collect();
        if how != Unplugged::NoFolder {
            s.dirs.insert(dir.clone());
        }
        s.unplugged.push(UnpluggedVolume {
            dir,
            how,
            files,
            dirs,
        });
    }

    /// `unplug` で外したボリュームをすべて戻す。
    pub fn replug(&self) {
        let mut s = self.st();
        for v in std::mem::take(&mut s.unplugged) {
            s.files.extend(v.files);
            s.dirs.extend(v.dirs);
        }
    }

    /// `list_inflight` を失敗させる (状態ディレクトリの保存中フラグの置き場所を列挙できない)。
    pub fn set_inflight_unreadable(&self, on: bool) {
        self.st().inflight_unreadable = on;
    }

    /// 保存中フラグを積む (中断の痕跡の再現。`InflightRecord.flag` は `/state/inflight/…` のような任意のパス)。
    pub fn add_inflight(&self, record: InflightRecord) {
        self.st().inflight.push(record);
    }

    /// 孤児の事前バックアップを積む (`list_orphan_backups` が返す。`remove_file` で消える)。
    pub fn add_orphan_backup(&self, path: &str, partial: bool, len: u64) {
        self.st().orphan_backups.push(eve_core::OrphanBackup {
            path: FsPath::from(path),
            pid: 1,
            partial,
            len,
        });
    }

    /// 残っている孤児の事前バックアップのパス。
    pub fn orphan_backup_paths(&self) -> Vec<FsPath> {
        self.st()
            .orphan_backups
            .iter()
            .map(|o| o.path.clone())
            .collect()
    }

    /// 退避ディレクトリを積む (起動時の案内の再現)。`rescue` は「退避先に保存」の退避。
    pub fn add_recovery_dir(&self, path: &str, rescue: bool) {
        self.st().recovery.push(RecoveryDirEntry {
            path: FsPath::from(path),
            rescue,
        });
    }

    /// 「退避先に保存」で書いた本文 (書いた順)。
    pub fn recovery_written(&self) -> Vec<Vec<u8>> {
        self.st().recovered.iter().map(|(_, b)| b.clone()).collect()
    }

    /// 文書のスワップの本文 (無ければ `None`)。
    pub fn swap_of(&self, doc: eve_view::DocumentId) -> Option<Vec<u8>> {
        self.st()
            .swaps
            .values()
            .find(|(d, _)| *d == doc)
            .map(|(_, b)| b.clone())
    }

    /// 文書のスワップを書いたときのパス (`Some(None)` は無題)。
    pub fn swap_path_of(&self, doc: eve_view::DocumentId) -> Option<Option<FsPath>> {
        self.st()
            .swaps
            .iter()
            .find(|(_, (d, _))| *d == doc)
            .map(|(k, _)| k.0.clone())
    }

    /// 文書の最後に書いたスワップの `untitled_name` (書いていなければ `None`)。
    pub fn swap_untitled_name_of(&self, doc: eve_view::DocumentId) -> Option<Option<String>> {
        self.st().swap_untitled.get(&doc).cloned()
    }

    /// 残っているスワップの数。
    pub fn swap_count(&self) -> usize {
        self.st().swaps.len()
    }

    /// `write_swap` が成功した回数 (書出しの間隔の検査用)。
    pub fn swap_writes(&self) -> u32 {
        self.st().swap_writes
    }

    /// スワップを実装していない Port のふりをする (`write_swap` / `discard_swap` が `Unsupported`)。
    pub fn set_swap_unsupported(&self, on: bool) {
        self.st().swap_unsupported = on;
    }

    /// 他のプロセスが残したスワップを積む (復旧の探索の再現)。`body` が `None` なら本文を読めない (`read_swap` が失敗する)。
    /// manifest の `encoding` (`SwapEntry.encoding`) が `None` なら、本文の文字コードを入れる (実際の走査と同じく、manifest
    /// の文字コードは本文の文字コード)。
    pub fn add_swap_entry(&self, entry: eve_core::SwapEntry, body: Option<eve_core::SwapBody>) {
        let mut entry = entry;
        if entry.encoding.is_none() {
            entry.encoding = body.as_ref().map(|b| b.encoding);
        }
        self.st().swap_entries.push((entry, body));
    }

    /// 残っている他のプロセスのスワップ (消した後の確認用)。
    pub fn swap_entries(&self) -> Vec<eve_core::SwapEntry> {
        self.st()
            .swap_entries
            .iter()
            .map(|(e, _)| e.clone())
            .collect()
    }

    /// 残っている保存中フラグ。
    pub fn inflight_records(&self) -> Vec<InflightRecord> {
        self.st().inflight.clone()
    }

    /// 置いてあるファイルのパス (昇順)。
    pub fn paths(&self) -> Vec<String> {
        self.st().files.keys().map(FsPath::display).collect()
    }

    /// ファイルの内容。無ければ `None`。
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.st()
            .files
            .get(&FsPath::from(path))
            .map(|e| e.data.clone())
    }

    /// ファイルの今の `FileStamp` (ハッシュなし)。無ければ `None`。
    pub fn stamp(&self, path: &str) -> Option<FileStamp> {
        let s = self.st();
        s.files
            .get(&FsPath::from(path))
            .map(|e| FileStamp::from_meta(&meta_of(e), None))
    }

    /// ファイルまたはディレクトリがあるか。
    pub fn exists(&self, path: &str) -> bool {
        let s = self.st();
        let p = FsPath::from(path);
        s.files.contains_key(&p) || s.dirs.contains(&p)
    }

    /// 読み取り専用の属性を付け外しする (無いパスは何もしない)。
    pub fn set_readonly(&self, path: &str, readonly: bool) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.readonly = readonly;
        }
    }

    /// シンボリックリンクを置く。開く・保存はリンク先を対象にする (リンク先が無ければダングリング)。ディレクトリを指すリンクは、
    /// `metadata` がディレクトリ (リンクの情報つき) を、`canonicalize` がリンク先を返す (`read_dir` は辿って列挙する)。
    pub fn add_link(&self, link: &str, target: &str) {
        self.st()
            .links
            .insert(FsPath::from(link), FsPath::from(target));
    }

    /// FIFO・ソケット・デバイスの代わりを置く (祖先のフォルダも作る)。`read_dir` は `EntryKind::Other` で返す。
    pub fn add_special(&self, path: &str) {
        let mut s = self.st();
        let p = FsPath::from(path);
        if let Some(parent) = p.parent() {
            Self::add_ancestors_and_self(&mut s, &parent);
        }
        s.specials.insert(p);
    }

    /// `dir` の下のファイルを、ネットワークの FS (`FsKind::Network`) の上のものとして `metadata` に出す (監視しない FS の
    /// 縮退の試験、03 §9.5.1 の WATCH-2)。
    pub fn set_network_dir(&self, dir: &str) {
        self.st().network_dirs.insert(FsPath::from(dir));
    }

    /// 呼び戻しの属性 (`OneDrive` のオンライン専用など) を付け外しする。`read_dir` の `offline` と、ファイルの `metadata` の
    /// `offline` に出る。
    pub fn set_offline(&self, path: &str, offline: bool) {
        let mut s = self.st();
        let p = FsPath::from(path);
        if offline {
            s.offline.insert(p);
        } else {
            s.offline.remove(&p);
        }
    }

    /// 偽の所有者 (09 §3.4 の `FakePathsOwner`、07 §12.1): `path` (ディレクトリかファイル) を、`read_checked` の判定で
    /// `verdict` の理由で落とす (`NotOwner`・`OthersCanWrite`・`Unknown`)。`None` で印を外す (通す)。
    /// `read_checked` の `safe_dirs` の下 (リンクを辿った後のパスで比べる) では印を見ない。リンク・ディレクトリ・FIFO の
    /// 代わりは印に依らず `NotRegular`。
    pub fn set_owner_verdict(&self, path: &str, verdict: Option<OwnerVerdict>) {
        let mut s = self.st();
        let p = FsPath::from(path);
        match verdict {
            Some(v) => s.owner_verdicts.insert(p, v),
            None => s.owner_verdicts.remove(&p),
        };
    }

    /// ディレクトリを列挙できなくする (`read_dir` が `PermissionDenied`)。`false` で戻す。
    pub fn set_unreadable(&self, dir: &str, unreadable: bool) {
        let mut s = self.st();
        let p = FsPath::from(dir);
        if unreadable {
            s.unreadable.insert(p);
        } else {
            s.unreadable.remove(&p);
        }
    }

    /// `dir` の列挙を、`after` 個の項目を返した後に失敗させる (SMB の切断・NFS の `ESTALE` の再現。`read_dir` は
    /// そこまでの項目で `incomplete` を返す)。項目が `after` 個以下なら失敗しない。`None` で戻す。
    pub fn set_read_dir_fail_after(&self, dir: &str, after: Option<usize>) {
        let mut s = self.st();
        let p = FsPath::from(dir);
        match after {
            Some(n) => {
                s.read_dir_fail_after.insert(p, n);
            }
            None => {
                s.read_dir_fail_after.remove(&p);
            }
        }
    }

    /// ハードリンクを作る: `link` に `existing` と同じ `file_id` の項目を置き、両方の `nlink` を 1 つ増やす (同じファイルの
    /// 判定の試験用。内容は作った時点の写しで、その後の書込は共有しない)。`existing` が無ければ何もしない。
    pub fn add_hardlink(&self, link: &str, existing: &str) {
        let mut s = self.st();
        let Some(e) = s.files.get_mut(&FsPath::from(existing)) else {
            return;
        };
        e.nlink += 1;
        let copy = Entry {
            data: e.data.clone(),
            mtime: e.mtime,
            readonly: e.readonly,
            id: e.id,
            nlink: e.nlink,
            fake_len: e.fake_len,
        };
        let link = FsPath::from(link);
        if let Some(parent) = link.parent() {
            Self::add_ancestors_and_self(&mut s, &parent);
        }
        s.files.insert(link, copy);
    }

    /// ファイルの識別 (`FileId.index`。ボリュームは常に 1) を決める (識別の使い回しの試験用。無いパスは何もしない)。
    pub fn set_file_id(&self, path: &str, index: u128) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.id = index;
        }
    }

    /// ファイルの識別 (`FileId.index`)。無いパスは `None`。
    pub fn file_id_of(&self, path: &str) -> Option<u128> {
        self.st().files.get(&FsPath::from(path)).map(|e| e.id)
    }

    /// `metadata` が返す `file_id_unique` を決める (`false` で、`file_id` を同じファイルの判定に使えない FS のふりをする)。
    pub fn set_file_id_unique(&self, unique: bool) {
        self.st().file_id_unique = unique;
    }

    /// ハードリンク数を決める (`HardlinkPolicy` の試験用。無いパスは何もしない)。
    pub fn set_nlink(&self, path: &str, nlink: u32) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.nlink = nlink;
        }
    }

    /// 内容を差し替える。更新時刻・長さ・`file_id` は変えない (mtime の分解能の内の書き換えを再現する)。
    /// 長さが変わるときは、長さだけは新しい内容になる (長さを同じにしたいときは同じ長さの内容を渡す)。
    pub fn set_data_keep_mtime(&self, path: &str, data: &[u8]) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.data = data.to_vec();
        }
    }

    /// 次の保存の成功に `warnings` を付ける (保存は成功のまま。`SaveReport.warnings` の扱いを試す)。
    pub fn warn_next(&self, warnings: Vec<eve_core::SaveWarning>) {
        self.st().warn_next = warnings;
    }

    /// 次の `write_in_place` の、最初のチャンクを受け取った後 (チャンクが無ければ書き終える前) に、渡された `CancelToken` を
    /// 立てる (元のファイルに書き始めた後に届いた取消しの再現。05 §4.4 手順 6)。次の 1 回だけで、書く前に失敗しても使い終える。
    pub fn cancel_next_write_in_place(&self) {
        self.st().cancel_in_place = true;
    }

    /// 内容を変えずに更新時刻だけを `secs` 秒進める (同期ソフト・ウイルス対策による mtime だけの更新を再現する)。
    pub fn bump_mtime(&self, path: &str, secs: i64) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.mtime.secs += secs;
        }
    }

    /// `metadata` が返す長さを偽る (FR-127 の 512 MiB の警告を、巨大な中身を作らずに試す)。`None` で戻す。
    pub fn set_fake_len(&self, path: &str, len: Option<u64>) {
        if let Some(e) = self.st().files.get_mut(&FsPath::from(path)) {
            e.fake_len = len;
        }
    }

    /// 読込のチャンクの大きさ (バイト。既定は 1 MiB、0 は 1 に切り上げる)。
    pub fn set_chunk_size(&self, bytes: usize) {
        self.st().chunk_size = bytes.max(1);
    }

    /// 遅い読込: 読込のチャンクを 1 つ返すたびに `clock` を `per_chunk` だけ進める (`None` で戻す)。読込ジョブの時間の
    /// 条件 (先行表示の 200 ms、03 §9.2.1) を、チャンクの区切りに合わせて跨がせる。
    pub fn set_read_delay(&self, delay: Option<(ManualClock, Millis)>) {
        self.st().read_delay = delay;
    }

    // ---------- 障害注入 ----------

    /// `op` の次の 1 回を `kind` で失敗させる (何度も呼べば順に消費する)。
    pub fn fail_next(&self, op: FsOp, kind: FsErrorKind) {
        self.st().fail_next.push((op, kind, None));
    }

    /// `fail_next` の詳細つき版 (`kind` だけでは出し分けられないメッセージを試す。例: `Other` + `NewFileUnsupported`)。
    pub fn fail_next_with(&self, op: FsOp, kind: FsErrorKind, detail: FsErrorDetail) {
        self.st().fail_next.push((op, kind, Some(detail)));
    }

    /// `fail_next` で仕掛けて、まだ起きていない失敗を取り消す。
    pub fn clear_fail_next(&self) {
        self.st().fail_next.clear();
    }

    /// `op` を `k` 回 `Busy` で失敗させてから成功させる。
    pub fn busy_times(&self, op: FsOp, k: u32) {
        self.st().busy.insert(op, k);
    }

    /// `write_atomic` の `step` で 1 回失敗させる。保存先は元のまま。
    /// `DirFsync` だけは置換の後なので、保存先は新しい内容になる (`Err` は返る)。
    pub fn fail_step(&self, step: WriteStep, kind: FsErrorKind) {
        self.st().fail_step.push((step, kind));
    }

    /// 1 回の `write_atomic` で `n` バイトを超えて書くと `DiskFull` にする (`None` で解除)。
    pub fn disk_full_after(&self, n: Option<u64>) {
        self.st().disk_full_after = n;
    }

    /// `open_read` の読込が `n` バイトを読んだ後に失敗する (`None` で解除)。
    pub fn read_fail_after(&self, n: Option<u64>) {
        self.st().read_fail_after = n;
    }

    /// 直近の `write_atomic` が到達したステップ。
    pub fn steps(&self) -> Vec<WriteStep> {
        self.st().steps.clone()
    }
}

fn meta_of(e: &Entry) -> FileMeta {
    FileMeta {
        kind: FileKind::File,
        len: e.fake_len.unwrap_or(e.data.len() as u64),
        mtime: e.mtime,
        readonly: e.readonly,
        file_id: Some(FileId {
            volume: 1,
            index: e.id,
        }),
        nlink: e.nlink,
        link: None,
        fs_kind: FsKind::Local,
        owner_is_me: Some(true),
        offline: false,
        file_id_unique: true,
    }
}

fn dir_meta() -> FileMeta {
    FileMeta {
        kind: FileKind::Dir,
        len: 0,
        mtime: FileTime::default(),
        readonly: false,
        file_id: None,
        nlink: 1,
        link: None,
        fs_kind: FsKind::Local,
        owner_is_me: Some(true),
        offline: false,
        file_id_unique: false,
    }
}

fn dir_exists(s: &State, dir: &FsPath) -> bool {
    s.dirs.contains(dir) || dir.parent().is_none()
}

fn not_found(s: &State, path: &FsPath) -> FsError {
    if let Some(target) = s.links.get(path) {
        return FsError::with_detail(
            FsErrorKind::NotFound,
            FsErrorDetail::DanglingLink {
                target: target.clone(),
            },
        );
    }
    match path.parent() {
        Some(dir) if !dir_exists(s, &dir) => {
            FsError::with_detail(FsErrorKind::NotFound, FsErrorDetail::ParentMissing { dir })
        }
        _ => FsError::new(FsErrorKind::NotFound),
    }
}

/// リンクならリンク先が在るときだけリンク先 (ダングリングはリンク自身のまま。`not_found` が詳細を付ける)。
fn link_target(s: &State, path: &FsPath) -> FsPath {
    match s.links.get(path) {
        Some(t) if s.files.contains_key(t) => t.clone(),
        _ => path.clone(),
    }
}

/// 注入された失敗を 1 つ消費する (`Busy` の k 回が先)。
fn injected(s: &mut State, op: FsOp) -> Result<(), FsError> {
    if let Some(k) = s.busy.get_mut(&op)
        && *k > 0
    {
        *k -= 1;
        return Err(FsError::new(FsErrorKind::Busy));
    }
    if let Some(i) = s.fail_next.iter().position(|(o, _, _)| *o == op) {
        let (_, kind, detail) = s.fail_next.remove(i);
        return Err(FsError {
            kind,
            detail,
            source: None,
        });
    }
    Ok(())
}

fn step(s: &mut State, st: WriteStep) -> Result<(), FsError> {
    s.steps.push(st);
    if let Some(i) = s.fail_step.iter().position(|(x, _)| *x == st) {
        return Err(FsError::new(s.fail_step.remove(i).1));
    }
    Ok(())
}

/// 状態ファイル (`read_state_file` など) を置く場所。`FixedPaths::default()` の `state_dir` と同じ。
pub const MEMFS_STATE_DIR: &str = "/evo/state";

impl FileSystem for MemFs {
    fn read_state_file(&self, name: &str) -> Result<Vec<u8>, FsError> {
        self.read(&format!("{MEMFS_STATE_DIR}/{name}"))
            .ok_or_else(|| FsError::new(FsErrorKind::NotFound))
    }

    fn write_state_file(&self, name: &str, data: &[u8]) -> Result<(), FsError> {
        self.set_file(
            &FsPath::from(format!("{MEMFS_STATE_DIR}/{name}").as_str()),
            data,
        );
        Ok(())
    }

    fn set_aside_state_file(&self, name: &str) -> Result<(), FsError> {
        let from = FsPath::from(format!("{MEMFS_STATE_DIR}/{name}").as_str());
        let data = self
            .st()
            .files
            .remove(&from)
            .map(|e| e.data)
            .ok_or_else(|| FsError::new(FsErrorKind::NotFound))?;
        let ts = self.clock.now().0;
        self.set_file(
            &FsPath::from(format!("{MEMFS_STATE_DIR}/{name}.unsupported-{ts}").as_str()),
            &data,
        );
        Ok(())
    }

    fn list_recovery_dirs(&self) -> Result<Vec<RecoveryDirEntry>, FsError> {
        Ok(self.st().recovery.clone())
    }

    /// 退避先に保存: `/s/recovery/rescue/<n>` に本文を持つ (テストは `recovery_written` で読む)。
    fn write_recovery(&self, doc: &eve_core::DocSnapshot) -> Result<FsPath, FsError> {
        let mut s = self.st();
        injected(&mut s, FsOp::WriteRecovery)?;
        let dir = FsPath::from(format!("/s/recovery/rescue/{}", s.recovered.len() + 1).as_str());
        let body = doc.to_vec();
        // 書いたディレクトリは在る (02 §4.5。契約試験が `metadata` で確かめる)
        Self::add_ancestors_and_self(&mut s, &dir);
        s.recovered.push((dir.clone(), body));
        Ok(dir)
    }

    fn list_swaps(&self) -> Result<Vec<eve_core::SwapEntry>, FsError> {
        Ok(self.swap_entries())
    }

    fn read_swap(&self, entry: &eve_core::SwapEntry) -> Result<eve_core::SwapBody, FsError> {
        let s = self.st();
        s.swap_entries
            .iter()
            .find(|(e, _)| e.dir == entry.dir)
            .and_then(|(_, b)| b.clone())
            .ok_or_else(|| FsError::new(FsErrorKind::NotFound))
    }

    fn remove_swap(&self, entry: &eve_core::SwapEntry) -> Result<(), FsError> {
        let mut s = self.st();
        if s.swap_unsupported {
            return Err(FsError::new(FsErrorKind::Unsupported));
        }
        s.swap_entries.retain(|(e, _)| e.dir != entry.dir);
        Ok(())
    }

    fn write_swap(&self, doc: &eve_core::DocSnapshot) -> Result<(), FsError> {
        let mut s = self.st();
        if s.swap_unsupported {
            return Err(FsError::new(FsErrorKind::Unsupported));
        }
        injected(&mut s, FsOp::WriteSwap)?;
        s.swaps.insert(
            swap_key(doc.path.as_ref(), doc.doc),
            (doc.doc, doc.to_vec()),
        );
        s.swap_untitled.insert(doc.doc, doc.untitled_name.clone());
        s.swap_writes += 1;
        Ok(())
    }

    fn discard_swap(
        &self,
        doc: eve_view::DocumentId,
        path: Option<&FsPath>,
    ) -> Result<(), FsError> {
        let stall = self.discard_stall.lock().ok().and_then(|mut s| s.take());
        if let Some(until) = stall {
            let _ = until.recv();
        }
        let mut s = self.st();
        if s.swap_unsupported {
            return Err(FsError::new(FsErrorKind::Unsupported));
        }
        injected(&mut s, FsOp::DiscardSwap)?;
        s.swaps.remove(&swap_key(path, doc));
        Ok(())
    }

    fn inflight_for(&self, path: &FsPath) -> Result<Vec<InflightRecord>, FsError> {
        let s = self.st();
        Ok(s.inflight
            .iter()
            .filter(|r| &r.target == path)
            .cloned()
            .collect())
    }

    fn rename_no_replace(&self, from: &FsPath, to: &FsPath) -> Result<(), FsError> {
        let mut s = self.st();
        if s.files.contains_key(to) {
            return Err(FsError::new(FsErrorKind::Other));
        }
        match s.files.remove(from) {
            Some(e) => {
                s.files.insert(to.clone(), e);
                Ok(())
            }
            None => Err(FsError::new(FsErrorKind::NotFound)),
        }
    }

    fn list_inflight(&self) -> Result<Vec<InflightRecord>, FsError> {
        let s = self.st();
        if s.inflight_unreadable {
            return Err(FsError::new(FsErrorKind::PermissionDenied));
        }
        Ok(s.inflight.clone())
    }

    fn list_orphan_backups(&self) -> Result<Vec<eve_core::OrphanBackup>, FsError> {
        Ok(self.st().orphan_backups.clone())
    }

    fn remove_file(&self, path: &FsPath) -> Result<(), FsError> {
        let mut s = self.st();
        let n = s.orphan_backups.len();
        s.orphan_backups.retain(|o| &o.path != path);
        if s.orphan_backups.len() != n {
            return Ok(());
        }
        // 保存中フラグのファイル、または通常のファイル
        let before = s.inflight.len();
        s.inflight.retain(|r| &r.flag != path);
        if s.inflight.len() != before || s.files.remove(path).is_some() {
            Ok(())
        } else {
            Err(FsError::new(FsErrorKind::NotFound))
        }
    }

    fn metadata(&self, path: &FsPath) -> Result<FileMeta, FsError> {
        let mut s = self.st();
        injected(&mut s, FsOp::Metadata)?;
        if s.unplugged
            .iter()
            .any(|v| v.how == Unplugged::IoError && path.as_path().starts_with(v.dir.as_path()))
        {
            return Err(FsError::new(FsErrorKind::Other));
        }
        let path = &link_target(&s, path);
        if let Some(e) = s.files.get(path) {
            let network = s
                .network_dirs
                .iter()
                .any(|d| path.as_path().starts_with(d.as_path()));
            return Ok(FileMeta {
                file_id_unique: s.file_id_unique,
                offline: s.offline.contains(path),
                fs_kind: if network {
                    FsKind::Network
                } else {
                    FsKind::Local
                },
                ..meta_of(e)
            });
        }
        if s.dirs.contains(path) {
            return Ok(dir_meta());
        }
        if s.specials.contains(path) {
            return Ok(FileMeta {
                kind: FileKind::Other,
                ..dir_meta()
            });
        }
        // ディレクトリを指すリンク (ワークスペースの走査の `follow_symlinks`、03 §12.7.2 の 4): 辿った先の種類とリンクの情報
        if let Some(t) = s.links.get(path)
            && s.dirs.contains(t)
        {
            return Ok(FileMeta {
                link: Some(LinkInfo {
                    kind: LinkKind::Symlink,
                    target: Some(t.clone()),
                    dangling: false,
                }),
                ..dir_meta()
            });
        }
        Err(not_found(&s, path))
    }

    fn list_dir_names(&self, dir: &FsPath) -> Result<Vec<String>, FsError> {
        let s = self.st();
        let in_dir = |p: &FsPath| p.as_path().parent() == Some(dir.as_path());
        if !s.dirs.contains(dir) && !s.files.keys().any(in_dir) {
            return Err(not_found(&s, dir));
        }
        let child = |p: &FsPath| {
            (p.as_path().parent() == Some(dir.as_path()))
                .then(|| p.as_path().file_name()?.to_str().map(str::to_owned))
                .flatten()
        };
        Ok(s.files
            .keys()
            .chain(s.dirs.iter())
            .filter_map(child)
            .collect())
    }

    fn read_dir(&self, dir: &FsPath, max_entries: usize) -> Result<DirListing, FsError> {
        let mut s = self.st();
        injected(&mut s, FsOp::ReadDir)?;
        // リンクは辿る (OS の列挙と同じ)。ダングリングなら NotFound + DanglingLink (02 §4.5 の read_dir の注)
        let dir = match s.links.get(dir) {
            Some(t)
                if !dir_exists(&s, t) && !s.files.contains_key(t) && !s.specials.contains(t) =>
            {
                return Err(FsError::with_detail(
                    FsErrorKind::NotFound,
                    FsErrorDetail::DanglingLink { target: t.clone() },
                ));
            }
            Some(t) => t.clone(),
            None => dir.clone(),
        };
        // ディレクトリでない (ファイルを指すリンクを含む)
        if s.files.contains_key(&dir) || s.specials.contains(&dir) {
            return Err(FsError::new(FsErrorKind::InvalidPath));
        }
        // 無いディレクトリの NotFound は detail を付けない (親の有無を言わない)
        if !dir_exists(&s, &dir) {
            return Err(FsError::new(FsErrorKind::NotFound));
        }
        if s.unreadable.contains(&dir) {
            return Err(FsError::new(FsErrorKind::PermissionDenied));
        }
        let name = |p: &FsPath| {
            (p.as_path().parent() == Some(dir.as_path()))
                .then(|| p.as_path().file_name().map(std::ffi::OsStr::to_os_string))
                .flatten()
        };
        // 同じパスが複数の集合にあれば、後に入れたもの (リンク > その他 > ファイル > ディレクトリ) を採る
        let mut found: BTreeMap<std::ffi::OsString, (EntryKind, Option<u64>)> = BTreeMap::new();
        for p in &s.dirs {
            if let Some(n) = name(p) {
                found.insert(n, (EntryKind::Dir, None));
            }
        }
        for (p, e) in &s.files {
            if let Some(n) = name(p) {
                found.insert(n, (EntryKind::File, Some(meta_of(e).len)));
            }
        }
        for p in &s.specials {
            if let Some(n) = name(p) {
                found.insert(n, (EntryKind::Other, None));
            }
        }
        for p in s.links.keys() {
            if let Some(n) = name(p) {
                found.insert(n, (EntryKind::Symlink, None));
            }
        }
        // 名前の逆順に返す (OS の並びは決まらない。並べるのは呼ぶ側で、その試験が並びに頼らないように)
        let all: Vec<_> = found.into_iter().rev().collect();
        let fail_at = s
            .read_dir_fail_after
            .get(&dir)
            .copied()
            .filter(|&n| n < all.len());
        let mut listing = DirListing::default();
        for (i, (name, (kind, len))) in all.into_iter().enumerate() {
            // 列挙そのものの途中の失敗 (実 FS と同じく、打ち切りより先に見る)
            if Some(i) == fail_at {
                listing.incomplete = true;
                break;
            }
            if listing.entries.len() == max_entries {
                listing.truncated = true;
                break;
            }
            let offline = s.offline.contains(&dir.join(&name));
            listing.entries.push(DirEntry {
                name,
                kind,
                len,
                offline,
            });
        }
        Ok(listing)
    }

    fn read_checked(
        &self,
        dir: &FsPath,
        name: &std::ffi::OsStr,
        max_len: u64,
        safe_dirs: &[FsPath],
        links: DirLinks,
    ) -> Result<CheckedRead, FsError> {
        use std::path::Component;
        let mut s = self.st();
        injected(&mut s, FsOp::ReadChecked)?;
        let invalid = || Err(FsError::new(FsErrorKind::InvalidPath));
        // Windows で Win32 の正規化が落とす・別に読む形 (末尾の `.`・空白、`:`) は受け付けない (実 FS と同じ規則)
        let bad_win =
            |s: &str| cfg!(windows) && (s.ends_with('.') || s.ends_with(' ') || s.contains(':'));
        // 1 つの名前だけ (Windows は `\` も区切り)
        let bad = |c: char| c == '/' || c == '\0' || (cfg!(windows) && c == '\\');
        match name.to_str() {
            Some(n)
                if !n.is_empty() && n != "." && n != ".." && !n.contains(bad) && !bad_win(n) => {}
            _ => return invalid(),
        }
        let comps: Vec<Component<'_>> = dir.as_path().components().collect();
        if comps.iter().any(|c| match c {
            Component::ParentDir => true,
            Component::Normal(n) => bad_win(&n.to_string_lossy()),
            _ => false,
        }) {
            return invalid();
        }
        let rejected = |what, verdict| Ok(CheckedRead::Rejected { what, verdict });
        let dir = match links {
            // ディレクトリのリンクは辿る (1 段)
            DirLinks::Follow => s.links.get(dir).cloned().unwrap_or_else(|| dir.clone()),
            // 最後の `.eve` (大文字小文字を区別しない) から `dir` までの要素はリンクを辿らない
            DirLinks::NoFollowFromEve => {
                let is_eve = |c: &Component<'_>| {
                    matches!(c, Component::Normal(n)
                        if n.to_str().is_some_and(|n| n.eq_ignore_ascii_case(WORKSPACE_CONFIG_DIR)))
                };
                let Some(i) = comps.iter().rposition(is_eve) else {
                    return invalid();
                };
                // `.eve` より上はリンクを辿る (1 段)
                let base = FsPath::new(comps[..i].iter().collect::<std::path::PathBuf>());
                let mut cur = s.links.get(&base).cloned().unwrap_or(base);
                for c in &comps[i..] {
                    cur = cur.join(c.as_os_str());
                    if s.links.contains_key(&cur) {
                        return rejected(CheckedObject::Dir, OwnerVerdict::NotRegular);
                    }
                }
                cur
            }
        };
        // 無い・ディレクトリでない (`.eve` がファイル) なら、その中のファイルは無い
        if !dir_exists(&s, &dir) || s.files.contains_key(&dir) || s.specials.contains(&dir) {
            return Ok(CheckedRead::Missing);
        }
        if s.unreadable.contains(&dir) {
            return Err(FsError::new(FsErrorKind::PermissionDenied));
        }
        let path = dir.join(name);
        let entry = s.files.get(&path);
        let not_regular =
            s.links.contains_key(&path) || s.dirs.contains(&path) || s.specials.contains(&path);
        // 無ければディレクトリの判定に依らず Missing (診断を出さない)
        if entry.is_none() && !not_regular {
            return Ok(CheckedRead::Missing);
        }
        // 安全な場所の下か (リンクを辿った後のディレクトリで比べる。実 FS の最終のパスと同じ)。相対のパスと空のパスは
        // 比べない (実 FS の `is_absolute` に当たる。MemFs のパスはどの OS でも `/` から始まる形なので `has_root` で見る)
        let check = !safe_dirs.iter().any(|sd| {
            let sd = sd.as_path();
            sd.has_root() && dir.as_path().starts_with(sd)
        });
        if check && let Some(v) = s.owner_verdicts.get(&dir) {
            return rejected(CheckedObject::Dir, v.clone());
        }
        let Some(e) = entry.filter(|_| !not_regular) else {
            return rejected(CheckedObject::File, OwnerVerdict::NotRegular);
        };
        if check && let Some(v) = s.owner_verdicts.get(&path) {
            return rejected(CheckedObject::File, v.clone());
        }
        if e.data.len() as u64 > max_len {
            return Ok(CheckedRead::TooLarge);
        }
        let bytes = e.data.clone();
        self.apply_write_during_read(&mut s, &path);
        Ok(CheckedRead::Read { bytes })
    }

    fn canonicalize(&self, path: &FsPath) -> Result<FsPath, FsError> {
        let mut s = self.st();
        injected(&mut s, FsOp::Canonicalize)?;
        // シンボリックリンクは、リンク先が在ればリンク先にする (05 §3.3。ファイルを指すリンクも、ディレクトリを指すリンクも
        // 辿る。ダングリングは `not_found` が詳細を付ける)。同じファイルの判定 (03 §12.7.6) とワークスペースの走査が使う
        let target = match s.links.get(path) {
            Some(t) if s.dirs.contains(t) => t.clone(),
            _ => link_target(&s, path),
        };
        if s.files.contains_key(&target) || s.dirs.contains(&target) {
            Ok(target)
        } else {
            Err(not_found(&s, path))
        }
    }

    fn open_read(&self, path: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
        let mut s = self.st();
        injected(&mut s, FsOp::OpenRead)?;
        let path = &link_target(&s, path);
        match s.files.get(path) {
            Some(e) => {
                let reader = MemReader {
                    data: e.data.clone(),
                    pos: 0,
                    chunk: s.chunk_size,
                    fail_after: s.read_fail_after,
                    delay: s.read_delay.clone(),
                };
                self.apply_write_during_read(&mut s, path);
                Ok(Box::new(reader))
            }
            None if s.dirs.contains(path) || s.specials.contains(path) => Err(
                FsError::with_detail(FsErrorKind::InvalidPath, FsErrorDetail::NotAFile),
            ),
            None => Err(not_found(&s, path)),
        }
    }

    fn write_atomic(
        &self,
        path: &FsPath,
        data: &mut dyn ReadChunks,
        opts: &SaveOptions,
    ) -> Result<SaveReport, FsError> {
        let mut s = self.st();
        s.steps.clear();
        if let Err(e) = injected(&mut s, FsOp::WriteAtomic) {
            // 置換の途中の失敗: 元のファイルは元の名前に無く、退避名にある
            if let FsErrorKind::ReplacedMovedToBackup { backup } = &e.kind
                && let Some(entry) = s.files.remove(path)
            {
                s.files.insert(backup.clone(), entry);
            }
            // 置換に失敗し、元のファイルが無傷と確かめられない (空のファイルだけが残った場合を含む): 内容が失われた場合を模す
            if matches!(
                e.detail,
                Some(FsErrorDetail::TargetUncertain | FsErrorDetail::EmptyFileLeft { .. })
            ) {
                s.files.remove(path);
            }
            return Err(e);
        }
        // シンボリックリンクはリンク先に書く。ダングリングは確認を経た保存 (`create_link_target`) だけがリンク先を作る
        let path = &match s.links.get(path).cloned() {
            Some(t) if s.files.contains_key(&t) || opts.create_link_target => t,
            Some(_) => return Err(not_found(&s, path)),
            None => path.clone(),
        };

        if let Some(dir) = path.parent()
            && !dir_exists(&s, &dir)
        {
            return Err(FsError::with_detail(
                FsErrorKind::NotFound,
                FsErrorDetail::ParentMissing { dir },
            ));
        }
        if s.dirs.contains(path) {
            return Err(FsError::with_detail(
                FsErrorKind::InvalidPath,
                FsErrorDetail::NotAFile,
            ));
        }
        let existing = s.files.get(path).cloned();
        let current = existing
            .as_ref()
            .map(|e| FileStamp::from_meta(&meta_of(e), None));
        let conflict = FsError::conflict;
        match (opts.expected, &current) {
            (Expect::Absent, Some(_)) => return Err(conflict(current)),
            (Expect::Stamp(_), None) => return Err(conflict(None)),
            (Expect::Stamp(want), Some(have)) if !stamp_matches(&want, have) => {
                return Err(conflict(current));
            }
            _ => {}
        }
        if let Some(e) = &existing {
            // 「読み取り専用を解除して保存」なら書き、属性は保つ (05 §4.2 の手順 5b)
            if e.readonly && !opts.clear_readonly {
                return Err(FsError::new(FsErrorKind::PermissionDenied));
            }
            if e.nlink > 1 && opts.hardlink == HardlinkPolicy::Ask {
                return Err(FsError::with_detail(
                    FsErrorKind::AtomicUnsupported,
                    FsErrorDetail::Hardlink { nlink: e.nlink },
                ));
            }
        }

        step(&mut s, WriteStep::CreateTemp)?;
        step(&mut s, WriteStep::WriteData)?;
        let mut buf: Vec<u8> = Vec::new();
        loop {
            match data.next_chunk() {
                Ok(Some(chunk)) => {
                    if s.disk_full_after
                        .is_some_and(|n| (buf.len() + chunk.len()) as u64 > n)
                    {
                        return Err(FsError::new(FsErrorKind::DiskFull));
                    }
                    buf.extend_from_slice(chunk);
                }
                Ok(None) => break,
                // 供給側の失敗: 一時ファイルは消え、元ファイルは無傷。`Io` は中の FsError のまま (02 §4.5、実 FS と同じ)
                Err(ChunkError::Io(e)) => return Err(e),
                Err(_) => return Err(FsError::new(FsErrorKind::SourceFailed)),
            }
        }
        if opts.fsync != FsyncLevel::None {
            step(&mut s, WriteStep::Fsync)?;
        }
        step(&mut s, WriteStep::Replace)?;
        let mtime = self.now_time(&mut s);
        s.next_id += 1;
        let entry = Entry {
            data: buf,
            mtime,
            // 置換は読み取り専用属性を保つ (05 §4.1 の手順 4 / 5b)
            readonly: existing.as_ref().is_some_and(|e| e.readonly),
            id: s.next_id,
            nlink: 1,
            fake_len: None,
        };
        let new_stamp = FileStamp::from_meta(&meta_of(&entry), None);
        s.files.insert(path.clone(), entry);
        // 6. ディレクトリの fsync: `Full` / `FileOnly` のとき (05 §4.1 手順 6。Unix の実装と同じ)
        if opts.fsync != FsyncLevel::None {
            step(&mut s, WriteStep::DirFsync)?;
        }
        let method = if existing.is_some() {
            SaveMethod::Atomic
        } else {
            SaveMethod::NewFile
        };
        Ok(SaveReport {
            method,
            new_stamp,
            warnings: std::mem::take(&mut s.warn_next),
        })
    }

    /// 直接上書き: 既存のファイルの内容をその場で置き換える (`file_id` と `nlink` は保つ)。バックアップは持たない。
    /// 取消しは書き始める前だけ見る。書き始めた後に供給が失敗したら、実物と同じく書きかけにして `InPlaceFailed` を返す。
    /// 供給された内容の長さが `len` と違えば、何も書かずに `InPlaceFailed` を返す。
    /// (`fail_next(WriteInPlace, BackupFailed)` で事前バックアップの失敗を注入できる。`InPlaceFailed` を注入すると、元の内容の
    /// 前半だけが残る)。
    fn write_in_place(
        &self,
        path: &FsPath,
        data: &mut dyn ReadChunks,
        len: u64,
        opts: &SaveOptions,
        cancel: &eve_core::CancelToken,
    ) -> Result<SaveReport, FsError> {
        let mut s = self.st();
        let mut cancel_mid = std::mem::take(&mut s.cancel_in_place);
        if cancel.is_cancelled() {
            return Err(FsError::new(FsErrorKind::SourceFailed));
        }
        if let Err(e) = injected(&mut s, FsOp::WriteInPlace) {
            // 上書きの途中の失敗: 元のファイルは途中まで書き換わっている (前半だけが残った形にする)
            if matches!(e.kind, FsErrorKind::InPlaceFailed { .. }) {
                let mtime = self.now_time(&mut s);
                if let Some(entry) = s.files.get_mut(path) {
                    entry.data.truncate(entry.data.len() / 2);
                    entry.mtime = mtime;
                }
            }
            return Err(e);
        }
        let Some(existing) = s.files.get(path).cloned() else {
            return Err(not_found(&s, path));
        };
        let have = FileStamp::from_meta(&meta_of(&existing), None);
        if let Expect::Stamp(want) = opts.expected
            && !stamp_matches(&want, &have)
        {
            return Err(FsError::conflict(Some(have)));
        }
        if existing.readonly {
            return Err(FsError::new(FsErrorKind::PermissionDenied));
        }
        let mut buf: Vec<u8> = Vec::new();
        loop {
            match data.next_chunk() {
                Ok(Some(chunk)) => buf.extend_from_slice(chunk),
                Ok(None) => break,
                Err(_) => {
                    // 最初のチャンクの失敗では、まだ 1 バイトも書いていない (更新時刻も変わらない)
                    if !buf.is_empty() {
                        let mtime = self.now_time(&mut s);
                        if let Some(entry) = s.files.get_mut(path) {
                            let n = buf.len().min(entry.data.len());
                            entry.data.splice(..n, buf);
                            entry.mtime = mtime;
                        }
                    }
                    return Err(FsError::new(FsErrorKind::InPlaceFailed { backup: None }));
                }
            }
            if std::mem::take(&mut cancel_mid) {
                cancel.cancel();
            }
        }
        if cancel_mid {
            cancel.cancel();
        }
        // 実物 (eve-platform) は、乾式走査で求めた長さ `len` のとおりに書けなかったら失敗にする (途中まで書き換わっている)。
        // ここでは何も書かずに同じ種類の失敗を返す (呼び出し側の長さの見積もりの誤りを、試験で見つけるため)
        if buf.len() as u64 != len {
            return Err(FsError::new(FsErrorKind::InPlaceFailed { backup: None }));
        }
        let mtime = self.now_time(&mut s);
        let entry = Entry {
            data: buf,
            mtime,
            ..existing
        };
        let new_stamp = FileStamp::from_meta(&meta_of(&entry), None);
        s.files.insert(path.clone(), entry);
        Ok(SaveReport {
            method: SaveMethod::InPlace,
            new_stamp,
            warnings: std::mem::take(&mut s.warn_next),
        })
    }
}

/// `FileStamp` の照合 (05 §5.5): mtime・len・`file_id`、ハッシュは双方にあるときだけ。
fn stamp_matches(want: &FileStamp, have: &FileStamp) -> bool {
    want.mtime == have.mtime
        && want.len == have.len
        && want.file_id == have.file_id
        && match (want.hash, have.hash) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
}

struct MemReader {
    data: Vec<u8>,
    pos: usize,
    chunk: usize,
    fail_after: Option<u64>,
    delay: Option<(ManualClock, Millis)>,
}

impl ReadChunks for MemReader {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        if self.pos >= self.data.len() {
            return Ok(None);
        }
        let mut end = (self.pos + self.chunk).min(self.data.len());
        if let Some(n) = self.fail_after {
            // usize を超える位置で失敗させる指定は、失敗しないのと同じ
            let n = usize::try_from(n).unwrap_or(usize::MAX);
            if self.pos >= n {
                return Err(ChunkError::Io(FsError::new(FsErrorKind::Other)));
            }
            end = end.min(n);
        }
        let start = self.pos;
        self.pos = end;
        if let Some((clock, d)) = &self.delay {
            clock.advance(*d);
        }
        Ok(Some(&self.data[start..end]))
    }
}

/// 保存の供給側の失敗の種類 (`BytesSource::fail_after`)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFailure {
    /// エンコードで表現できない (`ChunkError::Unmappable`)。
    Unmappable,
    /// 保存が中断された (`ChunkError::Aborted`)。
    Aborted,
}

/// バイト列を決まった大きさのチャンクで供給する `ReadChunks` (保存のテスト用の供給側)。
pub struct BytesSource {
    data: Vec<u8>,
    pos: usize,
    chunk: usize,
    fail: Option<(usize, SourceFailure)>,
}

impl BytesSource {
    /// `data` を `chunk` バイトずつ (最後は短い) 供給する。`chunk` が 0 のときは 1。
    pub fn new(data: &[u8], chunk: usize) -> BytesSource {
        BytesSource {
            data: data.to_vec(),
            pos: 0,
            chunk: chunk.max(1),
            fail: None,
        }
    }

    /// `n` バイトを供給した後に失敗する。
    pub fn fail_after(mut self, n: usize, how: SourceFailure) -> BytesSource {
        self.fail = Some((n, how));
        self
    }
}

impl ReadChunks for BytesSource {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError> {
        let mut end = (self.pos + self.chunk).min(self.data.len());
        if let Some((n, how)) = self.fail {
            if self.pos >= n {
                return Err(match how {
                    SourceFailure::Unmappable => ChunkError::Unmappable,
                    SourceFailure::Aborted => ChunkError::Aborted,
                });
            }
            end = end.min(n);
        }
        if self.pos >= self.data.len() {
            return Ok(None);
        }
        let start = self.pos;
        self.pos = end;
        Ok(Some(&self.data[start..end]))
    }
}

#[cfg(test)]
mod tests {
    use eve_core::{ContentHash, Millis};

    use super::*;
    use crate::ManualClock;

    fn fs() -> (MemFs, ManualClock) {
        let c = ManualClock::new();
        (MemFs::new(Arc::new(c.clone())), c)
    }

    fn save(fs: &MemFs, path: &str, bytes: &[u8], expected: Expect) -> Result<SaveReport, FsError> {
        let mut src = BytesSource::new(bytes, 4);
        fs.write_atomic(
            &FsPath::from(path),
            &mut src,
            &SaveOptions::user_file(expected),
        )
    }

    fn read_all(fs: &MemFs, path: &str) -> Vec<u8> {
        let mut r = fs.open_read(&FsPath::from(path)).unwrap();
        let mut out = Vec::new();
        while let Some(c) = r.next_chunk().unwrap() {
            out.extend_from_slice(c);
        }
        out
    }

    #[test]
    fn メタ情報と_notfound_の区別() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"hello");
        let m = fs.metadata(&FsPath::from("/w/a.txt")).unwrap();
        assert_eq!((m.kind, m.len, m.nlink), (FileKind::File, 5, 1));
        assert_eq!(
            fs.metadata(&FsPath::from("/w")).unwrap().kind,
            FileKind::Dir
        );
        let e = fs.metadata(&FsPath::from("/w/none.txt")).unwrap_err();
        assert_eq!(
            (e.kind, e.detail),
            (FsErrorKind::NotFound, None),
            "親があれば detail なし"
        );
        let e = fs.metadata(&FsPath::from("/nodir/x.txt")).unwrap_err();
        assert!(matches!(
            e.detail,
            Some(FsErrorDetail::ParentMissing { .. })
        ));
    }

    #[test]
    fn チャンク読込と途中の失敗() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"0123456789");
        fs.set_chunk_size(4);
        let mut r = fs.open_read(&FsPath::from("/w/a.txt")).unwrap();
        let mut sizes = Vec::new();
        while let Some(c) = r.next_chunk().unwrap() {
            sizes.push(c.len());
        }
        assert_eq!(sizes, [4, 4, 2]);

        fs.read_fail_after(Some(6));
        let mut r = fs.open_read(&FsPath::from("/w/a.txt")).unwrap();
        let mut got = 0;
        let err = loop {
            match r.next_chunk() {
                Ok(Some(c)) => got += c.len(),
                Ok(None) => panic!("失敗するはず"),
                Err(e) => break e,
            }
        };
        assert_eq!(got, 6, "6 バイトまでは読める");
        assert!(matches!(err, ChunkError::Io(_)));
        let e = fs.open_read(&FsPath::from("/w")).err().unwrap();
        assert_eq!(e.detail, Some(FsErrorDetail::NotAFile));
    }

    #[test]
    fn 新規作成と置換() {
        let (fs, clock) = fs();
        fs.add_dir("/w");
        let r = save(&fs, "/w/new.txt", b"abcdefghij", Expect::Absent).unwrap();
        assert_eq!(r.method, SaveMethod::NewFile);
        assert_eq!(fs.read("/w/new.txt").unwrap(), b"abcdefghij");
        assert_eq!(
            Some(r.new_stamp),
            fs.stamp("/w/new.txt"),
            "報告の Stamp は実際と一致"
        );
        // 既にある保存先への Absent は Conflict
        let e = save(&fs, "/w/new.txt", b"x", Expect::Absent).unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { current: Some(_) }));
        // Stamp が合えば置換できる
        clock.advance(Millis(10));
        let r2 = save(&fs, "/w/new.txt", b"12", Expect::Stamp(r.new_stamp)).unwrap();
        assert_eq!(r2.method, SaveMethod::Atomic);
        assert_eq!(fs.read("/w/new.txt").unwrap(), b"12");
        assert_ne!(r2.new_stamp, r.new_stamp);
        assert_eq!(read_all(&fs, "/w/new.txt"), b"12");
    }

    #[test]
    fn 外部変更は_conflict_で何も書かない() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"v1");
        let stamp = fs.stamp("/w/a.txt").unwrap();
        fs.set_file(&FsPath::from("/w/a.txt"), b"v2"); // 同じ長さでも mtime が変わる
        let e = save(&fs, "/w/a.txt", b"mine", Expect::Stamp(stamp)).unwrap_err();
        assert!(
            matches!(e.kind, FsErrorKind::Conflict { current: Some(ref c) } if Some(**c) == fs.stamp("/w/a.txt"))
        );
        assert_eq!(fs.read("/w/a.txt").unwrap(), b"v2");
        assert!(
            fs.steps().is_empty(),
            "照合で止まり、書込のステップに入らない"
        );
        // 削除された保存先は current = None
        fs.remove(&FsPath::from("/w/a.txt"));
        let e = save(&fs, "/w/a.txt", b"mine", Expect::Stamp(stamp)).unwrap_err();
        assert!(matches!(e.kind, FsErrorKind::Conflict { current: None }));
    }

    #[test]
    fn 各ステップの失敗は元ファイルを保つ() {
        for step in [
            WriteStep::CreateTemp,
            WriteStep::WriteData,
            WriteStep::Fsync,
            WriteStep::Replace,
        ] {
            let (fs, _) = fs();
            fs.add_file("/w/a.txt", b"orig");
            let stamp = fs.stamp("/w/a.txt").unwrap();
            fs.fail_step(step, FsErrorKind::PermissionDenied);
            let e = save(&fs, "/w/a.txt", b"new", Expect::Stamp(stamp)).unwrap_err();
            assert_eq!(e.kind, FsErrorKind::PermissionDenied, "{step:?}");
            assert_eq!(fs.read("/w/a.txt").unwrap(), b"orig", "{step:?}");
            assert_eq!(fs.stamp("/w/a.txt"), Some(stamp), "{step:?}");
            assert_eq!(fs.steps().last(), Some(&step));
            // 1 回限り: 次は成功する
            save(&fs, "/w/a.txt", b"new", Expect::Stamp(stamp)).unwrap();
            assert_eq!(fs.read("/w/a.txt").unwrap(), b"new");
        }
    }

    #[test]
    fn ディレクトリの_fsync_の失敗は置換の後() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"orig");
        fs.fail_step(WriteStep::DirFsync, FsErrorKind::Other);
        assert!(save(&fs, "/w/a.txt", b"new", Expect::Any).is_err());
        assert_eq!(fs.read("/w/a.txt").unwrap(), b"new");
        assert_eq!(
            fs.steps(),
            [
                WriteStep::CreateTemp,
                WriteStep::WriteData,
                WriteStep::Fsync,
                WriteStep::Replace,
                WriteStep::DirFsync
            ]
        );
    }

    #[test]
    fn ディレクトリの_fsync_は_full_と_file_only_で通り_none_で通らない() {
        // 05 §4.1 手順 3・6 (Unix の実装と同じ)
        for (level, want) in [
            (
                FsyncLevel::Full,
                &[
                    WriteStep::CreateTemp,
                    WriteStep::WriteData,
                    WriteStep::Fsync,
                    WriteStep::Replace,
                    WriteStep::DirFsync,
                ][..],
            ),
            (
                FsyncLevel::FileOnly,
                &[
                    WriteStep::CreateTemp,
                    WriteStep::WriteData,
                    WriteStep::Fsync,
                    WriteStep::Replace,
                    WriteStep::DirFsync,
                ][..],
            ),
            (
                FsyncLevel::None,
                &[
                    WriteStep::CreateTemp,
                    WriteStep::WriteData,
                    WriteStep::Replace,
                ][..],
            ),
        ] {
            let (fs, _) = fs();
            fs.add_file("/w/a.txt", b"orig");
            let mut opts = SaveOptions::user_file(Expect::Any);
            opts.fsync = level;
            let mut src = BytesSource::new(b"new", 4);
            fs.write_atomic(&FsPath::from("/w/a.txt"), &mut src, &opts)
                .unwrap();
            assert_eq!(fs.steps(), want, "{level:?}");
        }
    }

    #[test]
    fn 容量不足と供給側の失敗() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"orig");
        fs.disk_full_after(Some(5));
        let e = save(&fs, "/w/a.txt", b"0123456789", Expect::Any).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::DiskFull);
        assert_eq!(fs.read("/w/a.txt").unwrap(), b"orig");
        fs.disk_full_after(None);

        for how in [SourceFailure::Unmappable, SourceFailure::Aborted] {
            let mut src = BytesSource::new(b"0123456789", 4).fail_after(6, how);
            let e = fs
                .write_atomic(
                    &FsPath::from("/w/a.txt"),
                    &mut src,
                    &SaveOptions::user_file(Expect::Any),
                )
                .unwrap_err();
            assert_eq!(e.kind, FsErrorKind::SourceFailed, "{how:?}");
            assert_eq!(fs.read("/w/a.txt").unwrap(), b"orig");
        }
    }

    #[test]
    fn busy_を_k_回返してから成功する() {
        let (fs, _) = fs();
        fs.add_file("/w/a.txt", b"x");
        fs.busy_times(FsOp::Metadata, 2);
        let p = FsPath::from("/w/a.txt");
        assert_eq!(fs.metadata(&p).unwrap_err().kind, FsErrorKind::Busy);
        assert_eq!(fs.metadata(&p).unwrap_err().kind, FsErrorKind::Busy);
        assert!(fs.metadata(&p).is_ok());
        fs.fail_next(FsOp::Canonicalize, FsErrorKind::PermissionDenied);
        assert_eq!(
            fs.canonicalize(&p).unwrap_err().kind,
            FsErrorKind::PermissionDenied
        );
        assert_eq!(fs.canonicalize(&p).unwrap(), p);
    }

    #[test]
    fn 書けない保存先() {
        let (fs, _) = fs();
        fs.add_file("/w/ro.txt", b"x");
        fs.set_readonly("/w/ro.txt", true);
        assert_eq!(
            save(&fs, "/w/ro.txt", b"y", Expect::Any).unwrap_err().kind,
            FsErrorKind::PermissionDenied
        );
        fs.add_file("/w/hl.txt", b"x");
        fs.set_nlink("/w/hl.txt", 2);
        let e = save(&fs, "/w/hl.txt", b"y", Expect::Any).unwrap_err();
        assert_eq!(
            (e.kind, e.detail),
            (
                FsErrorKind::AtomicUnsupported,
                Some(FsErrorDetail::Hardlink { nlink: 2 })
            )
        );
        let e = save(&fs, "/nodir/z.txt", b"y", Expect::Absent).unwrap_err();
        assert!(matches!(
            e.detail,
            Some(FsErrorDetail::ParentMissing { .. })
        ));
        assert_eq!(
            save(&fs, "/w", b"y", Expect::Any).unwrap_err().detail,
            Some(FsErrorDetail::NotAFile)
        );
    }

    #[test]
    fn ハッシュは双方にあるときだけ比べる() {
        let a = FileStamp {
            mtime: FileTime::default(),
            len: 1,
            file_id: None,
            hash: Some(ContentHash([1; 8])),
        };
        let mut b = a;
        assert!(stamp_matches(&a, &b));
        b.hash = None;
        assert!(stamp_matches(&a, &b));
        b.hash = Some(ContentHash([2; 8]));
        assert!(!stamp_matches(&a, &b));
    }
}
