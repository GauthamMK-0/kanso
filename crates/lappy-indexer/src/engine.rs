//! High-level dual-mode indexing orchestrator (Raw `$MFT` / `FSCTL_ENUM_USN_DATA` /
//! parallel unprivileged directory crawler + zero-registry `memmap2` snapshot persistence).

use crate::persistence::{load_snapshot_mmap, save_snapshot};
use crate::store::FileIndex;
use lappy_win32::{
    crawl_directory_parallel, is_process_elevated, logical_cpu_count, scan_volume_raw_mft,
    scan_volume_usn_enum,
};
use std::path::{Path, PathBuf};

/// Ingestion backend selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndexerMode {
    /// Uses Raw `$MFT` when elevated on NTFS, or parallel `FindFirstFileExW` otherwise.
    #[default]
    Auto,
    /// Forces direct raw `$MFT` streaming (requires Administrator privileges).
    RawMft,
    /// Forces `FSCTL_ENUM_USN_DATA` (requires Administrator privileges).
    UsnEnum,
    /// Forces unprivileged parallel `FindFirstFileExW` traversal.
    ParallelCrawl,
}

/// Summary report emitted after indexing a drive or directory root.
#[derive(Clone, Debug)]
pub struct IndexBuildInfo {
    pub backend_used: &'static str,
    pub elevated: bool,
    pub entries: usize,
    pub skipped_dirs: usize,
}

/// Returns `%LOCALAPPDATA%\LappyTools\file_index.bin` (strictly non-registry user storage).
#[must_use]
pub fn default_snapshot_path() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("LappyTools").join("file_index.bin")
    } else {
        std::env::temp_dir().join("LappyTools").join("file_index.bin")
    }
}

/// Builds a [`FileIndex`] for a directory `root` using the parallel unprivileged crawler.
pub fn index_directory(root: &Path, threads: Option<usize>) -> Result<(FileIndex, IndexBuildInfo), String> {
    let n = threads.unwrap_or_else(|| logical_cpu_count().clamp(2, 16));
    let tree = crawl_directory_parallel(root, n)?;
    let skipped = tree.skipped_dirs;
    let index = FileIndex::from_crawled_tree(tree);
    let info = IndexBuildInfo {
        backend_used: "parallel-findfirstex-large-fetch",
        elevated: is_process_elevated(),
        entries: index.len(),
        skipped_dirs: skipped,
    };
    Ok((index, info))
}

/// Builds a [`FileIndex`] for an entire Windows volume (`drive_letter` e.g. `'C'`) using
/// the requested [`IndexerMode`].
pub fn index_volume(drive_letter: char, mode: IndexerMode) -> Result<(FileIndex, IndexBuildInfo), String> {
    let elevated = is_process_elevated();
    let use_mft = match mode {
        IndexerMode::RawMft => true,
        IndexerMode::UsnEnum | IndexerMode::ParallelCrawl => false,
        IndexerMode::Auto => elevated,
    };

    if use_mft {
        let (records, checkpoint) = scan_volume_raw_mft(drive_letter)?;
        let index = FileIndex::from_mft_records(drive_letter, records, checkpoint);
        let entries = index.len();
        return Ok((
            index,
            IndexBuildInfo {
                backend_used: "raw-ntfs-mft-stream",
                elevated,
                entries,
                skipped_dirs: 0,
            },
        ));
    }

    if mode == IndexerMode::UsnEnum {
        let (records, checkpoint) = scan_volume_usn_enum(drive_letter)?;
        let index = FileIndex::from_mft_records(drive_letter, records, checkpoint);
        let entries = index.len();
        return Ok((
            index,
            IndexBuildInfo {
                backend_used: "fsctl-enum-usn-data",
                elevated,
                entries,
                skipped_dirs: 0,
            },
        ));
    }

    let root = PathBuf::from(format!("{}:\\", drive_letter.to_ascii_uppercase()));
    index_directory(&root, None)
}

/// Saves `index` to `path` and verifies `load_snapshot_mmap` round-trip.
pub fn persist_index(index: &FileIndex, path: &Path) -> std::io::Result<u64> {
    save_snapshot(index, path)
}

/// Loads a previously persisted index via `memmap2`.
pub fn load_persisted_index(path: &Path) -> std::io::Result<FileIndex> {
    load_snapshot_mmap(path)
}
