//! Ultra-compact Structure-of-Arrays (SoA) file index arena.
//!
//! Splits **hot** search columns (`name_lower_slab`, `name_spans`, `sig_masks`) from **warm/cold**
//! metadata (`parents`, `sizes`, `mtimes`, `flags`, `orig_refs`) with zero per-file heap
//! allocations and lazy path reconstruction only for top-K displayed results.

use crate::signature::compute_signature;
use lappy_win32::{
    CrawledTree, NTFS_ROOT_RECORD_ID, RECORD_FLAG_HIDDEN, RECORD_FLAG_IS_DIR, RECORD_FLAG_REPARSE,
    RECORD_FLAG_SYSTEM, RawFileRecord, UsnChangeEvent, UsnChangeKind, UsnJournalCheckpoint,
};
use rustc_hash::FxHashMap;
use std::mem::size_of;

pub const ROOT_PARENT: u32 = u32::MAX;

pub const FLAG_IS_DIR: u16 = RECORD_FLAG_IS_DIR;
pub const FLAG_HIDDEN: u16 = RECORD_FLAG_HIDDEN;
pub const FLAG_SYSTEM: u16 = RECORD_FLAG_SYSTEM;
pub const FLAG_REPARSE: u16 = RECORD_FLAG_REPARSE;
pub const FLAG_TOMBSTONE: u16 = 1 << 4;
pub const FLAG_MIXED_CASE: u16 = 1 << 5;

/// Packed 8-byte hot slice descriptor into `name_lower_slab` + interned extension ID.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameSpan {
    pub offset: u32,
    pub len: u16,
    pub ext_id: u16,
}

/// Sparse 12-byte original-case descriptor stored only for filenames containing uppercase ASCII.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrigNameRef {
    pub slot: u32,
    pub offset: u32,
    pub len: u16,
    pub _pad: u16,
}

/// Volume tracking metadata (used for USN Journal delta sync and mmap snapshot validation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedVolumeMeta {
    pub drive_letter: char,
    pub root_slot: u32,
    pub journal_id: u64,
    pub last_usn: i64,
}

/// Exact in-memory byte accounting of all SoA slabs and lookup tables.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IndexMemoryBreakdown {
    pub entry_count: usize,
    pub live_count: usize,
    pub dir_count: usize,
    pub hot_bytes: usize,
    pub cold_bytes: usize,
    pub orig_bytes: usize,
    pub lookup_bytes: usize,
    pub total_bytes: usize,
    pub bytes_per_entry: f64,
}

/// Interned lowercase file extensions (`0` = no extension).
#[derive(Clone, Debug)]
pub struct ExtensionInterner {
    pub names: Vec<String>,
    pub map: FxHashMap<String, u16>,
}

impl Default for ExtensionInterner {
    fn default() -> Self {
        Self {
            names: vec![String::new()],
            map: FxHashMap::default(),
        }
    }
}

impl ExtensionInterner {
    /// Interns a lowercased extension (without leading `.`), returning `0` if empty or table full.
    pub fn intern(&mut self, ext_lower: &str) -> u16 {
        if ext_lower.is_empty() {
            return 0;
        }
        if let Some(&id) = self.map.get(ext_lower) {
            return id;
        }
        if self.names.len() >= u16::MAX as usize {
            return 0;
        }
        let id = self.names.len() as u16;
        let owned = ext_lower.to_owned();
        self.names.push(owned.clone());
        self.map.insert(owned, id);
        id
    }

    /// Looks up an existing lowercased extension ID (`0` if never seen).
    #[must_use]
    pub fn lookup(&self, ext_lower: &str) -> Option<u16> {
        if ext_lower.is_empty() {
            Some(0)
        } else {
            self.map.get(ext_lower).copied()
        }
    }

    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let vec_bytes = self.names.capacity() * size_of::<String>()
            + self.names.iter().map(String::capacity).sum::<usize>();
        let map_bytes = self.map.capacity() * (size_of::<String>() + size_of::<u16>() + 8)
            + self.map.keys().map(String::capacity).sum::<usize>();
        vec_bytes + map_bytes
    }
}

/// Extracts the lowercased extension slice from a lowercased filename (`is_dir` -> `""`).
#[inline]
#[must_use]
pub fn extract_extension_lower(lower_name: &str, is_dir: bool) -> &str {
    if is_dir {
        return "";
    }
    match lower_name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < lower_name.len() => {
            let ext = &lower_name[dot + 1..];
            if ext.len() <= 16 { ext } else { "" }
        }
        _ => "",
    }
}

/// Cache-friendly Structure-of-Arrays (SoA) file index.
#[derive(Clone, Debug)]
pub struct FileIndex {
    // Hot search arrays (36 B + variable name bytes per file)
    pub name_lower_slab: Vec<u8>,
    pub name_spans: Vec<NameSpan>,
    pub sig_masks: Vec<u64>,

    // Tree & cold metadata arrays
    pub parents: Vec<u32>,
    pub sizes: Vec<u64>,
    pub mtimes: Vec<u32>,
    pub flags: Vec<u16>,

    // Sparse original-case strings (only for entries containing uppercase ASCII)
    pub orig_refs: Vec<OrigNameRef>,
    pub name_orig_slab: Vec<u8>,

    pub ext_table: ExtensionInterner,
    pub volumes: Vec<IndexedVolumeMeta>,
    pub mft_to_slot: Vec<FxHashMap<u64, u32>>,
    pub version: u64,
    pub tombstone_count: usize,
}

impl Default for FileIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl FileIndex {
    #[must_use]
    pub fn new() -> Self {
        Self {
            name_lower_slab: Vec::new(),
            name_spans: Vec::new(),
            sig_masks: Vec::new(),
            parents: Vec::new(),
            sizes: Vec::new(),
            mtimes: Vec::new(),
            flags: Vec::new(),
            orig_refs: Vec::new(),
            name_orig_slab: Vec::new(),
            ext_table: ExtensionInterner::default(),
            volumes: Vec::new(),
            mft_to_slot: Vec::new(),
            version: 1,
            tombstone_count: 0,
        }
    }

    #[must_use]
    pub fn with_capacity(entries: usize, avg_name_len: usize) -> Self {
        Self {
            name_lower_slab: Vec::with_capacity(entries.saturating_mul(avg_name_len)),
            name_spans: Vec::with_capacity(entries),
            sig_masks: Vec::with_capacity(entries),
            parents: Vec::with_capacity(entries),
            sizes: Vec::with_capacity(entries),
            mtimes: Vec::with_capacity(entries),
            flags: Vec::with_capacity(entries),
            orig_refs: Vec::with_capacity(entries / 4),
            name_orig_slab: Vec::with_capacity((entries / 4).saturating_mul(avg_name_len)),
            ext_table: ExtensionInterner::default(),
            volumes: Vec::new(),
            mft_to_slot: Vec::new(),
            version: 1,
            tombstone_count: 0,
        }
    }

    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.name_spans.len()
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name_spans.is_empty()
    }

    /// Appends a single file/directory entry into the SoA arenas and returns its dense `u32` slot.
    pub fn push_entry(
        &mut self,
        parent: u32,
        name: &str,
        size: u64,
        mtime_unix_secs: u32,
        base_flags: u16,
    ) -> u32 {
        let slot = self.name_spans.len() as u32;
        let is_dir = (base_flags & FLAG_IS_DIR) != 0;

        let lower_offset = self.name_lower_slab.len() as u32;
        let mut has_upper = false;
        let name_bytes = name.as_bytes();
        let clipped_len = name_bytes.len().min(u16::MAX as usize - 1);
        let clipped_bytes = &name_bytes[..clipped_len];

        self.name_lower_slab.reserve(clipped_len + 1);
        for &b in clipped_bytes {
            if b.is_ascii_uppercase() {
                has_upper = true;
                self.name_lower_slab.push(b + 32);
            } else {
                self.name_lower_slab.push(b);
            }
        }
        let lower_slice = &self.name_lower_slab[lower_offset as usize..];
        let sig = compute_signature(lower_slice);
        let ext_id = {
            let lower_str = std::str::from_utf8(lower_slice).unwrap_or("");
            let ext = extract_extension_lower(lower_str, is_dir);
            self.ext_table.intern(ext)
        };
        // NUL terminator keeps each entry cleanly delimited inside the contiguous slab.
        self.name_lower_slab.push(0);

        let mut flags = base_flags;
        if has_upper {
            flags |= FLAG_MIXED_CASE;
            let orig_offset = self.name_orig_slab.len() as u32;
            self.name_orig_slab.extend_from_slice(clipped_bytes);
            self.orig_refs.push(OrigNameRef {
                slot,
                offset: orig_offset,
                len: clipped_len as u16,
                _pad: 0,
            });
        }

        self.name_spans.push(NameSpan {
            offset: lower_offset,
            len: clipped_len as u16,
            ext_id,
        });
        self.sig_masks.push(sig);
        self.parents.push(parent);
        self.sizes.push(size);
        self.mtimes.push(mtime_unix_secs);
        self.flags.push(flags);

        slot
    }

    /// Returns the lowercased UTF-8 filename slice for `slot`.
    #[inline]
    #[must_use]
    pub fn lower_name_bytes(&self, slot: u32) -> &[u8] {
        let span = self.name_spans[slot as usize];
        let start = span.offset as usize;
        &self.name_lower_slab[start..start + span.len as usize]
    }

    /// Returns the original-case display name for `slot` (falling back to lowercased slice when all-lowercase).
    #[must_use]
    pub fn display_name(&self, slot: u32) -> &str {
        let idx = slot as usize;
        if (self.flags[idx] & FLAG_MIXED_CASE) != 0 {
            if let Ok(pos) = self.orig_refs.binary_search_by_key(&slot, |r| r.slot) {
                let r = self.orig_refs[pos];
                let start = r.offset as usize;
                if let Ok(s) = std::str::from_utf8(&self.name_orig_slab[start..start + r.len as usize])
                {
                    return s;
                }
            }
        }
        std::str::from_utf8(self.lower_name_bytes(slot)).unwrap_or("")
    }

    /// Lazily reconstructs the full Windows path for `slot` into `out` (called only for top-K hits).
    pub fn resolve_path(&self, slot: u32, out: &mut String) {
        out.clear();
        let mut chain: [u32; 64] = [0; 64];
        let mut depth = 0usize;
        let mut cur = slot;

        while (cur as usize) < self.parents.len() && depth < chain.len() {
            chain[depth] = cur;
            depth += 1;
            let parent = self.parents[cur as usize];
            if parent == ROOT_PARENT || parent == cur {
                break;
            }
            cur = parent;
        }

        for i in (0..depth).rev() {
            if i + 1 < depth {
                out.push('\\');
            }
            out.push_str(self.display_name(chain[i]));
        }
    }

    /// Builds a [`FileIndex`] from a [`CrawledTree`] in a single zero-overhead pass.
    #[must_use]
    pub fn from_crawled_tree(tree: CrawledTree) -> Self {
        let mut index = Self::with_capacity(tree.entries.len(), 22);
        for entry in tree.entries {
            index.push_entry(
                entry.parent_slot,
                &entry.name,
                entry.size,
                entry.mtime_unix_secs,
                entry.flags,
            );
        }
        index
    }

    /// Builds a [`FileIndex`] from raw NTFS `$MFT` or `FSCTL_ENUM_USN_DATA` records.
    #[must_use]
    pub fn from_mft_records(
        drive_letter: char,
        records: Vec<RawFileRecord>,
        checkpoint: Option<UsnJournalCheckpoint>,
    ) -> Self {
        let mut index = Self::with_capacity(records.len() + 1, 22);
        let root_name = format!("{}:", drive_letter.to_ascii_uppercase());
        let root_slot = index.push_entry(ROOT_PARENT, &root_name, 0, 0, FLAG_IS_DIR);

        let mut id_map: FxHashMap<u64, u32> = FxHashMap::default();
        id_map.reserve(records.len());
        id_map.insert(NTFS_ROOT_RECORD_ID, root_slot);

        let mut parent_mft_ids = Vec::with_capacity(records.len() + 1);
        parent_mft_ids.push(u64::MAX);

        for rec in &records {
            if rec.file_id == NTFS_ROOT_RECORD_ID && rec.name == "." {
                continue;
            }
            let slot = index.push_entry(
                root_slot,
                &rec.name,
                rec.size,
                rec.mtime_unix_secs,
                rec.flags,
            );
            id_map.insert(rec.file_id, slot);
            parent_mft_ids.push(rec.parent_id);
        }

        // Second pass resolves dense `u32` parent links now that all directories exist in `id_map`.
        for (slot, &parent_fid) in parent_mft_ids.iter().enumerate().skip(1) {
            if let Some(&parent_slot) = id_map.get(&parent_fid) {
                index.parents[slot] = parent_slot;
            } else {
                index.parents[slot] = root_slot;
            }
        }

        let (journal_id, last_usn) = checkpoint.map_or((0, 0), |c| (c.journal_id, c.next_usn));
        index.volumes.push(IndexedVolumeMeta {
            drive_letter: drive_letter.to_ascii_uppercase(),
            root_slot,
            journal_id,
            last_usn,
        });
        index.mft_to_slot.push(id_map);
        index
    }

    /// Applies incremental NTFS `$UsnJrnl` change events in O(1) per record.
    pub fn apply_usn_events(&mut self, volume_idx: usize, events: &[UsnChangeEvent]) {
        if volume_idx >= self.volumes.len() || events.is_empty() {
            return;
        }
        let root_slot = self.volumes[volume_idx].root_slot;

        for ev in events {
            match ev.kind {
                UsnChangeKind::Delete | UsnChangeKind::RenameOld => {
                    if let Some(&slot) = self.mft_to_slot[volume_idx].get(&ev.file_id) {
                        if (self.flags[slot as usize] & FLAG_TOMBSTONE) == 0 {
                            self.flags[slot as usize] |= FLAG_TOMBSTONE;
                            self.tombstone_count += 1;
                        }
                    }
                }
                UsnChangeKind::Create | UsnChangeKind::RenameNew => {
                    if let Some(&old_slot) = self.mft_to_slot[volume_idx].get(&ev.file_id) {
                        if (self.flags[old_slot as usize] & FLAG_TOMBSTONE) == 0 {
                            self.flags[old_slot as usize] |= FLAG_TOMBSTONE;
                            self.tombstone_count += 1;
                        }
                    }
                    let parent_slot = self.mft_to_slot[volume_idx]
                        .get(&ev.parent_id)
                        .copied()
                        .unwrap_or(root_slot);
                    let new_slot = self.push_entry(parent_slot, &ev.name, 0, 0, ev.flags);
                    self.mft_to_slot[volume_idx].insert(ev.file_id, new_slot);
                }
                UsnChangeKind::DataModified | UsnChangeKind::BasicInfoChange | UsnChangeKind::Other => {
                    // Metadata stays valid; size refreshes lazily if inspected.
                }
            }
            if ev.usn > self.volumes[volume_idx].last_usn {
                self.volumes[volume_idx].last_usn = ev.usn;
            }
        }
        self.version = self.version.wrapping_add(1);
    }

    /// Reclaims tombstone slots when deleted entries accumulate.
    pub fn compact_tombstones(&mut self) {
        if self.tombstone_count == 0 {
            return;
        }
        let live = self.len().saturating_sub(self.tombstone_count);
        let mut rebuilt = Self::with_capacity(live, 22);
        let mut remap = vec![ROOT_PARENT; self.len()];

        for old_slot in 0..self.len() {
            if (self.flags[old_slot] & FLAG_TOMBSTONE) != 0 {
                continue;
            }
            let name = self.display_name(old_slot as u32).to_owned();
            let base_flags = self.flags[old_slot] & !(FLAG_TOMBSTONE | FLAG_MIXED_CASE);
            let new_slot = rebuilt.push_entry(
                self.parents[old_slot],
                &name,
                self.sizes[old_slot],
                self.mtimes[old_slot],
                base_flags,
            );
            remap[old_slot] = new_slot;
        }

        for p in &mut rebuilt.parents {
            if *p != ROOT_PARENT && (*p as usize) < remap.len() {
                let mapped = remap[*p as usize];
                *p = if mapped == ROOT_PARENT { 0 } else { mapped };
            }
        }

        rebuilt.volumes = self.volumes.clone();
        for v in &mut rebuilt.volumes {
            if (v.root_slot as usize) < remap.len() && remap[v.root_slot as usize] != ROOT_PARENT {
                v.root_slot = remap[v.root_slot as usize];
            }
        }
        rebuilt.mft_to_slot = self
            .mft_to_slot
            .iter()
            .map(|map| {
                map.iter()
                    .filter_map(|(&fid, &old_slot)| {
                        let ns = *remap.get(old_slot as usize)?;
                        (ns != ROOT_PARENT).then_some((fid, ns))
                    })
                    .collect()
            })
            .collect();
        rebuilt.version = self.version.wrapping_add(1);
        *self = rebuilt;
    }

    /// Computes exact SoA RAM footprint across hot, cold, original-case, and lookup tables.
    #[must_use]
    pub fn memory_breakdown(&self) -> IndexMemoryBreakdown {
        let entry_count = self.len();
        let dir_count = self
            .flags
            .iter()
            .filter(|&&f| (f & FLAG_IS_DIR) != 0 && (f & FLAG_TOMBSTONE) == 0)
            .count();

        let hot_bytes = self.name_lower_slab.capacity()
            + self.name_spans.capacity() * size_of::<NameSpan>()
            + self.sig_masks.capacity() * size_of::<u64>();
        let cold_bytes = self.parents.capacity() * size_of::<u32>()
            + self.sizes.capacity() * size_of::<u64>()
            + self.mtimes.capacity() * size_of::<u32>()
            + self.flags.capacity() * size_of::<u16>();
        let orig_bytes =
            self.orig_refs.capacity() * size_of::<OrigNameRef>() + self.name_orig_slab.capacity();
        let mft_map_bytes: usize = self
            .mft_to_slot
            .iter()
            .map(|m| m.capacity() * (size_of::<u64>() + size_of::<u32>() + 8))
            .sum();
        let lookup_bytes = self.ext_table.heap_bytes() + mft_map_bytes;
        let total_bytes = hot_bytes + cold_bytes + orig_bytes + lookup_bytes;

        IndexMemoryBreakdown {
            entry_count,
            live_count: entry_count.saturating_sub(self.tombstone_count),
            dir_count,
            hot_bytes,
            cold_bytes,
            orig_bytes,
            lookup_bytes,
            total_bytes,
            bytes_per_entry: if entry_count > 0 {
                total_bytes as f64 / entry_count as f64
            } else {
                0.0
            },
        }
    }

    /// Generates a deterministic, realistic Windows directory tree of `count` entries for benchmarking.
    #[must_use]
    pub fn generate_synthetic(count: usize) -> Self {
        const TOP_DIRS: [&str; 8] = [
            "Windows",
            "Program Files",
            "Users",
            "ML_Projects",
            "Games",
            "Tools",
            "Data",
            "SDKs",
        ];
        const SUB_DIRS: [&str; 12] = [
            "src",
            "target",
            "assets",
            "docs",
            "include",
            "bin",
            "shaders",
            "tests",
            "cache",
            "config",
            "models",
            "scripts",
        ];
        const PREFIXES: [&str; 16] = [
            "config",
            "LappyTaskbar",
            "readme",
            "Cargo",
            "compositor",
            "invoice",
            "System32",
            "backdrop",
            "telemetry",
            "window_mgr",
            "kernel_log",
            "AppSettings",
            "shader_glass",
            "database",
            "benchmark",
            "UserProfile",
        ];
        const EXTS: [&str; 12] = [
            "rs", "toml", "json", "md", "exe", "dll", "png", "wgsl", "log", "pdf", "txt", "bin",
        ];

        let mut index = Self::with_capacity(count, 22);
        if count == 0 {
            return index;
        }
        let root_slot = index.push_entry(ROOT_PARENT, "C:", 0, 1_750_000_000, FLAG_IS_DIR);
        if count == 1 {
            return index;
        }

        let mut dir_slots = Vec::with_capacity((count / 10).max(64));
        for d in TOP_DIRS {
            if index.len() >= count {
                break;
            }
            let s = index.push_entry(root_slot, d, 0, 1_750_000_000, FLAG_IS_DIR);
            dir_slots.push(s);
        }

        let target_dirs = (count / 12).max(dir_slots.len());
        let mut dir_seq = 0usize;
        while index.len() < count && dir_slots.len() < target_dirs {
            let parent = dir_slots[dir_seq % dir_slots.len()];
            let sub = SUB_DIRS[dir_seq % SUB_DIRS.len()];
            let name = if dir_seq < 64 {
                sub.to_owned()
            } else {
                format!("{sub}_{}", dir_seq / SUB_DIRS.len())
            };
            let s = index.push_entry(parent, &name, 0, 1_750_000_000 + (dir_seq as u32 % 100_000), FLAG_IS_DIR);
            dir_slots.push(s);
            dir_seq += 1;
        }

        let mut file_seq = 0usize;
        while index.len() < count {
            let parent = dir_slots[file_seq % dir_slots.len()];
            let prefix = PREFIXES[(file_seq * 7 + 3) % PREFIXES.len()];
            let ext = EXTS[(file_seq * 5 + 1) % EXTS.len()];
            let name = format!("{prefix}_{file_seq}.{ext}");
            let size = (((file_seq as u64).wrapping_mul(2654435761)) % 25_000_000) + 128;
            let mtime = 1_740_000_000 + ((file_seq as u32).wrapping_mul(17) % 25_000_000);
            index.push_entry(parent, &name, size, mtime, 0);
            file_seq += 1;
        }

        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_index_reconstructs_full_paths_and_mixed_case() {
        let idx = FileIndex::generate_synthetic(2_000);
        assert_eq!(idx.len(), 2_000);
        let bd = idx.memory_breakdown();
        assert!(bd.bytes_per_entry < 120.0);

        let mut path = String::new();
        idx.resolve_path(1_999, &mut path);
        assert!(path.starts_with("C:\\"));
        assert!(path.contains('.'));
    }

    #[test]
    fn mft_records_resolve_parents_and_apply_usn_deltas() {
        let recs = vec![
            RawFileRecord {
                file_id: 20,
                parent_id: NTFS_ROOT_RECORD_ID,
                name: "Projects".to_owned(),
                size: 0,
                mtime_unix_secs: 100,
                flags: FLAG_IS_DIR,
            },
            RawFileRecord {
                file_id: 21,
                parent_id: 20,
                name: "Lappy.rs".to_owned(),
                size: 4096,
                mtime_unix_secs: 200,
                flags: 0,
            },
        ];
        let mut idx = FileIndex::from_mft_records('C', recs, None);
        let mut path = String::new();
        idx.resolve_path(2, &mut path);
        assert_eq!(path, "C:\\Projects\\Lappy.rs");

        idx.apply_usn_events(
            0,
            &[UsnChangeEvent {
                usn: 500,
                file_id: 21,
                parent_id: 20,
                name: "LappyRenamed.rs".to_owned(),
                is_dir: false,
                flags: 0,
                reason: 0,
                kind: UsnChangeKind::RenameNew,
            }],
        );
        assert_eq!(idx.tombstone_count, 1);
        idx.compact_tombstones();
        assert_eq!(idx.tombstone_count, 0);
        assert_eq!(idx.len(), 3);
    }
}
