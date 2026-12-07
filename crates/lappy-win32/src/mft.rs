//! Direct NTFS Master File Table (`$MFT`) raw reader, `FSCTL_ENUM_USN_DATA` fallback,
//! and real-time `$UsnJrnl` (`FSCTL_READ_USN_JOURNAL`) change stream.
//!
//! Pure binary parsers (`apply_usa_fixup`, `parse_data_runlist`, `parse_mft_record`)
//! operate on byte slices and are unit-tested without Administrator privileges.

use std::collections::HashMap;

pub const RECORD_FLAG_IS_DIR: u16 = 1 << 0;
pub const RECORD_FLAG_HIDDEN: u16 = 1 << 1;
pub const RECORD_FLAG_SYSTEM: u16 = 1 << 2;
pub const RECORD_FLAG_REPARSE: u16 = 1 << 3;

/// NTFS root directory MFT record index (`\`).
pub const NTFS_ROOT_RECORD_ID: u64 = 5;

/// NTFS `FILE_NAME` namespace values.
const NAMESPACE_DOS: u8 = 2;

/// Local Windows volume metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeInfo {
    pub letter: char,
    pub root_path: String,
    pub fs_name: String,
    pub is_ntfs: bool,
    pub is_fixed: bool,
    pub serial: u32,
}

/// Checkpoint for incremental `$UsnJrnl` synchronization and `memmap2` snapshot validation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsnJournalCheckpoint {
    pub journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
}

/// Single file/directory record extracted from raw `$MFT` or `FSCTL_ENUM_USN_DATA`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawFileRecord {
    pub file_id: u64,
    pub parent_id: u64,
    pub name: String,
    pub size: u64,
    pub mtime_unix_secs: u32,
    pub flags: u16,
}

/// High-level classification of an NTFS USN change record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsnChangeKind {
    Create,
    Delete,
    RenameOld,
    RenameNew,
    DataModified,
    BasicInfoChange,
    Other,
}

/// Incremental change event emitted by `FSCTL_READ_USN_JOURNAL`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnChangeEvent {
    pub usn: i64,
    pub file_id: u64,
    pub parent_id: u64,
    pub name: String,
    pub is_dir: bool,
    pub flags: u16,
    pub reason: u32,
    pub kind: UsnChangeKind,
}

/// Errors returned when querying or tailing the NTFS USN Journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsnPollError {
    AccessDenied,
    JournalNotActive,
    JournalWrapped,
    Io(String),
}

/// Converts a Windows `FILETIME` (100-ns intervals since 1601-01-01) to Unix seconds (`u32`).
#[inline]
#[must_use]
pub fn ntfs_filetime_to_unix_secs(filetime_100ns: u64) -> u32 {
    const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;
    let secs = filetime_100ns / 10_000_000;
    secs.saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
        .min(u32::MAX as u64) as u32
}

/// Applies the NTFS Update Sequence Array (USA) fixup in-place on a single MFT record buffer.
///
/// Restores the last 2 bytes of each sector overwritten with the sequence check word.
pub fn apply_usa_fixup(record: &mut [u8], sector_size: usize) -> Result<(), &'static str> {
    if record.len() < 48 || sector_size < 64 {
        return Err("mft record or sector size too small");
    }
    if &record[0..4] != b"FILE" {
        return Err("missing FILE signature");
    }

    let usa_offset = u16::from_le_bytes([record[4], record[5]]) as usize;
    let usa_count = u16::from_le_bytes([record[6], record[7]]) as usize;

    if usa_count < 2 || usa_offset < 42 {
        return Err("invalid USA header");
    }
    let usa_end = usa_offset.saturating_add(usa_count * 2);
    if usa_end > record.len() {
        return Err("USA array exceeds record length");
    }

    let usn = [record[usa_offset], record[usa_offset + 1]];
    let num_sectors = usa_count - 1;
    let mut array_idx = usa_offset + 2;

    for sector_idx in 1..=num_sectors {
        let tail_offset = sector_idx * sector_size;
        if tail_offset < 2 || tail_offset > record.len() {
            return Err("sector tail outside record");
        }
        let pos = tail_offset - 2;
        if record[pos] != usn[0] || record[pos + 1] != usn[1] {
            return Err("USA sequence number mismatch");
        }
        record[pos] = record[array_idx];
        record[pos + 1] = record[array_idx + 1];
        array_idx += 2;
    }

    Ok(())
}

/// Decodes an NTFS non-resident `$DATA` runlist into `(absolute_lcn, cluster_count)` extents.
///
/// Sparse runs (`offset_len == 0`) are skipped as they have no physical LCN.
#[must_use]
pub fn parse_data_runlist(runlist: &[u8]) -> Vec<(i64, u64)> {
    let mut extents = Vec::new();
    let mut idx = 0usize;
    let mut current_lcn: i64 = 0;

    while idx < runlist.len() {
        let header = runlist[idx];
        idx += 1;
        if header == 0 {
            break;
        }
        let len_bytes = (header & 0x0F) as usize;
        let off_bytes = ((header >> 4) & 0x0F) as usize;

        if len_bytes == 0 || len_bytes > 8 || off_bytes > 8 {
            break;
        }
        if idx + len_bytes + off_bytes > runlist.len() {
            break;
        }

        let mut cluster_count = 0u64;
        for b in 0..len_bytes {
            cluster_count |= u64::from(runlist[idx + b]) << (b * 8);
        }
        idx += len_bytes;

        if off_bytes == 0 {
            // Sparse run: no physical LCN.
            continue;
        }

        let mut rel_lcn: i64 = 0;
        for b in 0..off_bytes {
            rel_lcn |= i64::from(runlist[idx + b]) << (b * 8);
        }
        // Sign-extend negative relative LCN offsets.
        let sign_bit = 1i64 << (off_bytes * 8 - 1);
        if (rel_lcn & sign_bit) != 0 && off_bytes < 8 {
            rel_lcn |= !((1i64 << (off_bytes * 8)) - 1);
        }
        idx += off_bytes;

        current_lcn = current_lcn.saturating_add(rel_lcn);
        if current_lcn >= 0 && cluster_count > 0 {
            extents.push((current_lcn, cluster_count));
        }
    }

    extents
}

#[inline]
fn utf16le_to_string(bytes: &[u8]) -> Option<String> {
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

#[inline]
fn dos_attrs_to_record_flags(dos_attrs: u32, is_dir: bool) -> u16 {
    let mut flags = if is_dir { RECORD_FLAG_IS_DIR } else { 0 };
    if (dos_attrs & 0x0002) != 0 {
        flags |= RECORD_FLAG_HIDDEN;
    }
    if (dos_attrs & 0x0004) != 0 {
        flags |= RECORD_FLAG_SYSTEM;
    }
    if (dos_attrs & 0x0400) != 0 {
        flags |= RECORD_FLAG_REPARSE;
    }
    flags
}

struct CandidateName {
    parent_id: u64,
    namespace: u8,
    name: String,
    fallback_mtime: u32,
    fallback_size: u64,
    fallback_flags: u32,
}

/// Parses a single raw NTFS MFT record into zero or more [`RawFileRecord`]s (preserving hard links).
///
/// Mutates `record` in-place to apply the USA fixup array with zero temporary allocations.
pub fn parse_mft_record(
    record: &mut [u8],
    record_index: u64,
    sector_size: usize,
    out: &mut Vec<RawFileRecord>,
) {
    if record.len() < 48 || &record[0..4] != b"FILE" {
        return;
    }

    let mft_flags = u16::from_le_bytes([record[22], record[23]]);
    // Bit 0 = IN_USE; skip deleted / free records immediately before USA fixup.
    if (mft_flags & 0x0001) == 0 {
        return;
    }
    let is_dir = (mft_flags & 0x0002) != 0;

    // Base MFT file reference at bytes 32..40: non-zero means this is an extension record.
    let base_ref = u64::from_le_bytes([
        record[32], record[33], record[34], record[35], record[36], record[37], record[38],
        record[39],
    ]) & 0x0000_FFFF_FFFF_FFFF;
    if base_ref != 0 {
        return;
    }

    if apply_usa_fixup(record, sector_size).is_err() {
        return;
    }

    let first_attr = u16::from_le_bytes([record[20], record[21]]) as usize;
    let bytes_in_use = u32::from_le_bytes([record[24], record[25], record[26], record[27]]) as usize;
    let limit = bytes_in_use.min(record.len());
    if first_attr >= limit {
        return;
    }

    let mut std_mtime: Option<u32> = None;
    let mut std_dos_flags: Option<u32> = None;
    let mut data_size: Option<u64> = None;
    let mut candidates: Vec<CandidateName> = Vec::with_capacity(2);

    let mut off = first_attr;
    while off + 16 <= limit {
        let attr_type =
            u32::from_le_bytes([record[off], record[off + 1], record[off + 2], record[off + 3]]);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes([
            record[off + 4],
            record[off + 5],
            record[off + 6],
            record[off + 7],
        ]) as usize;
        if attr_len < 16 || off + attr_len > limit {
            break;
        }

        let non_resident = record[off + 8];
        let attr_name_len = record[off + 9];

        match attr_type {
            // $STANDARD_INFORMATION (always resident)
            0x10 if non_resident == 0 && attr_len >= 24 => {
                let val_len = u32::from_le_bytes([
                    record[off + 16],
                    record[off + 17],
                    record[off + 18],
                    record[off + 19],
                ]) as usize;
                let val_off = u16::from_le_bytes([record[off + 20], record[off + 21]]) as usize;
                if val_len >= 36 && off + val_off + 36 <= limit {
                    let c = &record[off + val_off..off + val_off + val_len];
                    let mtime_raw = u64::from_le_bytes(c[8..16].try_into().unwrap_or([0; 8]));
                    let dos_flags = u32::from_le_bytes(c[32..36].try_into().unwrap_or([0; 4]));
                    std_mtime = Some(ntfs_filetime_to_unix_secs(mtime_raw));
                    std_dos_flags = Some(dos_flags);
                }
            }
            // $FILE_NAME (always resident)
            0x30 if non_resident == 0 && attr_len >= 24 => {
                let val_len = u32::from_le_bytes([
                    record[off + 16],
                    record[off + 17],
                    record[off + 18],
                    record[off + 19],
                ]) as usize;
                let val_off = u16::from_le_bytes([record[off + 20], record[off + 21]]) as usize;
                if val_len >= 66 && off + val_off + val_len <= limit {
                    let c = &record[off + val_off..off + val_off + val_len];
                    let parent_raw = u64::from_le_bytes(c[0..8].try_into().unwrap_or([0; 8]));
                    let parent_id = parent_raw & 0x0000_FFFF_FFFF_FFFF;
                    let fn_mtime_raw = u64::from_le_bytes(c[16..24].try_into().unwrap_or([0; 8]));
                    let fn_real_size = u64::from_le_bytes(c[48..56].try_into().unwrap_or([0; 8]));
                    let fn_flags = u32::from_le_bytes(c[56..60].try_into().unwrap_or([0; 4]));
                    let name_chars = c[64] as usize;
                    let namespace = c[65];
                    let name_end = 66 + name_chars * 2;
                    if name_chars > 0 && name_end <= c.len() {
                        if let Some(name) = utf16le_to_string(&c[66..name_end]) {
                            candidates.push(CandidateName {
                                parent_id,
                                namespace,
                                name,
                                fallback_mtime: ntfs_filetime_to_unix_secs(fn_mtime_raw),
                                fallback_size: fn_real_size,
                                fallback_flags: fn_flags,
                            });
                        }
                    }
                }
            }
            // Default unnamed $DATA stream
            0x80 if attr_name_len == 0 && data_size.is_none() => {
                if non_resident == 0 && attr_len >= 24 {
                    let val_len = u32::from_le_bytes([
                        record[off + 16],
                        record[off + 17],
                        record[off + 18],
                        record[off + 19],
                    ]) as u64;
                    data_size = Some(val_len);
                } else if non_resident != 0 && attr_len >= 56 {
                    let real_size = u64::from_le_bytes([
                        record[off + 48],
                        record[off + 49],
                        record[off + 50],
                        record[off + 51],
                        record[off + 52],
                        record[off + 53],
                        record[off + 54],
                        record[off + 55],
                    ]);
                    data_size = Some(real_size);
                }
            }
            _ => {}
        }

        off += attr_len;
    }

    if candidates.is_empty() {
        return;
    }

    // Deduplicate DOS 8.3 short names when a Win32/POSIX long name exists under the same parent,
    // while keeping genuine hard links (multiple distinct parents or non-DOS names).
    let mut best_per_parent: HashMap<u64, Vec<usize>> = HashMap::new();
    for (idx, cand) in candidates.iter().enumerate() {
        best_per_parent.entry(cand.parent_id).or_default().push(idx);
    }

    for (_parent_id, idxs) in best_per_parent {
        let has_non_dos = idxs
            .iter()
            .any(|&i| candidates[i].namespace != NAMESPACE_DOS);
        for idx in idxs {
            let cand = &candidates[idx];
            if has_non_dos && cand.namespace == NAMESPACE_DOS {
                continue;
            }
            // Skip NTFS internal metafiles ($MFT, $LogFile, $Bitmap, etc.) at root except root itself,
            // matching Everything's default clean view.
            if cand.parent_id == NTFS_ROOT_RECORD_ID
                && record_index < 24
                && cand.name.starts_with('$')
            {
                continue;
            }
            let size = if is_dir {
                0
            } else {
                data_size.unwrap_or(cand.fallback_size)
            };
            let mtime = std_mtime.unwrap_or(cand.fallback_mtime);
            let dos_flags = std_dos_flags.unwrap_or(cand.fallback_flags);
            out.push(RawFileRecord {
                file_id: record_index,
                parent_id: cand.parent_id,
                name: cand.name.clone(),
                size,
                mtime_unix_secs: mtime,
                flags: dos_attrs_to_record_flags(dos_flags, is_dir),
            });
        }
    }
}

/// Extracts physical `$DATA` extents `(absolute_lcn, cluster_count)` and total `$MFT` byte length
/// from MFT Record 0 (after USA fixup). Returns `None` if Record 0 uses an external `$ATTRIBUTE_LIST`.
#[must_use]
pub fn parse_mft_record0_extents(
    record0: &mut [u8],
    sector_size: usize,
) -> Option<(Vec<(i64, u64)>, u64)> {
    if apply_usa_fixup(record0, sector_size).is_err() {
        return None;
    }
    let first_attr = u16::from_le_bytes([record0[20], record0[21]]) as usize;
    let bytes_in_use =
        u32::from_le_bytes([record0[24], record0[25], record0[26], record0[27]]) as usize;
    let limit = bytes_in_use.min(record0.len());
    let mut off = first_attr;
    let mut has_attr_list = false;
    let mut found: Option<(Vec<(i64, u64)>, u64)> = None;

    while off + 16 <= limit {
        let attr_type = u32::from_le_bytes([
            record0[off],
            record0[off + 1],
            record0[off + 2],
            record0[off + 3],
        ]);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes([
            record0[off + 4],
            record0[off + 5],
            record0[off + 6],
            record0[off + 7],
        ]) as usize;
        if attr_len < 16 || off + attr_len > limit {
            break;
        }
        if attr_type == 0x20 {
            has_attr_list = true;
        } else if attr_type == 0x80 && record0[off + 8] != 0 && record0[off + 9] == 0 && attr_len >= 64
        {
            let runlist_off = u16::from_le_bytes([record0[off + 32], record0[off + 33]]) as usize;
            let real_size = u64::from_le_bytes([
                record0[off + 48],
                record0[off + 49],
                record0[off + 50],
                record0[off + 51],
                record0[off + 52],
                record0[off + 53],
                record0[off + 54],
                record0[off + 55],
            ]);
            if runlist_off < attr_len {
                let extents = parse_data_runlist(&record0[off + runlist_off..off + attr_len]);
                if !extents.is_empty() {
                    found = Some((extents, real_size));
                }
            }
        }
        off += attr_len;
    }

    if has_attr_list { None } else { found }
}

/// Enumerates mounted Windows filesystem volumes (e.g. `C:\`, `D:\`).
#[must_use]
pub fn enumerate_local_volumes() -> Vec<VolumeInfo> {
    #[cfg(target_os = "windows")]
    {
        win_imp::enumerate_local_volumes()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// Queries the active NTFS USN Journal metadata for `drive_letter`.
pub fn query_usn_journal(drive_letter: char) -> Result<UsnJournalCheckpoint, UsnPollError> {
    #[cfg(target_os = "windows")]
    {
        win_imp::query_usn_journal(drive_letter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = drive_letter;
        Err(UsnPollError::Io("not supported on this OS".to_owned()))
    }
}

/// Scans an entire NTFS volume by streaming raw `$MFT` extents in parallel (requires elevation).
///
/// Automatically falls back to [`scan_volume_usn_enum`] if `$MFT` uses an external `$ATTRIBUTE_LIST`.
pub fn scan_volume_raw_mft(
    drive_letter: char,
) -> Result<(Vec<RawFileRecord>, Option<UsnJournalCheckpoint>), String> {
    #[cfg(target_os = "windows")]
    {
        win_imp::scan_volume_raw_mft(drive_letter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = drive_letter;
        Err("raw MFT scanning requires Windows".to_owned())
    }
}

/// Scans an NTFS volume using `FSCTL_ENUM_USN_DATA` (requires elevation).
pub fn scan_volume_usn_enum(
    drive_letter: char,
) -> Result<(Vec<RawFileRecord>, Option<UsnJournalCheckpoint>), String> {
    #[cfg(target_os = "windows")]
    {
        win_imp::scan_volume_usn_enum(drive_letter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = drive_letter;
        Err("USN enumeration requires Windows".to_owned())
    }
}

/// Reads incremental USN change records since `checkpoint.next_usn` and advances `checkpoint.next_usn`.
pub fn poll_usn_journal(
    drive_letter: char,
    checkpoint: &mut UsnJournalCheckpoint,
    timeout_ms: u64,
) -> Result<Vec<UsnChangeEvent>, UsnPollError> {
    #[cfg(target_os = "windows")]
    {
        win_imp::poll_usn_journal(drive_letter, checkpoint, timeout_ms)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (drive_letter, checkpoint, timeout_ms);
        Err(UsnPollError::Io("USN journal requires Windows".to_owned()))
    }
}

#[cfg(target_os = "windows")]
mod win_imp {
    use super::*;
    use std::ffi::OsString;
    use std::mem::{MaybeUninit, size_of};
    use std::os::windows::ffi::OsStringExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_HANDLE_EOF, ERROR_JOURNAL_ENTRY_DELETED,
        ERROR_JOURNAL_NOT_ACTIVE, GENERIC_READ, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_BEGIN, FILE_FLAG_SEQUENTIAL_SCAN,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
        GetLogicalDriveStringsW, GetVolumeInformationW, OPEN_EXISTING, ReadFile, SetFilePointerEx,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_ENUM_USN_DATA, FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL,
        FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0, NTFS_VOLUME_DATA_BUFFER, READ_USN_JOURNAL_DATA_V0,
        USN_JOURNAL_DATA_V0, USN_REASON_BASIC_INFO_CHANGE, USN_REASON_DATA_EXTEND,
        USN_REASON_DATA_OVERWRITE, USN_REASON_DATA_TRUNCATION, USN_REASON_FILE_CREATE,
        USN_REASON_FILE_DELETE, USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME,
        USN_RECORD_V2, USN_RECORD_V3,
    };

    const DRIVE_FIXED_VAL: u32 = 3;

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                // SAFETY: `self.0` is an open Win32 handle owned exclusively by this wrapper.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn open_volume_handle(drive_letter: char) -> Result<OwnedHandle, u32> {
        let wide: Vec<u16> = format!("\\\\.\\{}:", drive_letter.to_ascii_uppercase())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated UTF-16 volume device path.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_SEQUENTIAL_SCAN,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: Thread-local last error from `CreateFileW`.
            Err(unsafe { GetLastError() })
        } else {
            Ok(OwnedHandle(handle))
        }
    }

    pub fn enumerate_local_volumes() -> Vec<VolumeInfo> {
        let mut buf = vec![0u16; 512];
        // SAFETY: `buf` is a writable UTF-16 buffer of length `buf.len()`.
        let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
        if len == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for slice in buf[..len.min(buf.len())].split(|&c| c == 0) {
            if slice.is_empty() {
                continue;
            }
            let root = OsString::from_wide(slice).to_string_lossy().into_owned();
            let Some(letter) = root.chars().next() else {
                continue;
            };
            let wide_root: Vec<u16> = slice.iter().copied().chain(std::iter::once(0)).collect();
            // SAFETY: `wide_root` is NUL-terminated.
            let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
            let mut fs_buf = [0u16; 64];
            let mut serial = 0u32;
            // SAFETY: Valid NUL-terminated root path and writable buffers.
            let ok = unsafe {
                GetVolumeInformationW(
                    wide_root.as_ptr(),
                    ptr::null_mut(),
                    0,
                    &raw mut serial,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    fs_buf.as_mut_ptr(),
                    fs_buf.len() as u32,
                )
            };
            let fs_name = if ok != 0 {
                let end = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
                OsString::from_wide(&fs_buf[..end])
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::new()
            };
            out.push(VolumeInfo {
                letter: letter.to_ascii_uppercase(),
                root_path: root,
                is_ntfs: fs_name.eq_ignore_ascii_case("NTFS"),
                is_fixed: drive_type == DRIVE_FIXED_VAL,
                fs_name,
                serial,
            });
        }
        out
    }

    fn query_journal_on_handle(handle: HANDLE) -> Result<UsnJournalCheckpoint, UsnPollError> {
        let mut data: USN_JOURNAL_DATA_V0 = unsafe { MaybeUninit::zeroed().assume_init() };
        let mut bytes_ret = 0u32;
        // SAFETY: Output buffer matches `FSCTL_QUERY_USN_JOURNAL`.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_QUERY_USN_JOURNAL,
                ptr::null(),
                0,
                (&raw mut data).cast(),
                size_of::<USN_JOURNAL_DATA_V0>() as u32,
                &raw mut bytes_ret,
                ptr::null_mut(),
            )
        };
        if ok != 0 {
            Ok(UsnJournalCheckpoint {
                journal_id: data.UsnJournalID,
                first_usn: data.FirstUsn,
                next_usn: data.NextUsn,
            })
        } else {
            // SAFETY: Thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            Err(map_usn_err(err))
        }
    }

    fn map_usn_err(err: u32) -> UsnPollError {
        if err == ERROR_ACCESS_DENIED {
            UsnPollError::AccessDenied
        } else if err == ERROR_JOURNAL_NOT_ACTIVE {
            UsnPollError::JournalNotActive
        } else if err == ERROR_JOURNAL_ENTRY_DELETED {
            UsnPollError::JournalWrapped
        } else {
            UsnPollError::Io(format!("Win32 error {err}"))
        }
    }

    pub fn query_usn_journal(drive_letter: char) -> Result<UsnJournalCheckpoint, UsnPollError> {
        let handle = open_volume_handle(drive_letter).map_err(map_usn_err)?;
        query_journal_on_handle(handle.0)
    }

    fn read_exact_at(handle: HANDLE, byte_offset: i64, buf: &mut [u8]) -> Result<usize, u32> {
        // SAFETY: `SetFilePointerEx` + `ReadFile` on valid volume handle and mutable buffer.
        unsafe {
            let mut new_pos = 0i64;
            if SetFilePointerEx(handle, byte_offset, &raw mut new_pos, FILE_BEGIN) == 0 {
                return Err(GetLastError());
            }
            let mut total = 0usize;
            while total < buf.len() {
                let to_read = (buf.len() - total).min(u32::MAX as usize) as u32;
                let mut read = 0u32;
                if ReadFile(
                    handle,
                    buf[total..].as_mut_ptr(),
                    to_read,
                    &raw mut read,
                    ptr::null_mut(),
                ) == 0
                {
                    return Err(GetLastError());
                }
                if read == 0 {
                    break;
                }
                total += read as usize;
            }
            Ok(total)
        }
    }

    pub fn scan_volume_raw_mft(
        drive_letter: char,
    ) -> Result<(Vec<RawFileRecord>, Option<UsnJournalCheckpoint>), String> {
        let handle = open_volume_handle(drive_letter)
            .map_err(|e| format!("open \\\\.\\{}: failed (Win32 error {e})", drive_letter))?;

        let mut vol_data: NTFS_VOLUME_DATA_BUFFER = unsafe { MaybeUninit::zeroed().assume_init() };
        let mut bytes_ret = 0u32;
        // SAFETY: Output buffer matches `FSCTL_GET_NTFS_VOLUME_DATA`.
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_GET_NTFS_VOLUME_DATA,
                ptr::null(),
                0,
                (&raw mut vol_data).cast(),
                size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
                &raw mut bytes_ret,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            // SAFETY: Thread-local Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(format!(
                "FSCTL_GET_NTFS_VOLUME_DATA failed on {}:\\ (Win32 error {err})",
                drive_letter
            ));
        }

        let sector_size = (vol_data.BytesPerSector as usize).max(512);
        let cluster_size = (vol_data.BytesPerCluster as usize).max(sector_size);
        let record_size = (vol_data.BytesPerFileRecordSegment as usize).max(1024);

        let mut rec0 = vec![0u8; record_size];
        let rec0_off = vol_data.MftStartLcn * cluster_size as i64;
        if read_exact_at(handle.0, rec0_off, &mut rec0).unwrap_or(0) < record_size {
            drop(handle);
            return scan_volume_usn_enum(drive_letter);
        }

        let Some((extents, mft_real_size)) = parse_mft_record0_extents(&mut rec0, sector_size)
        else {
            drop(handle);
            return scan_volume_usn_enum(drive_letter);
        };

        let checkpoint = query_journal_on_handle(handle.0).ok();
        let total_records_est = (mft_real_size as usize) / record_size;
        let mut all_records = Vec::with_capacity(total_records_est / 2);

        // Stream in 4 MiB chunks aligned to `record_size` & `sector_size` for peak NVMe throughput.
        let chunk_target = 4 * 1024 * 1024;
        let chunk_bytes = (chunk_target / record_size).max(1) * record_size;
        let mut io_buf = vec![0u8; chunk_bytes];
        let mut record_index_base: u64 = 0;
        let mut remaining_mft_bytes = mft_real_size;

        for (lcn, clusters) in extents {
            if remaining_mft_bytes == 0 {
                break;
            }
            let extent_bytes = (clusters * cluster_size as u64).min(remaining_mft_bytes);
            let mut extent_pos = 0u64;
            let base_byte_off = lcn * cluster_size as i64;

            while extent_pos < extent_bytes {
                let to_read = ((extent_bytes - extent_pos) as usize).min(chunk_bytes);
                let aligned_read = (to_read / record_size) * record_size;
                if aligned_read == 0 {
                    break;
                }
                let got = read_exact_at(
                    handle.0,
                    base_byte_off + extent_pos as i64,
                    &mut io_buf[..aligned_read],
                )
                .map_err(|e| format!("ReadFile($MFT) failed (Win32 error {e})"))?;
                let usable = (got / record_size) * record_size;
                if usable == 0 {
                    break;
                }

                let threads = crate::process_metrics::logical_cpu_count().clamp(1, 16);
                let total_recs = usable / record_size;
                let recs_per_thread = (total_recs + threads - 1) / threads;
                let bytes_per_thread = recs_per_thread.max(1) * record_size;

                let mut thread_results: Vec<Vec<RawFileRecord>> = Vec::with_capacity(threads);
                std::thread::scope(|s| {
                    let mut handles = Vec::with_capacity(threads);
                    let mut base_rec = record_index_base;
                    for slice in io_buf[..usable].chunks_mut(bytes_per_thread) {
                        let count = (slice.len() / record_size) as u64;
                        let start_idx = base_rec;
                        base_rec += count;
                        handles.push(s.spawn(move || {
                            let mut local = Vec::with_capacity(count as usize);
                            for (i, rec_buf) in slice.chunks_mut(record_size).enumerate() {
                                parse_mft_record(
                                    rec_buf,
                                    start_idx + i as u64,
                                    sector_size,
                                    &mut local,
                                );
                            }
                            local
                        }));
                    }
                    for h in handles {
                        if let Ok(v) = h.join() {
                            thread_results.push(v);
                        }
                    }
                });

                for v in thread_results {
                    all_records.extend(v);
                }
                let recs_done = (usable / record_size) as u64;
                record_index_base += recs_done;
                extent_pos += usable as u64;
                remaining_mft_bytes = remaining_mft_bytes.saturating_sub(usable as u64);
            }
        }

        Ok((all_records, checkpoint))
    }

    pub fn scan_volume_usn_enum(
        drive_letter: char,
    ) -> Result<(Vec<RawFileRecord>, Option<UsnJournalCheckpoint>), String> {
        let handle = open_volume_handle(drive_letter)
            .map_err(|e| format!("open \\\\.\\{}: failed (Win32 error {e})", drive_letter))?;
        let checkpoint = query_journal_on_handle(handle.0).ok();

        let high_usn = checkpoint.map_or(i64::MAX, |c| c.next_usn);
        let mut enum_data = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: high_usn,
        };
        let mut buf = vec![0u8; 256 * 1024];
        let mut out = Vec::with_capacity(262_144);

        loop {
            let mut bytes_ret = 0u32;
            // SAFETY: Valid input/output buffers for `FSCTL_ENUM_USN_DATA`.
            let ok = unsafe {
                DeviceIoControl(
                    handle.0,
                    FSCTL_ENUM_USN_DATA,
                    (&raw const enum_data).cast(),
                    size_of::<MFT_ENUM_DATA_V0>() as u32,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &raw mut bytes_ret,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                // SAFETY: Thread-local Win32 error code.
                let err = unsafe { GetLastError() };
                if err == ERROR_HANDLE_EOF {
                    break;
                }
                return Err(format!(
                    "FSCTL_ENUM_USN_DATA failed on {}:\\ (Win32 error {err})",
                    drive_letter
                ));
            }
            let total = bytes_ret as usize;
            if total < 8 {
                break;
            }
            enum_data.StartFileReferenceNumber =
                u64::from_le_bytes(buf[0..8].try_into().unwrap_or([0; 8]));

            let mut off = 8usize;
            while off + 8 <= total {
                let rec_len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4]))
                    as usize;
                let major_ver = u16::from_le_bytes([buf[off + 4], buf[off + 5]]);
                if rec_len < 16 || off + rec_len > total {
                    break;
                }
                if let Some(rec) = parse_usn_buffer_record(&buf[off..off + rec_len], major_ver) {
                    out.push(RawFileRecord {
                        file_id: rec.file_id,
                        parent_id: rec.parent_id,
                        name: rec.name,
                        size: 0,
                        mtime_unix_secs: 0,
                        flags: rec.flags,
                    });
                }
                off += rec_len;
            }
        }

        Ok((out, checkpoint))
    }

    struct ParsedUsn {
        usn: i64,
        file_id: u64,
        parent_id: u64,
        name: String,
        flags: u16,
        reason: u32,
    }

    fn parse_usn_buffer_record(slice: &[u8], major_ver: u16) -> Option<ParsedUsn> {
        if major_ver == 2 && slice.len() >= size_of::<USN_RECORD_V2>() {
            // SAFETY: Length verified; `read_unaligned` handles arbitrary record packing.
            let rec = unsafe { ptr::read_unaligned(slice.as_ptr().cast::<USN_RECORD_V2>()) };
            let name_off = rec.FileNameOffset as usize;
            let name_len = rec.FileNameLength as usize;
            if name_off + name_len <= slice.len() {
                let name = utf16le_to_string(&slice[name_off..name_off + name_len])?;
                let is_dir = (rec.FileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
                return Some(ParsedUsn {
                    usn: rec.Usn,
                    file_id: rec.FileReferenceNumber & 0x0000_FFFF_FFFF_FFFF,
                    parent_id: rec.ParentFileReferenceNumber & 0x0000_FFFF_FFFF_FFFF,
                    name,
                    flags: dos_attrs_to_record_flags(rec.FileAttributes, is_dir),
                    reason: rec.Reason,
                });
            }
        } else if major_ver == 3 && slice.len() >= size_of::<USN_RECORD_V3>() {
            // SAFETY: Length verified; `read_unaligned` handles arbitrary record packing.
            let rec = unsafe { ptr::read_unaligned(slice.as_ptr().cast::<USN_RECORD_V3>()) };
            let name_off = rec.FileNameOffset as usize;
            let name_len = rec.FileNameLength as usize;
            if name_off + name_len <= slice.len() {
                let name = utf16le_to_string(&slice[name_off..name_off + name_len])?;
                let is_dir = (rec.FileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let fid = u64::from_le_bytes(rec.FileReferenceNumber.Identifier[0..8].try_into().ok()?);
                let pid =
                    u64::from_le_bytes(rec.ParentFileReferenceNumber.Identifier[0..8].try_into().ok()?);
                return Some(ParsedUsn {
                    usn: rec.Usn,
                    file_id: fid & 0x0000_FFFF_FFFF_FFFF,
                    parent_id: pid & 0x0000_FFFF_FFFF_FFFF,
                    name,
                    flags: dos_attrs_to_record_flags(rec.FileAttributes, is_dir),
                    reason: rec.Reason,
                });
            }
        }
        None
    }

    fn classify_reason(reason: u32) -> UsnChangeKind {
        if (reason & USN_REASON_FILE_DELETE) != 0 {
            UsnChangeKind::Delete
        } else if (reason & USN_REASON_RENAME_OLD_NAME) != 0 {
            UsnChangeKind::RenameOld
        } else if (reason & USN_REASON_RENAME_NEW_NAME) != 0 {
            UsnChangeKind::RenameNew
        } else if (reason & USN_REASON_FILE_CREATE) != 0 {
            UsnChangeKind::Create
        } else if (reason
            & (USN_REASON_DATA_OVERWRITE | USN_REASON_DATA_EXTEND | USN_REASON_DATA_TRUNCATION))
            != 0
        {
            UsnChangeKind::DataModified
        } else if (reason & USN_REASON_BASIC_INFO_CHANGE) != 0 {
            UsnChangeKind::BasicInfoChange
        } else {
            UsnChangeKind::Other
        }
    }

    pub fn poll_usn_journal(
        drive_letter: char,
        checkpoint: &mut UsnJournalCheckpoint,
        timeout_ms: u64,
    ) -> Result<Vec<UsnChangeEvent>, UsnPollError> {
        let handle = open_volume_handle(drive_letter).map_err(map_usn_err)?;
        let input = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: checkpoint.next_usn,
            ReasonMask: 0xFFFF_FFFF,
            ReturnOnlyOnClose: 0,
            Timeout: timeout_ms,
            BytesToWaitFor: if timeout_ms > 0 { 1 } else { 0 },
            UsnJournalID: checkpoint.journal_id,
        };

        let mut buf = vec![0u8; 64 * 1024];
        let mut bytes_ret = 0u32;
        // SAFETY: Input/output buffers match `FSCTL_READ_USN_JOURNAL`.
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_READ_USN_JOURNAL,
                (&raw const input).cast(),
                size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &raw mut bytes_ret,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            // SAFETY: Thread-local Win32 error code.
            return Err(map_usn_err(unsafe { GetLastError() }));
        }
        let total = bytes_ret as usize;
        if total < 8 {
            return Ok(Vec::new());
        }
        checkpoint.next_usn = i64::from_le_bytes(buf[0..8].try_into().unwrap_or([0; 8]));

        let mut events = Vec::new();
        let mut off = 8usize;
        while off + 8 <= total {
            let rec_len =
                u32::from_le_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4])) as usize;
            let major_ver = u16::from_le_bytes([buf[off + 4], buf[off + 5]]);
            if rec_len < 16 || off + rec_len > total {
                break;
            }
            if let Some(rec) = parse_usn_buffer_record(&buf[off..off + rec_len], major_ver) {
                let kind = classify_reason(rec.reason);
                events.push(UsnChangeEvent {
                    usn: rec.usn,
                    file_id: rec.file_id,
                    parent_id: rec.parent_id,
                    name: rec.name,
                    is_dir: (rec.flags & RECORD_FLAG_IS_DIR) != 0,
                    flags: rec.flags,
                    reason: rec.reason,
                    kind,
                });
            }
            off += rec_len;
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_mft_record(name: &str, parent_id: u64, file_size: u64, is_dir: bool) -> Vec<u8> {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        // USA offset = 48, count = 3 (1 USN + 2 sectors of 512 bytes)
        rec[4..6].copy_from_slice(&48u16.to_le_bytes());
        rec[6..8].copy_from_slice(&3u16.to_le_bytes());
        // First attribute offset = 56
        rec[20..22].copy_from_slice(&56u16.to_le_bytes());
        // Flags: IN_USE (1) | optional DIR (2)
        let flags: u16 = if is_dir { 3 } else { 1 };
        rec[22..24].copy_from_slice(&flags.to_le_bytes());

        // Write USA check value and original sector tail bytes
        let usn: u16 = 0x5A3C;
        rec[48..50].copy_from_slice(&usn.to_le_bytes());
        rec[50..52].copy_from_slice(&[0x11, 0x22]); // orig bytes at 510..512
        rec[52..54].copy_from_slice(&[0x33, 0x44]); // orig bytes at 1022..1024

        let mut off = 56usize;
        // Attribute 0x10 ($STANDARD_INFORMATION, resident, 24+48 = 72 bytes)
        rec[off..off + 4].copy_from_slice(&0x10u32.to_le_bytes());
        rec[off + 4..off + 8].copy_from_slice(&72u32.to_le_bytes());
        rec[off + 8] = 0; // resident
        rec[off + 16..off + 20].copy_from_slice(&48u32.to_le_bytes());
        rec[off + 20..off + 22].copy_from_slice(&24u16.to_le_bytes());
        // mtime = 134_000_000_000_000_000 (~2025)
        let ft: u64 = 134_000_000_000_000_000;
        rec[off + 24 + 8..off + 24 + 16].copy_from_slice(&ft.to_le_bytes());
        rec[off + 24 + 32..off + 24 + 36].copy_from_slice(&0x20u32.to_le_bytes());
        off += 72;

        // Attribute 0x30 ($FILE_NAME, resident)
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let val_len = 66 + utf16.len() * 2;
        let attr_len = ((24 + val_len) + 7) & !7;
        rec[off..off + 4].copy_from_slice(&0x30u32.to_le_bytes());
        rec[off + 4..off + 8].copy_from_slice(&(attr_len as u32).to_le_bytes());
        rec[off + 8] = 0;
        rec[off + 16..off + 20].copy_from_slice(&(val_len as u32).to_le_bytes());
        rec[off + 20..off + 22].copy_from_slice(&24u16.to_le_bytes());
        rec[off + 24..off + 32].copy_from_slice(&parent_id.to_le_bytes());
        rec[off + 24 + 64] = utf16.len() as u8;
        rec[off + 24 + 65] = 1; // Win32 namespace
        for (i, unit) in utf16.iter().enumerate() {
            let p = off + 24 + 66 + i * 2;
            rec[p..p + 2].copy_from_slice(&unit.to_le_bytes());
        }
        off += attr_len;

        // Attribute 0x80 ($DATA, non-resident for arbitrary file_size)
        if !is_dir {
            let data_attr_len = 72u32;
            rec[off..off + 4].copy_from_slice(&0x80u32.to_le_bytes());
            rec[off + 4..off + 8].copy_from_slice(&data_attr_len.to_le_bytes());
            rec[off + 8] = 1; // non-resident
            rec[off + 48..off + 56].copy_from_slice(&file_size.to_le_bytes());
            off += data_attr_len as usize;
        }

        // End marker
        rec[off..off + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let bytes_in_use = (off + 8) as u32;
        rec[24..28].copy_from_slice(&bytes_in_use.to_le_bytes());

        // Overwrite sector tails with USN so fixup must restore them
        rec[510..512].copy_from_slice(&usn.to_le_bytes());
        rec[1022..1024].copy_from_slice(&usn.to_le_bytes());
        rec
    }

    #[test]
    fn parses_synthetic_mft_record_with_usa_fixup() {
        let mut rec = make_synthetic_mft_record("Cargo.toml", 42, 123_456, false);
        let mut out = Vec::new();
        parse_mft_record(&mut rec, 100, 512, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].file_id, 100);
        assert_eq!(out[0].parent_id, 42);
        assert_eq!(out[0].name, "Cargo.toml");
        assert_eq!(out[0].size, 123_456);
        assert_eq!(out[0].flags & RECORD_FLAG_IS_DIR, 0);
        assert!(out[0].mtime_unix_secs > 1_700_000_000);
    }

    #[test]
    fn decodes_signed_ntfs_data_runlist_extents() {
        // Run 1: len=1 byte (0x10 clusters), off=2 bytes (+0x0400)
        // Run 2: len=1 byte (0x08 clusters), off=2 bytes (-0x0100 = 0xFF00)
        // End: 0x00
        let runlist = [0x21u8, 0x10, 0x00, 0x04, 0x21, 0x08, 0x00, 0xFF, 0x00];
        let extents = parse_data_runlist(&runlist);
        assert_eq!(extents, vec![(0x0400, 0x10), (0x0300, 0x08)]);
    }

    #[test]
    fn enumerates_local_volumes_on_windows() {
        let vols = enumerate_local_volumes();
        assert!(!vols.is_empty());
        assert!(vols.iter().any(|v| v.letter == 'C'));
    }
}
