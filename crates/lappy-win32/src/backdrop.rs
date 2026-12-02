//! Live desktop strip capture (`GetDC` + `StretchBlt(HALFTONE)`) used to feed
//! real background pixels underneath the taskbar into `rune-fx` (`Fx::lens`).
//!
//! The taskbar overlay itself must set `OverlayOptions { exclude_from_capture: true, .. }`
//! (`WDA_EXCLUDEFROMCAPTURE`) so Windows DWM excludes the taskbar window from screen captures
//! and there is zero feedback loop.

/// Captured straight-RGBA desktop background strip (`width * height * 4` bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedStrip {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Captures a rectangle `[x, y, src_w, src_h]` from the desktop screen DC, downsampling cleanly
/// via `HALFTONE` `StretchBlt` to `dst_w × dst_h` RGBA (`alpha = 255`).
///
/// Returns `None` if capture fails or the captured region is pure black (`0x000000`) such as in
/// headless / locked sessions, allowing callers to preserve a valid fallback backdrop.
#[must_use]
pub fn capture_desktop_strip_rgba(
    x: i32,
    y: i32,
    src_w: i32,
    src_h: i32,
    dst_w: u32,
    dst_h: u32,
) -> Option<CapturedStrip> {
    #[cfg(target_os = "windows")]
    {
        win_imp::capture_desktop_strip_rgba(x, y, src_w, src_h, dst_w, dst_h)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (x, y, src_w, src_h, dst_w, dst_h);
        None
    }
}

#[cfg(target_os = "windows")]
mod win_imp {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{MaybeUninit, size_of};
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HALFTONE, ReleaseDC, SRCCOPY, SelectObject,
        SetStretchBltMode, StretchBlt,
    };

    pub fn capture_desktop_strip_rgba(
        x: i32,
        y: i32,
        src_w: i32,
        src_h: i32,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<CapturedStrip> {
        if src_w <= 0 || src_h <= 0 || dst_w == 0 || dst_h == 0 {
            return None;
        }

        // SAFETY: Allocates temporary screen/memory DCs + top-down 32bpp DIB section,
        // blits `[x, y, src_w, src_h]` -> `[dst_w, dst_h]`, and frees every GDI handle.
        unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dst_w as i32,
                    biHeight: -(dst_h as i32), // top-down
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
            let hbm = CreateDIBSection(
                mem_dc,
                &raw const bmi,
                DIB_RGB_COLORS,
                &raw mut bits,
                null_mut(),
                0,
            );
            if hbm.is_null() || bits.is_null() {
                if !hbm.is_null() {
                    DeleteObject(hbm);
                }
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let prev = SelectObject(mem_dc, hbm);
            let _ = SetStretchBltMode(mem_dc, HALFTONE);
            let ok = StretchBlt(
                mem_dc,
                0,
                0,
                dst_w as i32,
                dst_h as i32,
                screen_dc,
                x,
                y,
                src_w,
                src_h,
                SRCCOPY,
            );

            let px_count = (dst_w * dst_h) as usize;
            let copied = if ok != 0 {
                std::slice::from_raw_parts(bits.cast::<u32>(), px_count).to_vec()
            } else {
                Vec::new()
            };

            SelectObject(mem_dc, prev);
            DeleteObject(hbm);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);

            if copied.is_empty() {
                return None;
            }

            let mut rgba = Vec::with_capacity(px_count * 4);
            let mut any_non_black = false;
            for bgra in copied {
                let b = (bgra & 0xFF) as u8;
                let g = ((bgra >> 8) & 0xFF) as u8;
                let r = ((bgra >> 16) & 0xFF) as u8;
                if (r | g | b) != 0 {
                    any_non_black = true;
                }
                rgba.extend_from_slice(&[r, g, b, 255]);
            }

            if !any_non_black {
                return None;
            }

            Some(CapturedStrip {
                width: dst_w,
                height: dst_h,
                rgba,
            })
        }
    }
}
