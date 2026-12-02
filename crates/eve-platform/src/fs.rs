//! `FileSystem` Port の実装 (docs/05 §2.1 / §4.5、Windows)。読み取り側 (`metadata` / `canonicalize` / `open_read`)。
//! OS に依らない読込の部品 (チャンク読込・リンクの情報・ダングリングの判定) は `fs_common` (Unix と共有)。
//! 保存 (`write_atomic`) は `save` (05 §4.1 / §4.2)。

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use eve_core::{
    FileKind, FileMeta, FileSystem, FileTime, FsError, FsErrorDetail, FsErrorKind, FsKind, FsPath,
    ReadChunks, SaveOptions, SaveReport,
};

pub use crate::fs_common::READ_CHUNK_BYTES;
use crate::fs_common::{file_kind, link_info, metadata_error};
use crate::path::simplify_verbatim;

/// Windows のファイルシステム。`state_dir` (05 §7.5) を持つと、保存で保存中フラグを書き、開くときに `inflight_for` で読む。
/// 持たない (`default()`) と、フラグは書かず空を返す (テスト・状態ディレクトリを使えないとき)。
#[derive(Clone, Debug, Default)]
pub struct WinFs {
    state_dir: Option<std::path::PathBuf>,
    /// 置換中の計数 (利用者のファイルの置換と直接上書きの書込の間だけ上げる、02 §9.6)。
    pub(crate) replacing: eve_core::ReplacingCount,
}

impl WinFs {
    pub fn new(state_dir: impl Into<std::path::PathBuf>) -> WinFs {
        WinFs {
            state_dir: Some(state_dir.into()),
            replacing: eve_core::ReplacingCount::default(),
        }
    }

    /// Host が作った置換中の計数を使う (終了の経路が下りるのを待つため)。
    #[must_use]
    pub fn with_replacing(mut self, replacing: eve_core::ReplacingCount) -> WinFs {
        self.replacing = replacing;
        self
    }

    pub(crate) fn state_dir(&self) -> Option<&Path> {
        self.state_dir.as_deref()
    }
}

/// OS のエラーを `FsError` に写す (05 §2.1 の写像。Windows の `ERROR_*` コード)。
pub fn map_io_error(e: io::Error, path: &FsPath) -> FsError {
    let (kind, detail) = match e.raw_os_error() {
        // ERROR_FILE_NOT_FOUND
        Some(2) => (FsErrorKind::NotFound, None),
        // ERROR_PATH_NOT_FOUND / ERROR_INVALID_DRIVE: 親フォルダ・ドライブが無い (フォルダは作らない)
        Some(3 | 15) => (
            FsErrorKind::NotFound,
            path.parent()
                .map(|dir| FsErrorDetail::ParentMissing { dir }),
        ),
        // ERROR_ACCESS_DENIED
        Some(5) => (FsErrorKind::PermissionDenied, None),
        // ERROR_WRITE_PROTECT
        Some(19) => (FsErrorKind::ReadOnlyFs, None),
        // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION
        Some(32 | 33) => (FsErrorKind::Busy, None),
        // ERROR_BAD_NETPATH / ERROR_NETNAME_DELETED / ERROR_BAD_NET_NAME / ERROR_UNEXP_NET_ERR
        Some(53 | 64 | 67 | 59 | 1231) => (FsErrorKind::Other, Some(FsErrorDetail::Network)),
        // ERROR_HANDLE_DISK_FULL / ERROR_DISK_FULL
        Some(39 | 112) => (FsErrorKind::DiskFull, None),
        // ERROR_INVALID_NAME / ERROR_BAD_PATHNAME / ERROR_FILENAME_EXCED_RANGE / ERROR_DIRECTORY
        Some(123 | 161 | 206 | 267) => (FsErrorKind::InvalidPath, None),
        _ => match e.kind() {
            io::ErrorKind::NotFound => (FsErrorKind::NotFound, None),
            io::ErrorKind::PermissionDenied => (FsErrorKind::PermissionDenied, None),
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => {
                (FsErrorKind::InvalidPath, None)
            }
            _ => (FsErrorKind::Other, None),
        },
    };
    FsError {
        kind,
        detail,
        source: Some(e),
    }
}

fn file_time(t: io::Result<std::time::SystemTime>) -> FileTime {
    match t {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            // i64 を超える秒は上限で止める
            Ok(d) => FileTime {
                secs: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                nanos: d.subsec_nanos(),
            },
            // 紀元より前 (まれ): 負の秒で表す
            Err(e) => {
                let d = e.duration();
                FileTime {
                    secs: -i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
                        - i64::from(d.subsec_nanos() > 0),
                    nanos: if d.subsec_nanos() > 0 {
                        1_000_000_000 - d.subsec_nanos()
                    } else {
                        0
                    },
                }
            }
        },
        Err(_) => FileTime::default(),
    }
}

/// 中身を読むと呼び戻しが起きるファイルか (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`。`OneDrive` のオンライン専用など。
/// 03 §9.5.1 の WATCH-5)。
fn recall_on_data_access(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes()
        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        != 0
}

fn fs_kind(path: &Path) -> FsKind {
    if crate::sys::is_remote(path) {
        FsKind::Network
    } else {
        FsKind::Local
    }
}

impl FileSystem for WinFs {
    fn list_dir_names(&self, dir: &FsPath) -> Result<Vec<String>, FsError> {
        crate::fs_common::list_dir_names(dir)
    }

    fn read_dir(&self, dir: &FsPath, max_entries: usize) -> Result<eve_core::DirListing, FsError> {
        crate::read_dir::read_dir(dir, max_entries)
    }

    fn read_checked(
        &self,
        dir: &FsPath,
        name: &std::ffi::OsStr,
        max_len: u64,
        safe_dirs: &[FsPath],
        links: eve_core::DirLinks,
    ) -> Result<eve_core::CheckedRead, FsError> {
        crate::read_checked::read_checked(dir, name, max_len, safe_dirs, links)
    }

    fn rename_no_replace(&self, from: &FsPath, to: &FsPath) -> Result<(), FsError> {
        crate::sys::rename_no_replace(from.as_path(), to.as_path()).map_err(|e| map_io_error(e, to))
    }

    state_dir_methods!();

    fn remove_file(&self, path: &FsPath) -> Result<(), FsError> {
        fs::remove_file(path.as_path()).map_err(|e| map_io_error(e, path))
    }

    fn metadata(&self, path: &FsPath) -> Result<FileMeta, FsError> {
        let p = path.as_path();
        let meta = fs::metadata(p).map_err(|e| metadata_error(e, path))?;
        let kind = file_kind(&meta);
        let link = link_info(p);
        // ファイルの識別とハードリンク数 (開けなければ分からないものとして続ける)。識別を同じファイルの判定に使ってよいのは、
        // NTFS / ReFS のローカルのボリュームだけ (05 §5.4 の (1)。ネットワークのドライブの割当ても `fs_kind` で除く)
        let fs_kind = fs_kind(p);
        let (file_id, nlink, file_id_unique) = if kind == FileKind::File {
            match File::open(p).and_then(|f| crate::sys::file_info(&f)) {
                Ok(i) => (
                    Some(eve_core::FileId {
                        volume: i.volume,
                        index: i.index,
                    }),
                    i.nlink,
                    i.unique && fs_kind == FsKind::Local,
                ),
                Err(_) => (None, 1, false),
            }
        } else {
            (None, 1, false)
        };
        Ok(FileMeta {
            kind,
            len: meta.len(),
            mtime: file_time(meta.modified()),
            readonly: meta.permissions().readonly(),
            file_id,
            nlink,
            link,
            fs_kind,
            owner_is_me: None,
            offline: recall_on_data_access(&meta),
            file_id_unique,
        })
    }

    fn canonicalize(&self, path: &FsPath) -> Result<FsPath, FsError> {
        match fs::canonicalize(path.as_path()) {
            // `\\?\C:\…` をそのまま表示・保存に使わない (05 §3.3)
            // UTF-16 として正しくない名前 (対になっていないサロゲート) を含むパスは文字列に変えず、OS の文字列のまま返す
            // (置換文字にすると別の名前が同じ文字列になり、同じファイルの判定 (03 §12.7.6 の 0) で同じとされる)
            Ok(c) => Ok(match c.to_str() {
                Some(s) => FsPath::new(simplify_verbatim(s)),
                None => FsPath::new(c),
            }),
            Err(e) => Err(map_io_error(e, path)),
        }
    }

    fn open_read(&self, path: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError> {
        crate::fs_common::open_read(path)
    }

    fn write_atomic(
        &self,
        path: &FsPath,
        data: &mut dyn ReadChunks,
        opts: &SaveOptions,
    ) -> Result<SaveReport, FsError> {
        // 一時ファイル + `ReplaceFileW` (05 §4.1 / §4.2)。実装は `save`
        self.write_atomic_impl(path, data, opts)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// 一時ディレクトリ (終わりに消す)。
    struct Tmp(std::path::PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let n = std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let p =
                std::env::temp_dir().join(format!("eve-platform-{tag}-{}-{n}", std::process::id()));
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn path(&self, name: &str) -> FsPath {
            FsPath::new(self.0.join(name))
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read_all(fsys: &WinFs, p: &FsPath) -> Vec<u8> {
        let mut r = fsys.open_read(p).unwrap();
        let mut out = Vec::new();
        while let Some(c) = r.next_chunk().unwrap() {
            out.extend_from_slice(c);
        }
        out
    }

    #[test]
    fn メタ情報と読込() {
        let t = Tmp::new("meta");
        let p = t.path("a.txt");
        File::create(p.as_path())
            .unwrap()
            .write_all("こんにちは\n".as_bytes())
            .unwrap();
        let fsys = WinFs::default();
        let m = fsys.metadata(&p).unwrap();
        assert_eq!(m.kind, FileKind::File);
        assert_eq!(m.len, "こんにちは\n".len() as u64);
        assert!(!m.readonly);
        assert!(m.mtime.secs > 1_600_000_000);
        assert_eq!(m.nlink, 1);
        assert_eq!(read_all(&fsys, &p), "こんにちは\n".as_bytes());
        let id = m.file_id.expect("Windows ではファイルの識別が取れる");
        assert_eq!(
            fsys.metadata(&p).unwrap().file_id,
            Some(id),
            "同じファイルは同じ識別"
        );
        assert_eq!(m.fs_kind, FsKind::Local);
        // 一時ディレクトリは NTFS のローカルのボリューム: 識別を同じファイルの判定に使ってよい (05 §5.4 の (1))
        assert!(m.file_id_unique, "NTFS の識別は信頼する");
        assert!(
            !fsys.metadata(&t.path("")).unwrap().file_id_unique,
            "ディレクトリは識別を持たない"
        );
    }

    #[test]
    fn 大きなファイルは複数のチャンクで読める() {
        let t = Tmp::new("big");
        let p = t.path("big.bin");
        let data: Vec<u8> = (0..(READ_CHUNK_BYTES * 2 + 123))
            .map(|i| u8::try_from(i % 251).expect("251 未満"))
            .collect();
        File::create(p.as_path()).unwrap().write_all(&data).unwrap();
        let fsys = WinFs::default();
        let mut r = fsys.open_read(&p).unwrap();
        let mut chunks = 0;
        let mut out = Vec::new();
        while let Some(c) = r.next_chunk().unwrap() {
            assert!(c.len() <= READ_CHUNK_BYTES);
            chunks += 1;
            out.extend_from_slice(c);
        }
        assert!(chunks >= 3);
        assert_eq!(out, data);
    }

    #[test]
    fn 存在しないパスと親の無いパス() {
        let t = Tmp::new("nf");
        let fsys = WinFs::default();
        let e = fsys.metadata(&t.path("none.txt")).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::NotFound);
        assert!(e.detail.is_none(), "親が在るときは detail なし");
        let e = fsys.metadata(&t.path("nodir\\x.txt")).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::NotFound);
        assert!(
            matches!(e.detail, Some(FsErrorDetail::ParentMissing { .. })),
            "{:?}",
            e.detail
        );
        let e = fsys.open_read(&t.path("none.txt")).map(|_| ()).unwrap_err();
        assert_eq!(e.kind, FsErrorKind::NotFound);
    }

    #[test]
    fn ディレクトリは開けない() {
        let t = Tmp::new("dir");
        let fsys = WinFs::default();
        let d = FsPath::new(t.0.clone());
        assert_eq!(fsys.metadata(&d).unwrap().kind, FileKind::Dir);
        let e = fsys.open_read(&d).map(|_| ()).unwrap_err();
        assert!(
            matches!(
                e.kind,
                FsErrorKind::InvalidPath | FsErrorKind::PermissionDenied
            ),
            "{:?}",
            e.kind
        );
    }

    // Windows の読み取り専用属性を戻すだけ (Unix の書込権限の話ではない)
    #[allow(clippy::permissions_set_readonly_false)]
    #[test]
    fn 読み取り専用属性() {
        let t = Tmp::new("ro");
        let p = t.path("r.txt");
        File::create(p.as_path()).unwrap().write_all(b"x").unwrap();
        let mut perm = fs::metadata(p.as_path()).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(p.as_path(), perm.clone()).unwrap();
        assert!(WinFs::default().metadata(&p).unwrap().readonly);
        perm.set_readonly(false);
        fs::set_permissions(p.as_path(), perm).unwrap();
    }

    #[test]
    fn canonicalize_は対になっていないサロゲートを置換文字にしない() {
        use std::os::windows::ffi::OsStringExt;
        let t = Tmp::new("surrogate");
        let name = |hi: u16| std::ffi::OsString::from_wide(&[hi, u16::from(b'x')]);
        let (a, b) = (t.0.join(name(0xD800)), t.0.join(name(0xD801)));
        if File::create(&a).is_err() || File::create(&b).is_err() {
            return; // 作れない FS では確かめない
        }
        let fsys = WinFs::default();
        let ca = fsys.canonicalize(&FsPath::new(&a)).unwrap();
        let cb = fsys.canonicalize(&FsPath::new(&b)).unwrap();
        assert_ne!(ca, cb, "別の名前は別の canonical");
        assert!(ca.as_path().to_str().is_none(), "OS の文字列のまま");
    }

    #[test]
    fn canonicalize_は_verbatim_を外す() {
        let t = Tmp::new("canon");
        let p = t.path("c.txt");
        File::create(p.as_path()).unwrap().write_all(b"x").unwrap();
        let c = WinFs::default().canonicalize(&p).unwrap();
        let s = c.as_path().to_string_lossy().into_owned();
        assert!(!s.starts_with("\\\\?\\"), "{s}");
        assert!(s.ends_with("c.txt"));
    }

    #[test]
    fn エラーの写像() {
        let p = FsPath::new("C:\\a\\b.txt");
        let k = |code: i32| map_io_error(io::Error::from_raw_os_error(code), &p);
        assert_eq!(k(2).kind, FsErrorKind::NotFound);
        for code in [3, 15] {
            let e = k(code);
            assert_eq!(e.kind, FsErrorKind::NotFound);
            assert!(
                matches!(e.detail, Some(FsErrorDetail::ParentMissing { .. })),
                "{code}: 「確かに無い」と見分ける (05 §4.6)"
            );
        }
        assert_eq!(k(5).kind, FsErrorKind::PermissionDenied);
        assert_eq!(k(19).kind, FsErrorKind::ReadOnlyFs);
        assert_eq!(k(32).kind, FsErrorKind::Busy);
        assert_eq!(k(33).kind, FsErrorKind::Busy);
        assert_eq!(k(112).kind, FsErrorKind::DiskFull);
        assert_eq!(k(123).kind, FsErrorKind::InvalidPath);
        let n = k(64);
        assert_eq!(
            (n.kind, n.detail),
            (FsErrorKind::Other, Some(FsErrorDetail::Network))
        );
        assert!(k(5).source.is_some(), "元の OS エラーを保持する");
    }
}
