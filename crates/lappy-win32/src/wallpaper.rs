//! Windows Desktop Wallpaper & Live Wallpaper (`SPI_SETDESKWALLPAPER`, BMP encoder, and file picker).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::TaskbarBackendMode;

/// Sets the Windows desktop wallpaper from an image file on disk (`SPI_SETDESKWALLPAPER`).
pub fn set_desktop_wallpaper_file(path: &Path, mode: TaskbarBackendMode) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Wallpaper file does not exist: {}", path.display()));
    }
    if mode == TaskbarBackendMode::Simulated {
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW,
        };

        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        // Strip `\\?\` extended-length prefix if present so Explorer's wallpaper loader accepts it.
        let display_str = canonical.to_string_lossy();
        let clean_str = display_str.strip_prefix(r"\\?\").unwrap_or(&display_str);
        let wide: Vec<u16> = std::ffi::OsStr::new(clean_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: `wide` is a null-terminated UTF-16 path string.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                wide.as_ptr().cast_mut().cast(),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        if ok == 0 {
            return Err("SystemParametersInfoW(SPI_SETDESKWALLPAPER) returned 0".to_owned());
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(())
    }
}

/// Encodes a straight-alpha RGBA pixel buffer into a 32-bit uncompressed Windows `.bmp` file
/// and applies it as the desktop wallpaper when `apply_to_os` is true.
pub fn write_rgba_to_bmp_and_apply(
    width: u32,
    height: u32,
    rgba: &[u8],
    dest_bmp: &Path,
    mode: TaskbarBackendMode,
) -> Result<(), String> {
    let expected_len = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected_len {
        return Err("RGBA buffer smaller than width * height * 4".to_owned());
    }
    if let Some(parent) = dest_bmp.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let pixel_bytes = expected_len as u32;
    let file_size = 14 + 40 + pixel_bytes;
    let mut buf = Vec::with_capacity(file_size as usize);

    // 14-byte BITMAPFILEHEADER
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&file_size.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&54u32.to_le_bytes());

    // 40-byte BITMAPINFOHEADER (top-down negative height so row 0 is top)
    let top_down_h = -(height as i32);
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(width as i32).to_le_bytes());
    buf.extend_from_slice(&top_down_h.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // planes
    buf.extend_from_slice(&32u16.to_le_bytes()); // 32 bpp BGRA
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&pixel_bytes.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    for px in rgba[..expected_len].chunks_exact(4) {
        buf.push(px[2]); // B
        buf.push(px[1]); // G
        buf.push(px[0]); // R
        buf.push(px[3]); // A
    }

    let mut file = fs::File::create(dest_bmp).map_err(|e| format!("BMP create error: {e}"))?;
    file.write_all(&buf)
        .map_err(|e| format!("BMP write error: {e}"))?;

    set_desktop_wallpaper_file(dest_bmp, mode)
}

/// Opens the native Windows file picker (`GetOpenFileNameW`) filtered to `.mp4`, `.gif`, `.png`, `.jpg`, `.bmp`.
#[must_use]
pub fn open_wallpaper_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use std::mem::{MaybeUninit, size_of};
        use std::ptr::null_mut;
        use windows_sys::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        };

        // Filter: "Wallpaper Media (*.mp4;*.gif;*.png;*.jpg;*.jpeg;*.bmp)\0*.mp4;*.gif;*.png;*.jpg;*.jpeg;*.bmp\0All Files (*.*)\0*.*\0\0"
        let filter_str = "Wallpaper Media (*.mp4;*.gif;*.png;*.jpg;*.jpeg;*.bmp)\0*.mp4;*.gif;*.png;*.jpg;*.jpeg;*.bmp\0All Files (*.*)\0*.*\0\0";
        let filter_wide: Vec<u16> = filter_str.encode_utf16().collect();
        let title_wide: Vec<u16> = "Select Live Wallpaper (.MP4, .GIF) or Image\0"
            .encode_utf16()
            .collect();
        let mut file_buf = [0u16; 1024];

        // SAFETY: `OPENFILENAMEW` is zero-initialized and populated with valid stack buffers.
        unsafe {
            let mut ofn: OPENFILENAMEW = MaybeUninit::zeroed().assume_init();
            ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = null_mut();
            ofn.lpstrFilter = filter_wide.as_ptr();
            ofn.lpstrFile = file_buf.as_mut_ptr();
            ofn.nMaxFile = file_buf.len() as u32;
            ofn.lpstrTitle = title_wide.as_ptr();
            ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

            if GetOpenFileNameW(&raw mut ofn) != 0 {
                let len = file_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(file_buf.len());
                if len > 0 {
                    let s = String::from_utf16_lossy(&file_buf[..len]);
                    return Some(PathBuf::from(s));
                }
            }
        }
        None
    }

    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Discovers bundled live wallpapers (`assets/wallpapers`) and Windows 11 system wallpapers (`C:\Windows\Web\Wallpaper`).
#[must_use]
pub fn discover_system_wallpapers() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let candidates = [
        Path::new("assets/wallpapers/cyber-neon-loop.mp4"),
        Path::new("assets/wallpapers/synthwave-pulse.gif"),
        Path::new(r"C:\Windows\Web\Wallpaper\ThemeA\img20.jpg"),
        Path::new(r"C:\Windows\Web\Wallpaper\ThemeB\img24.jpg"),
        Path::new(r"C:\Windows\Web\Wallpaper\ThemeC\img28.jpg"),
        Path::new(r"C:\Windows\Web\Wallpaper\ThemeD\img32.jpg"),
        Path::new(r"C:\Windows\Web\Wallpaper\Spotlight\img14.jpg"),
    ];
    for p in candidates {
        if p.exists() {
            found.push(p.to_path_buf());
        }
    }
    found
}
