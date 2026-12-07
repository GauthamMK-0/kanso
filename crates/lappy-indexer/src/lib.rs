//! Core Windows file indexing engine for **LappyTools**.
//!
//! Combines:
//! - Dual-mode Win32 ingestion (elevated raw `$MFT` / USN Journal + unprivileged `FindFirstFileExW`)
//! - Cache-friendly Structure-of-Arrays (SoA) arena with zero per-file heap allocations
//! - 64-bit AVX2 Bloom/char-bigram pre-filtering + parallel `memchr::memmem` & fuzzy scoring
//! - Incremental keystroke prefix cache + cooperative cancellation
//! - Zero-registry `memmap2` + `blake3` snapshot persistence

pub mod engine;
pub mod persistence;
pub mod pool;
pub mod query;
pub mod signature;
pub mod store;

pub use engine::{
    IndexBuildInfo, IndexerMode, default_snapshot_path, index_directory, index_volume,
    load_persisted_index, persist_index,
};
pub use persistence::{MmapSnapshotView, load_snapshot_mmap, save_snapshot};
pub use pool::SearchPool;
pub use query::{
    ParsedQuery, SearchMode, SearchReport, SearchResult, SearchSession, SortOrder, fuzzy_score,
};
pub use signature::{
    compute_signature, filter_signatures_indices, query_char_mask, query_substring_mask,
};
pub use store::{
    ExtensionInterner, FLAG_HIDDEN, FLAG_IS_DIR, FLAG_MIXED_CASE, FLAG_REPARSE, FLAG_SYSTEM,
    FLAG_TOMBSTONE, FileIndex, IndexMemoryBreakdown, IndexedVolumeMeta, NameSpan, OrigNameRef,
    ROOT_PARENT,
};
