//! High-speed unprivileged parallel directory crawler (`FindFirstFileExW` with
//! `FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`) and IOCP `ReadDirectoryChangesW` watcher.

use crate::mft::{
    RECORD_FLAG_HIDDEN, RECORD_FLAG_IS_DIR, RECORD_FLAG_REPARSE, RECORD_FLAG_SYSTEM,
    ntfs_filetime_to_unix_secs,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread::{self, JoinHandle};

/// Single entry produced by [`crawl_directory_parallel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrawledEntry {
    pub parent_slot: u32,
    pub name: String,
    pub size: u64,
    pub mtime_unix_secs: u32,
    pub flags: u16,
}

/// Complete flat directory tree emitted by [`crawl_directory_parallel`].
#[derive(Clone, Debug)]
pub struct CrawledTree {
    pub root: PathBuf,
    pub entries: Vec<CrawledEntry>,
    pub skipped_dirs: usize,
}

/// Live filesystem watch event kind from `ReadDirectoryChangesW`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEventKind {
    Added,
    Removed,
    Modified,
    RenamedOld,
    RenamedNew,
    Overflow,
}

/// Live filesystem notification emitted by [`DirectoryWatcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryWatchEvent {
    pub kind: WatchEventKind,
    pub rel_path: String,
}

/// Crawls `root` in parallel without Admin privileges using `FindFirstFileExW`
/// (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`), skipping reparse-point loops.
pub fn crawl_directory_parallel(root: &Path, num_threads: usize) -> Result<CrawledTree, String> {
    if !root.exists() {
        return Err(format!("path does not exist: {}", root.display()));
    }
    let worker_count = num_threads.clamp(1, 32);

    struct PendingDir {
        parent_slot: u32,
        path: PathBuf,
    }

    struct SharedState {
        queue: Vec<PendingDir>,
        entries: Vec<CrawledEntry>,
        skipped_dirs: usize,
        done: bool,
    }

    let root_name = root
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_owned();

    let state = Arc::new((
        Mutex::new(SharedState {
            queue: vec![PendingDir {
                parent_slot: 0,
                path: root.to_path_buf(),
            }],
            entries: vec![CrawledEntry {
                parent_slot: u32::MAX,
                name: root_name,
                size: 0,
                mtime_unix_secs: 0,
                flags: RECORD_FLAG_IS_DIR,
            }],
            skipped_dirs: 0,
            done: false,
        }),
        Condvar::new(),
    ));
    let active_workers = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let state = Arc::clone(&state);
        let active = Arc::clone(&active_workers);
        handles.push(thread::spawn(move || {
            let mut local_entries: Vec<CrawledEntry> = Vec::with_capacity(256);
            let mut local_subdirs: Vec<(usize, PathBuf)> = Vec::with_capacity(32);
            loop {
                let task = {
                    let (lock, cvar) = &*state;
                    let mut guard = lock.lock().unwrap();
                    loop {
                        if let Some(dir) = guard.queue.pop() {
                            active.fetch_add(1, Ordering::AcqRel);
                            break Some(dir);
                        }
                        if guard.done || active.load(Ordering::Acquire) == 0 {
                            guard.done = true;
                            cvar.notify_all();
                            break None;
                        }
                        guard = cvar.wait(guard).unwrap();
                    }
                };

                let Some(dir) = task else {
                    break;
                };

                local_entries.clear();
                local_subdirs.clear();
                let ok = read_dir_fast(&dir.path, dir.parent_slot, &mut local_entries, &mut local_subdirs);

                {
                    let (lock, cvar) = &*state;
                    let mut guard = lock.lock().unwrap();
                    if !ok {
                        guard.skipped_dirs += 1;
                    } else {
                        let base_slot = guard.entries.len();
                        guard.entries.append(&mut local_entries);
                        for (rel_idx, subpath) in local_subdirs.drain(..) {
                            guard.queue.push(PendingDir {
                                parent_slot: (base_slot + rel_idx) as u32,
                                path: subpath,
                            });
                        }
                    }
                    active.fetch_sub(1, Ordering::AcqRel);
                    if guard.queue.is_empty() && active.load(Ordering::Acquire) == 0 {
                        guard.done = true;
                    }
                    cvar.notify_all();
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    let (lock, _) = &*state;
    let mut guard = lock.lock().unwrap();
    Ok(CrawledTree {
        root: root.to_path_buf(),
        entries: std::mem::take(&mut guard.entries),
        skipped_dirs: guard.skipped_dirs,
    })
}

fn read_dir_fast(
    dir: &Path,
    parent_slot: u32,
    out_entries: &mut Vec<CrawledEntry>,
    out_subdirs: &mut Vec<(usize, PathBuf)>,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        win_imp::read_dir_win32(dir, parent_slot, out_entries, out_subdirs)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return false;
        };
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let Ok(ft) = item.file_type() else {
                continue;
            };
            let is_dir = ft.is_dir() && !ft.is_symlink();
            let (size, mtime) = item
                .metadata()
                .map(|m| {
                    let t = m
                        .modified()
                        .ok()
                        .and_then(|st| st.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs().min(u32::MAX as u64) as u32);
                    (if is_dir { 0 } else { m.len() }, t)
                })
                .unwrap_or((0, 0));
            let rel_idx = out_entries.len();
            out_entries.push(CrawledEntry {
                parent_slot,
                name: name.clone(),
                size,
                mtime_unix_secs: mtime,
                flags: if is_dir { RECORD_FLAG_IS_DIR } else { 0 },
            });
            if is_dir {
                out_subdirs.push((rel_idx, dir.join(name)));
            }
        }
        true
    }
}

/// Non-blocking `ReadDirectoryChangesW` watcher driven by an I/O completion port (`IOCP`).
pub struct DirectoryWatcher {
    stop_flag: Arc<AtomicBool>,
    #[cfg(target_os = "windows")]
    dir_handle_raw: usize,
    thread: Option<JoinHandle<()>>,
}

impl DirectoryWatcher {
    /// Starts watching `root` recursively for filesystem changes with ~0% idle CPU.
    pub fn start(root: PathBuf, tx: Sender<DirectoryWatchEvent>) -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        {
            win_imp::start_watcher(root, tx)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (root, tx);
            Err("DirectoryWatcher requires Windows".to_owned())
        }
    }

    /// Signals the background watcher thread to stop and joins it cleanly.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        #[cfg(target_os = "windows")]
        if self.dir_handle_raw != 0 {
            win_imp::cancel_handle_io(self.dir_handle_raw);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DirectoryWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "windows")]
mod win_imp {
    use super::*;
    use std::ffi::OsString;
    use std::mem::MaybeUninit;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED,
        FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic,
        FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, OPEN_EXISTING,
        ReadDirectoryChangesW, WIN32_FIND_DATAW,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
    };

    fn to_extended_pattern(dir: &Path) -> Vec<u16> {
        let s = dir.to_string_lossy();
        let trimmed = s.trim_end_matches(['\\', '/']);
        let full = if trimmed.starts_with(r"\\?\") || trimmed.starts_with(r"\\.\") {
            format!("{trimmed}\\*")
        } else if let Some(unc_tail) = trimmed.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{unc_tail}\*")
        } else {
            format!(r"\\?\{trimmed}\*")
        };
        full.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_dir_win32(
        dir: &Path,
        parent_slot: u32,
        out_entries: &mut Vec<CrawledEntry>,
        out_subdirs: &mut Vec<(usize, PathBuf)>,
    ) -> bool {
        let pattern = to_extended_pattern(dir);
        let mut find_data: WIN32_FIND_DATAW = unsafe { MaybeUninit::zeroed().assume_init() };
        // SAFETY: `pattern` is NUL-terminated UTF-16 and `find_data` is valid writable memory.
        let handle = unsafe {
            FindFirstFileExW(
                pattern.as_ptr(),
                FindExInfoBasic,
                (&raw mut find_data).cast(),
                FindExSearchNameMatch,
                ptr::null(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }

        loop {
            let name_len = find_data
                .cFileName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(find_data.cFileName.len());
            let slice = &find_data.cFileName[..name_len];

            // Skip "." and ".." without allocating.
            let is_dot = slice == [b'.' as u16] || slice == [b'.' as u16, b'.' as u16];
            if !is_dot && name_len > 0 {
                let name = OsString::from_wide(slice).to_string_lossy().into_owned();
                let attrs = find_data.dwFileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;

                let mut flags = if is_dir { RECORD_FLAG_IS_DIR } else { 0 };
                if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
                    flags |= RECORD_FLAG_HIDDEN;
                }
                if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
                    flags |= RECORD_FLAG_SYSTEM;
                }
                if is_reparse {
                    flags |= RECORD_FLAG_REPARSE;
                }

                let size = if is_dir {
                    0
                } else {
                    ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64)
                };
                let ft = ((find_data.ftLastWriteTime.dwHighDateTime as u64) << 32)
                    | (find_data.ftLastWriteTime.dwLowDateTime as u64);
                let mtime_unix_secs = ntfs_filetime_to_unix_secs(ft);

                let rel_idx = out_entries.len();
                out_entries.push(CrawledEntry {
                    parent_slot,
                    name: name.clone(),
                    size,
                    mtime_unix_secs,
                    flags,
                });

                // Never descend into symlinks/junctions to prevent infinite directory cycles.
                if is_dir && !is_reparse {
                    out_subdirs.push((rel_idx, dir.join(name)));
                }
            }

            // SAFETY: `handle` is an open `FindFirstFileExW` search handle.
            if unsafe { FindNextFileW(handle, &raw mut find_data) } == 0 {
                break;
            }
        }

        // SAFETY: Closes search handle opened by `FindFirstFileExW`.
        unsafe {
            let _ = FindClose(handle);
        }
        true
    }

    pub fn cancel_handle_io(handle_raw: usize) {
        let handle = handle_raw as windows_sys::Win32::Foundation::HANDLE;
        // SAFETY: Best-effort cancellation of pending overlapped `ReadDirectoryChangesW`.
        unsafe {
            let _ = CancelIoEx(handle, ptr::null());
        }
    }

    pub fn start_watcher(
        root: PathBuf,
        tx: Sender<DirectoryWatchEvent>,
    ) -> Result<DirectoryWatcher, String> {
        let wide: Vec<u16> = root
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Opens directory handle for overlapped change notifications.
        let dir_handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if dir_handle == INVALID_HANDLE_VALUE {
            return Err(format!("failed to watch directory: {}", root.display()));
        }

        // SAFETY: Associates `dir_handle` with a dedicated I/O completion port.
        let iocp = unsafe { CreateIoCompletionPort(dir_handle, ptr::null_mut(), 1, 1) };
        if iocp.is_null() {
            unsafe {
                let _ = CloseHandle(dir_handle);
            }
            return Err("CreateIoCompletionPort failed".to_owned());
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let dir_raw = dir_handle as usize;
        let iocp_raw = iocp as usize;

        let thread = thread::spawn(move || {
            let dir_h = dir_raw as windows_sys::Win32::Foundation::HANDLE;
            let iocp_h = iocp_raw as windows_sys::Win32::Foundation::HANDLE;
            let mut buf = vec![0u8; 256 * 1024];
            let notify_mask = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE;

            while !stop_bg.load(Ordering::Acquire) {
                let mut overlapped: OVERLAPPED = unsafe { MaybeUninit::zeroed().assume_init() };
                let mut bytes_dummy = 0u32;
                // SAFETY: `dir_h` is valid overlapped handle and `buf` lives across the queued wait.
                let issued = unsafe {
                    ReadDirectoryChangesW(
                        dir_h,
                        buf.as_mut_ptr().cast(),
                        buf.len() as u32,
                        1,
                        notify_mask,
                        &raw mut bytes_dummy,
                        &raw mut overlapped,
                        None,
                    )
                };
                if issued == 0 {
                    break;
                }

                loop {
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let mut transferred = 0u32;
                    let mut key = 0usize;
                    let mut ov_ptr: *mut OVERLAPPED = ptr::null_mut();
                    // SAFETY: Waits on `iocp_h` with 250 ms timeout so stop requests wake promptly.
                    let ok = unsafe {
                        GetQueuedCompletionStatus(
                            iocp_h,
                            &raw mut transferred,
                            &raw mut key,
                            &raw mut ov_ptr,
                            250,
                        )
                    };
                    if ok != 0 {
                        if transferred == 0 {
                            let _ = tx.send(DirectoryWatchEvent {
                                kind: WatchEventKind::Overflow,
                                rel_path: String::new(),
                            });
                        } else {
                            parse_notify_buffer(&buf[..transferred as usize], &tx);
                        }
                        break;
                    } else if ov_ptr.is_null() {
                        // WAIT_TIMEOUT — check stop_bg and continue waiting.
                        continue;
                    } else {
                        break;
                    }
                }
            }

            // SAFETY: Close both Win32 handles when the watcher thread exits.
            unsafe {
                let _ = CancelIoEx(dir_h, ptr::null());
                let _ = CloseHandle(iocp_h);
                let _ = CloseHandle(dir_h);
            }
        });

        Ok(DirectoryWatcher {
            stop_flag,
            dir_handle_raw: dir_raw,
            thread: Some(thread),
        })
    }

    fn parse_notify_buffer(buf: &[u8], tx: &Sender<DirectoryWatchEvent>) {
        let mut off = 0usize;
        while off + 12 <= buf.len() {
            // SAFETY: Bounds checked; `read_unaligned` handles arbitrary offsets.
            let info =
                unsafe { ptr::read_unaligned(buf[off..].as_ptr().cast::<FILE_NOTIFY_INFORMATION>()) };
            let name_bytes = info.FileNameLength as usize;
            let name_start = off + 12;
            if name_start + name_bytes <= buf.len() {
                let units: Vec<u16> = buf[name_start..name_start + name_bytes]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let rel_path = OsString::from_wide(&units).to_string_lossy().into_owned();
                let kind = match info.Action {
                    FILE_ACTION_ADDED => WatchEventKind::Added,
                    FILE_ACTION_REMOVED => WatchEventKind::Removed,
                    FILE_ACTION_MODIFIED => WatchEventKind::Modified,
                    FILE_ACTION_RENAMED_OLD_NAME => WatchEventKind::RenamedOld,
                    FILE_ACTION_RENAMED_NEW_NAME => WatchEventKind::RenamedNew,
                    _ => WatchEventKind::Modified,
                };
                if tx.send(DirectoryWatchEvent { kind, rel_path }).is_err() {
                    return;
                }
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            off += info.NextEntryOffset as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_crawler_indexes_workspace_crates_dir() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let tree = crawl_directory_parallel(&manifest_dir, 4).expect("crawl should succeed");
        assert!(tree.entries.iter().any(|e| e.name == "Cargo.toml"));
        assert!(tree.entries.iter().any(|e| e.name == "fs_crawl.rs"));
    }
}
