//! 痕跡のファイルが「在る・確かに無い・分からない」の判定 (docs/05 §4.6「フラグを消す条件」、Issue #704)。
//!
//! 保存先のボリュームが外れていると、痕跡のファイルは調べられないだけで、戻せばまた見える。保存中フラグを消してよいのは、
//! 痕跡が確かに無いと分かるときだけなので、`metadata` の成否だけで決めずに 3 つに分ける。

use crate::io::fs::{FileMeta, FileSystem, FsError, FsErrorDetail, FsErrorKind, InflightRecord};
use crate::io::fspath::FsPath;

/// パスを調べた結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    /// 在る。
    Present,
    /// 親のフォルダは見えていて、その名前が無い。マウント先の空のフォルダも同じに見えるので、これだけではボリュームが
    /// 繋がっているとは言えない (`record_is_spent` の `folder_seen`)。
    Absent,
    /// 分からない: 親のフォルダも無い (外れたドライブ)・権限・ネットワークの不通・I/O エラー・先の無いリンク。
    Unknown,
}

impl Presence {
    /// `metadata` の結果を写す。
    // spec: 05 §4.6
    pub(crate) fn of(r: &Result<FileMeta, FsError>) -> Presence {
        match r {
            Ok(_) => Presence::Present,
            Err(e) if e.kind == FsErrorKind::NotFound && e.detail.is_none() => Presence::Absent,
            Err(_) => Presence::Unknown,
        }
    }
}

/// `p` を調べる。
pub(crate) fn presence(fs: &dyn FileSystem, p: &FsPath) -> Presence {
    Presence::of(&fs.metadata(p))
}

/// 置換・新規作成の記録 (`Atomic` / `NewFile`) が、もう何も指していないと確かに分かるか (フラグを消してよいか)。
///
/// `folder_seen` は、保存先のフォルダの中身が本当に見えている証拠があるか (保存先 T のファイルが在る、同じ T の別の痕跡が在る、
/// そのフォルダのファイルを今操作できた)。証拠が無ければ、記録された名前が無くても消さない: ボリュームの直下に保存していて
/// 外れていると、マウント先の空のフォルダ (`/mnt/x`) が在って `NotFound` が返るため。
// spec: 05 §4.6
pub(crate) fn record_is_spent(
    fs: &dyn FileSystem,
    r: &InflightRecord,
    folder_seen: FolderSeen,
) -> bool {
    folder_seen == FolderSeen::Yes
        && [r.tmp.as_ref(), r.backup.as_ref()]
            .into_iter()
            .flatten()
            .all(|p| presence(fs, p) == Presence::Absent)
}

/// 保存先のフォルダの中身が見えている証拠の有無。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderSeen {
    /// 証拠がある。
    Yes,
    /// 証拠が無い (ボリュームが外れているかもしれない)。
    No,
}

impl FolderSeen {
    /// 証拠があれば `Yes`。
    pub(crate) fn when(seen: bool) -> FolderSeen {
        if seen {
            FolderSeen::Yes
        } else {
            FolderSeen::No
        }
    }
}

/// 直接上書きの事前バックアップの一時名 (`state_dir/backup/` の中) が確かに無いか。フラグ自身が同じ `state_dir` に在って
/// 読めているので、`backup/` ごと無いことも「無い」とみなす。
// spec: 05 §4.6
pub(crate) fn state_file_is_gone(fs: &dyn FileSystem, p: &FsPath) -> bool {
    matches!(
        fs.metadata(p),
        Err(FsError {
            kind: FsErrorKind::NotFound,
            detail: None | Some(FsErrorDetail::ParentMissing { .. }),
            ..
        })
    )
}
