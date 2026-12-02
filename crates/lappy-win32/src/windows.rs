//! Real desktop window enumeration (`EnumWindows` + `DWMWA_CLOAKED`), pinned taskbar
//! `.lnk` shortcut discovery, and `HICON` → `32x32` straight-RGBA pixel extraction.

use std::path::Path;

/// A live top-level desktop window eligible to appear in the Windows taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub exe_path: String,
    pub exe_stem: String,
    pub is_focused: bool,
    pub is_minimized: bool,
}

/// A pinned Windows 11 taskbar shortcut discovered from the user's Quick Launch folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedShortcut {
    pub name: String,
    pub lnk_path: String,
    pub target_exe_stem: Option<String>,
}

/// Extracts the lowercase `.exe` file stem (e.g. `"zen"`, `"explorer"`) referenced inside
/// raw `.lnk` binary bytes by scanning both ASCII and UTF-16LE paths.
#[must_use]
pub fn extract_exe_stem_from_lnk_bytes(bytes: &[u8]) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();

    // 1. Scan ASCII substrings ending with ".exe"
    let mut cur = String::new();
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) {
            cur.push(b as char);
        } else if !cur.is_empty() {
            if let Some(stem) = take_exe_stem(&cur) {
                candidates.push(stem);
            }
            cur.clear();
        }
    }
    if let Some(stem) = take_exe_stem(&cur) {
        candidates.push(stem);
    }

    // 2. Scan UTF-16LE sequences (both 2-byte alignments)
    for offset in [0usize, 1usize] {
        let mut units: Vec<u16> = Vec::new();
        for chunk in bytes[offset..].chunks_exact(2) {
            let u = u16::from_le_bytes([chunk[0], chunk[1]]);
            if (0x20..=0x7E).contains(&u) {
                units.push(u);
            } else if !units.is_empty() {
                let s = String::from_utf16_lossy(&units);
                if let Some(stem) = take_exe_stem(&s) {
                    candidates.push(stem);
                }
                units.clear();
            }
        }
        if !units.is_empty() {
            let s = String::from_utf16_lossy(&units);
            if let Some(stem) = take_exe_stem(&s) {
                candidates.push(stem);
            }
        }
    }

    // Prefer non-system-host candidates when multiple `.exe` paths exist in a shortcut
    candidates
        .iter()
        .find(|s| {
            !matches!(
                s.as_str(),
                "rundll32" | "cmd" | "conhost" | "unins000" | "uninstall"
            )
        })
        .cloned()
        .or_else(|| candidates.into_iter().next())
}

fn take_exe_stem(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let idx = lower.rfind(".exe")?;
    let before = &raw[..idx + 4];
    let file_part = before.rsplit(['\\', '/']).next().unwrap_or(before);
    let stem = Path::new(file_part)
        .file_stem()?
        .to_str()?
        .trim()
        .to_ascii_lowercase();
    if stem.is_empty() || stem.len() > 64 {
        None
    } else {
        Some(stem)
    }
}

/// Initializes COM apartment on the current background worker thread (safe to call once per thread).
pub fn init_com_apartment() {
    #[cfg(target_os = "windows")]
    {
        win_imp::init_com_apartment();
    }
}

/// Enumerates real visible, uncloaked, non-tool top-level windows currently open on the desktop.
#[must_use]
pub fn enumerate_taskbar_windows(exclude_pid: u32) -> Vec<DesktopWindow> {
    #[cfg(target_os = "windows")]
    {
        win_imp::enumerate_taskbar_windows(exclude_pid)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = exclude_pid;
        Vec::new()
    }
}

/// Discovers the user's real pinned Windows taskbar `.lnk` shortcuts.
#[must_use]
pub fn discover_pinned_shortcuts() -> Vec<PinnedShortcut> {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let dir = Path::new(&appdata)
        .join("Microsoft")
        .join("Internet Explorer")
        .join("Quick Launch")
        .join("User Pinned")
        .join("TaskBar");

    let Ok(read_dir) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut shortcuts: Vec<PinnedShortcut> = read_dir
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                return None;
            }
            let name = path.file_stem()?.to_str()?.trim().to_owned();
            if name.is_empty() {
                return None;
            }
            let bytes = std::fs::read(&path).unwrap_or_default();
            let target_exe_stem = extract_exe_stem_from_lnk_bytes(&bytes);
            Some(PinnedShortcut {
                name,
                lnk_path: path.to_string_lossy().into_owned(),
                target_exe_stem,
            })
        })
        .collect();

    shortcuts.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    shortcuts
}

/// Extracts a `32x32` straight-RGBA icon for an open window (`WM_GETICON` / class icon / `.exe`).
#[must_use]
pub fn extract_window_icon_rgba(hwnd: isize, exe_path: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        win_imp::extract_window_icon_rgba(hwnd, exe_path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd, exe_path);
        None
    }
}

/// Extracts a `32x32` straight-RGBA icon from a `.exe` or `.lnk` file via `SHGetFileInfoW`.
#[must_use]
pub fn extract_file_icon_rgba(path: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        win_imp::extract_file_icon_rgba(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        None
    }
}

#[cfg(target_os = "windows")]
mod win_imp {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{MaybeUninit, size_of};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
    };
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DestroyIcon, DrawIconEx, EnumWindows, GCLP_HICON, GCLP_HICONSM, GW_OWNER,
        GWL_EXSTYLE, GetClassLongPtrW, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL,
        ICON_SMALL2, IsIconic, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
        WM_GETICON, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    const ICON_SIZE: i32 = 32;

    pub fn init_com_apartment() {
        // SAFETY: One-time COM apartment init on the calling thread for `SHGetFileInfoW`.
        unsafe {
            let _ = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
        }
    }

    struct EnumState {
        exclude_pid: u32,
        foreground: HWND,
        out: Vec<DesktopWindow>,
    }

    fn is_taskbar_eligible(hwnd: HWND) -> bool {
        // SAFETY: Inspecting window visibility, ownership, styles, and DWM cloaking.
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return false;
            }
            if !GetWindow(hwnd, GW_OWNER).is_null() {
                return false;
            }
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_APPWINDOW) == 0 {
                if (ex_style & WS_EX_TOOLWINDOW) != 0 || (ex_style & WS_EX_NOACTIVATE) != 0 {
                    return false;
                }
            }
            let mut cloaked: u32 = 0;
            let hr = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast::<c_void>(),
                size_of::<u32>() as u32,
            );
            if hr >= 0 && cloaked != 0 {
                return false;
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &raw mut rect) == 0 {
                return false;
            }
            if IsIconic(hwnd) == 0
                && ((rect.right - rect.left) <= 1 || (rect.bottom - rect.top) <= 1)
            {
                return false;
            }
            true
        }
    }

    fn query_process_exe(pid: u32) -> (String, String) {
        if pid == 0 {
            return (String::new(), String::new());
        }
        // SAFETY: Opens process with `PROCESS_QUERY_LIMITED_INFORMATION` only and closes handle.
        unsafe {
            let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return (String::new(), String::new());
            }
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                buf.as_mut_ptr(),
                &raw mut len,
            );
            CloseHandle(handle);
            if ok == 0 || len == 0 {
                return (String::new(), String::new());
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let stem = Path::new(&full)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            (full, stem)
        }
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to `EnumState` alive on the stack for the duration of `EnumWindows`.
        let state = unsafe { &mut *(lparam as *mut EnumState) };
        if !is_taskbar_eligible(hwnd) {
            return 1;
        }

        let mut pid: u32 = 0;
        // SAFETY: Valid `hwnd` and `pid` pointer.
        unsafe {
            GetWindowThreadProcessId(hwnd, &raw mut pid);
        }
        if pid == 0 || pid == state.exclude_pid {
            return 1;
        }

        let mut title_buf = [0u16; 256];
        // SAFETY: `hwnd` is alive; reads at most 256 UTF-16 code units.
        let tlen = unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
        if tlen <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&title_buf[..tlen as usize])
            .trim()
            .to_owned();
        if title.is_empty()
            || title.eq_ignore_ascii_case("Program Manager")
            || title.eq_ignore_ascii_case("Windows Input Experience")
            || title.eq_ignore_ascii_case("Microsoft Text Input Application")
        {
            return 1;
        }

        let (exe_path, exe_stem) = query_process_exe(pid);
        // Skip internal Windows host processes that do not belong on a user taskbar
        if matches!(
            exe_stem.as_str(),
            "searchhost" | "startmenuexperiencehost" | "shellexperiencehost"
        ) {
            return 1;
        }

        // SAFETY: Standard Win32 state query.
        let is_minimized = unsafe { IsIconic(hwnd) != 0 };
        state.out.push(DesktopWindow {
            hwnd: hwnd as isize,
            pid,
            title,
            exe_path,
            exe_stem,
            is_focused: hwnd == state.foreground,
            is_minimized,
        });
        1
    }

    pub fn enumerate_taskbar_windows(exclude_pid: u32) -> Vec<DesktopWindow> {
        let foreground = unsafe { GetForegroundWindow() };
        let mut state = EnumState {
            exclude_pid,
            foreground,
            out: Vec::new(),
        };
        // SAFETY: `&raw mut state` stays valid until `EnumWindows` returns.
        unsafe {
            EnumWindows(Some(enum_proc), (&raw mut state) as LPARAM);
        }
        state.out
    }

    fn render_hicon_dib(hicon: HICON, bg_color_u32: u32) -> Option<Vec<u8>> {
        // SAFETY: Creates a temporary memory DC + 32-bit top-down DIB section, draws `hicon`,
        // copies bytes out, and frees every GDI handle before returning.
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: ICON_SIZE,
                    biHeight: -ICON_SIZE, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [MaybeUninit::zeroed().assume_init(); 1],
            };
            let mut bits: *mut c_void = null_mut();
            let hbm = CreateDIBSection(hdc, &raw const bmi, DIB_RGB_COLORS, &raw mut bits, null_mut(), 0);
            if hbm.is_null() || bits.is_null() {
                if !hbm.is_null() {
                    DeleteObject(hbm);
                }
                DeleteDC(hdc);
                return None;
            }
            let prev = SelectObject(hdc, hbm);
            let px_count = (ICON_SIZE * ICON_SIZE) as usize;
            let buf_u32 = std::slice::from_raw_parts_mut(bits.cast::<u32>(), px_count);
            buf_u32.fill(bg_color_u32);

            let ok = DrawIconEx(
                hdc,
                0,
                0,
                hicon,
                ICON_SIZE,
                ICON_SIZE,
                0,
                null_mut(),
                DI_NORMAL,
            );
            let copied = buf_u32.to_vec();
            SelectObject(hdc, prev);
            DeleteObject(hbm);
            DeleteDC(hdc);

            if ok == 0 {
                return None;
            }
            let mut out = Vec::with_capacity(px_count * 4);
            for bgra in copied {
                let b = (bgra & 0xFF) as u8;
                let g = ((bgra >> 8) & 0xFF) as u8;
                let r = ((bgra >> 16) & 0xFF) as u8;
                let a = ((bgra >> 24) & 0xFF) as u8;
                out.extend_from_slice(&[r, g, b, a]);
            }
            Some(out)
        }
    }

    fn hicon_to_rgba32(hicon: HICON) -> Option<Vec<u8>> {
        if hicon.is_null() {
            return None;
        }
        let mut rgba = render_hicon_dib(hicon, 0x0000_0000)?;
        let has_alpha = rgba.chunks_exact(4).any(|p| p[3] != 0);
        if has_alpha {
            // Convert premultiplied DIB RGB back to straight RGBA so Rune doesn't double-darken
            for px in rgba.chunks_exact_mut(4) {
                let a = px[3];
                if a > 0 && a < 255 {
                    px[0] = ((u16::from(px[0]) * 255) / u16::from(a)).min(255) as u8;
                    px[1] = ((u16::from(px[1]) * 255) / u16::from(a)).min(255) as u8;
                    px[2] = ((u16::from(px[2]) * 255) / u16::from(a)).min(255) as u8;
                }
            }
            return Some(rgba);
        }

        // Fallback for legacy mask icons (GDI zeroes alpha): render over white and recover alpha.
        let white = render_hicon_dib(hicon, 0x00FF_FFFF)?;
        for (b_px, w_px) in rgba.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
            let diff = w_px[0].saturating_sub(b_px[0]);
            let a = 255u8.saturating_sub(diff);
            b_px[3] = a;
            if a > 0 && a < 255 {
                b_px[0] = ((u16::from(b_px[0]) * 255) / u16::from(a)).min(255) as u8;
                b_px[1] = ((u16::from(b_px[1]) * 255) / u16::from(a)).min(255) as u8;
                b_px[2] = ((u16::from(b_px[2]) * 255) / u16::from(a)).min(255) as u8;
            }
        }
        Some(rgba)
    }

    pub fn extract_file_icon_rgba(path: &str) -> Option<Vec<u8>> {
        if path.trim().is_empty() {
            return None;
        }
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is null-terminated UTF-16; owned `shfi.hIcon` is destroyed right after conversion.
        unsafe {
            let mut shfi: SHFILEINFOW = MaybeUninit::zeroed().assume_init();
            let res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &raw mut shfi,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res == 0 || shfi.hIcon.is_null() {
                return None;
            }
            let rgba = hicon_to_rgba32(shfi.hIcon);
            DestroyIcon(shfi.hIcon);
            rgba
        }
    }

    pub fn extract_window_icon_rgba(hwnd_val: isize, exe_path: &str) -> Option<Vec<u8>> {
        let hwnd = hwnd_val as HWND;
        if !hwnd.is_null() {
            // Try WM_GETICON with short timeout so hung apps never stall the taskbar poller
            for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
                let mut result: usize = 0;
                // SAFETY: `SendMessageTimeoutW` safely aborts if window doesn't respond in 40ms.
                let ok = unsafe {
                    SendMessageTimeoutW(
                        hwnd,
                        WM_GETICON,
                        kind as usize,
                        0,
                        SMTO_ABORTIFHUNG,
                        40,
                        &raw mut result,
                    )
                };
                if ok != 0 && result != 0 {
                    // Borrowed HICON from target window — do NOT call DestroyIcon on it.
                    if let Some(rgba) = hicon_to_rgba32(result as HICON) {
                        return Some(rgba);
                    }
                }
            }

            // Try window class icons
            for idx in [GCLP_HICON, GCLP_HICONSM] {
                // SAFETY: Reading window class icon handle.
                let icon_ptr = unsafe { GetClassLongPtrW(hwnd, idx) };
                if icon_ptr != 0
                    && let Some(rgba) = hicon_to_rgba32(icon_ptr as HICON)
                {
                    return Some(rgba);
                }
            }
        }

        extract_file_icon_rgba(exe_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_exe_stem_from_ascii_and_utf16_lnk_bytes() {
        let ascii = b"prefix\0C:\\Program Files\\Zen Browser\\zen.exe\0suffix";
        assert_eq!(
            extract_exe_stem_from_lnk_bytes(ascii).as_deref(),
            Some("zen")
        );

        let mut utf16_bytes = Vec::new();
        for u in r"C:\Windows\explorer.exe".encode_utf16() {
            utf16_bytes.extend_from_slice(&u.to_le_bytes());
        }
        utf16_bytes.extend_from_slice(&[0, 0]);
        assert_eq!(
            extract_exe_stem_from_lnk_bytes(&utf16_bytes).as_deref(),
            Some("explorer")
        );
    }
}
