//! Zero-registry `memmap2` snapshot persistence (`%LOCALAPPDATA%\LappyTools\file_index.bin`).
//!
//! Stores all SoA columns contiguously with a fast 64-bit FNV-1a integrity checksum so
//! warm restarts map and hydrate 1,000,000+ entries in milliseconds.

use crate::store::{
    ExtensionInterner, FileIndex, IndexedVolumeMeta, NameSpan, OrigNameRef,
};
use memmap2::Mmap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::mem::size_of;
use std::path::Path;

const MAGIC: &[u8; 4] = b"LIDX";
const FORMAT_VERSION: u32 = 1;
const HEADER_SIZE: usize = 64;

/// Read-only zero-copy `memmap2` view over a persisted `file_index.bin` snapshot.
pub struct MmapSnapshotView {
    _mmap: Mmap,
    pub entry_count: usize,
    pub hot_slab_len: usize,
}

impl MmapSnapshotView {
    /// Maps a snapshot file directly into virtual memory without copying SoA slabs.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: Snapshot files are written atomically via `.tmp` + rename and validated before reading.
        let mmap = unsafe { Mmap::map(&file)? };
        let hdr = parse_header(&mmap)?;
        Ok(Self {
            _mmap: mmap,
            entry_count: hdr.entry_count as usize,
            hot_slab_len: hdr.lower_slab_len as usize,
        })
    }
}

struct SnapshotHeader {
    entry_count: u64,
    lower_slab_len: u64,
    orig_refs_count: u64,
    orig_slab_len: u64,
    ext_count: u64,
    volume_count: u64,
    checksum: u64,
}

fn fast_checksum_64(bytes: &[u8]) -> u64 {
    let digest = blake3::hash(bytes);
    let b = digest.as_bytes();
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn parse_header(data: &[u8]) -> io::Result<SnapshotHeader> {
    if data.len() < HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot shorter than header",
        ));
    }
    if &data[0..4] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid LIDX magic",
        ));
    }
    let ver = u32::from_le_bytes(data[4..8].try_into().unwrap());
    if ver != FORMAT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported snapshot version {ver}"),
        ));
    }
    Ok(SnapshotHeader {
        entry_count: u64::from_le_bytes(data[8..16].try_into().unwrap()),
        lower_slab_len: u64::from_le_bytes(data[16..24].try_into().unwrap()),
        orig_refs_count: u64::from_le_bytes(data[24..32].try_into().unwrap()),
        orig_slab_len: u64::from_le_bytes(data[32..40].try_into().unwrap()),
        ext_count: u64::from_le_bytes(data[40..48].try_into().unwrap()),
        volume_count: u64::from_le_bytes(data[48..56].try_into().unwrap()),
        checksum: u64::from_le_bytes(data[56..64].try_into().unwrap()),
    })
}

fn slice_as_bytes<T>(slice: &[T]) -> &[u8] {
    // SAFETY: All SoA structs (`NameSpan`, `OrigNameRef`, primitives) are plain-old-data `#[repr(C)]` types.
    unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), std::mem::size_of_val(slice)) }
}

fn read_pod_vec<T: Copy + Default>(data: &[u8], off: &mut usize, count: usize) -> io::Result<Vec<T>> {
    let byte_len = count
        .checked_mul(size_of::<T>())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "snapshot size overflow"))?;
    let end = off
        .checked_add(byte_len)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "snapshot offset overflow"))?;
    if end > data.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated snapshot payload",
        ));
    }
    let mut vec = vec![T::default(); count];
    // SAFETY: `vec` has `byte_len` allocated bytes and `T` is `Copy`.
    unsafe {
        std::ptr::copy_nonoverlapping(
            data[*off..end].as_ptr(),
            vec.as_mut_ptr().cast::<u8>(),
            byte_len,
        );
    }
    *off = end;
    Ok(vec)
}

/// Atomically writes `index` to `path` via a `.tmp` sibling and returns bytes written.
pub fn save_snapshot(index: &FileIndex, path: &Path) -> io::Result<u64> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("bin.tmp");

    let mut payload = Vec::with_capacity(index.memory_breakdown().total_bytes + 4096);
    payload.extend_from_slice(&index.name_lower_slab);
    payload.extend_from_slice(slice_as_bytes(&index.name_spans));
    payload.extend_from_slice(slice_as_bytes(&index.sig_masks));
    payload.extend_from_slice(slice_as_bytes(&index.parents));
    payload.extend_from_slice(slice_as_bytes(&index.sizes));
    payload.extend_from_slice(slice_as_bytes(&index.mtimes));
    payload.extend_from_slice(slice_as_bytes(&index.flags));
    payload.extend_from_slice(slice_as_bytes(&index.orig_refs));
    payload.extend_from_slice(&index.name_orig_slab);

    for ext in &index.ext_table.names {
        let bytes = ext.as_bytes();
        let len = bytes.len().min(u16::MAX as usize) as u16;
        payload.extend_from_slice(&len.to_le_bytes());
        payload.extend_from_slice(&bytes[..len as usize]);
    }
    for vol in &index.volumes {
        payload.extend_from_slice(&(vol.drive_letter as u32).to_le_bytes());
        payload.extend_from_slice(&vol.root_slot.to_le_bytes());
        payload.extend_from_slice(&vol.journal_id.to_le_bytes());
        payload.extend_from_slice(&vol.last_usn.to_le_bytes());
    }

    let checksum = fast_checksum_64(&payload);
    let mut header = [0u8; HEADER_SIZE];
    header[0..4].copy_from_slice(MAGIC);
    header[4..8].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    header[8..16].copy_from_slice(&(index.len() as u64).to_le_bytes());
    header[16..24].copy_from_slice(&(index.name_lower_slab.len() as u64).to_le_bytes());
    header[24..32].copy_from_slice(&(index.orig_refs.len() as u64).to_le_bytes());
    header[32..40].copy_from_slice(&(index.name_orig_slab.len() as u64).to_le_bytes());
    header[40..48].copy_from_slice(&(index.ext_table.names.len() as u64).to_le_bytes());
    header[48..56].copy_from_slice(&(index.volumes.len() as u64).to_le_bytes());
    header[56..64].copy_from_slice(&checksum.to_le_bytes());

    {
        let file = File::create(&tmp_path)?;
        let mut writer = BufWriter::with_capacity(1024 * 1024, file);
        writer.write_all(&header)?;
        writer.write_all(&payload)?;
        writer.flush()?;
    }

    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path)?;
    Ok((HEADER_SIZE + payload.len()) as u64)
}

/// Memory-maps `path` via `memmap2`, verifies integrity checksum, and hydrates a [`FileIndex`].
pub fn load_snapshot_mmap(path: &Path) -> io::Result<FileIndex> {
    let file = File::open(path)?;
    // SAFETY: Snapshot is verified via header magic, version, bounds, and checksum.
    let mmap = unsafe { Mmap::map(&file)? };
    let hdr = parse_header(&mmap)?;
    let payload = &mmap[HEADER_SIZE..];
    if fast_checksum_64(payload) != hdr.checksum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot checksum mismatch",
        ));
    }

    let n = hdr.entry_count as usize;
    let mut off = 0usize;

    let slab_len = hdr.lower_slab_len as usize;
    if off + slab_len > payload.len() {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "bad slab len"));
    }
    let name_lower_slab = payload[off..off + slab_len].to_vec();
    off += slab_len;

    // `Default` helper wrappers for zero-init POD vectors.
    #[derive(Clone, Copy, Default)]
    #[repr(C)]
    struct RawSpan(u32, u16, u16);
    #[derive(Clone, Copy, Default)]
    #[repr(C)]
    struct RawOrig(u32, u32, u16, u16);

    let raw_spans: Vec<RawSpan> = read_pod_vec(payload, &mut off, n)?;
    let name_spans: Vec<NameSpan> = raw_spans
        .into_iter()
        .map(|s| NameSpan {
            offset: s.0,
            len: s.1,
            ext_id: s.2,
        })
        .collect();
    let sig_masks: Vec<u64> = read_pod_vec(payload, &mut off, n)?;
    let parents: Vec<u32> = read_pod_vec(payload, &mut off, n)?;
    let sizes: Vec<u64> = read_pod_vec(payload, &mut off, n)?;
    let mtimes: Vec<u32> = read_pod_vec(payload, &mut off, n)?;
    let flags: Vec<u16> = read_pod_vec(payload, &mut off, n)?;

    let raw_orig: Vec<RawOrig> = read_pod_vec(payload, &mut off, hdr.orig_refs_count as usize)?;
    let orig_refs: Vec<OrigNameRef> = raw_orig
        .into_iter()
        .map(|r| OrigNameRef {
            slot: r.0,
            offset: r.1,
            len: r.2,
            _pad: r.3,
        })
        .collect();

    let orig_slab_len = hdr.orig_slab_len as usize;
    if off + orig_slab_len > payload.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "bad orig slab len",
        ));
    }
    let name_orig_slab = payload[off..off + orig_slab_len].to_vec();
    off += orig_slab_len;

    let mut ext_table = ExtensionInterner {
        names: Vec::with_capacity(hdr.ext_count as usize),
        map: Default::default(),
    };
    for i in 0..hdr.ext_count as usize {
        if off + 2 > payload.len() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "bad ext len"));
        }
        let len = u16::from_le_bytes([payload[off], payload[off + 1]]) as usize;
        off += 2;
        if off + len > payload.len() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "bad ext str"));
        }
        let s = std::str::from_utf8(&payload[off..off + len])
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf8 ext"))?
            .to_owned();
        off += len;
        if i > 0 && !s.is_empty() {
            ext_table.map.insert(s.clone(), i as u16);
        }
        ext_table.names.push(s);
    }

    let mut volumes = Vec::with_capacity(hdr.volume_count as usize);
    for _ in 0..hdr.volume_count as usize {
        if off + 24 > payload.len() {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "bad vol"));
        }
        let ch = u32::from_le_bytes(payload[off..off + 4].try_into().unwrap());
        let root_slot = u32::from_le_bytes(payload[off + 4..off + 8].try_into().unwrap());
        let journal_id = u64::from_le_bytes(payload[off + 8..off + 16].try_into().unwrap());
        let last_usn = i64::from_le_bytes(payload[off + 16..off + 24].try_into().unwrap());
        off += 24;
        volumes.push(IndexedVolumeMeta {
            drive_letter: char::from_u32(ch).unwrap_or('C'),
            root_slot,
            journal_id,
            last_usn,
        });
    }

    let tombstone_count = flags.iter().filter(|&&f| (f & crate::store::FLAG_TOMBSTONE) != 0).count();

    Ok(FileIndex {
        name_lower_slab,
        name_spans,
        sig_masks,
        parents,
        sizes,
        mtimes,
        flags,
        orig_refs,
        name_orig_slab,
        ext_table,
        volumes,
        mft_to_slot: Vec::new(),
        version: 1,
        tombstone_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_snapshot_via_memmap2() {
        let idx = FileIndex::generate_synthetic(5_000);
        let dir = std::env::temp_dir().join("lappy_indexer_test_snap");
        let path = dir.join("test_index.bin");
        let written = save_snapshot(&idx, &path).expect("save should succeed");
        assert!(written > 0);

        let view = MmapSnapshotView::open(&path).expect("mmap view should open");
        assert_eq!(view.entry_count, 5_000);
        drop(view);

        let loaded = load_snapshot_mmap(&path).expect("hydrate should succeed");
        assert_eq!(loaded.len(), idx.len());
        assert_eq!(loaded.display_name(4999), idx.display_name(4999));

        let mut p1 = String::new();
        let mut p2 = String::new();
        idx.resolve_path(4999, &mut p1);
        loaded.resolve_path(4999, &mut p2);
        assert_eq!(p1, p2);

        let _ = fs::remove_dir_all(&dir);
    }
}
