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

/// Fast non-black pixel detector for raw `BGRA8` desktop strips (rejects locked/headless all-zero frames).
#[must_use]
pub fn bgra_has_non_black(bytes: &[u8]) -> bool {
    bytes.chunks_exact(4).any(|px| (px[0] | px[1] | px[2]) != 0)
}

/// Persistent Win32 GDI screen strip capturer reusing DCs and top-down `BGRA8` DIB memory across frames
/// for zero-allocation, zero-swizzle 60–120 Hz desktop refraction.
pub struct DesktopStripCapturer {
    #[cfg(target_os = "windows")]
    inner: win_imp::PersistentCapturer,
}

impl Default for DesktopStripCapturer {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopStripCapturer {
    /// Creates a new reusable capturer (GDI resources are allocated lazily on first capture).
    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "windows")]
            inner: win_imp::PersistentCapturer::default(),
        }
    }

    /// Returns the cumulative number of `CreateDIBSection` allocations performed by this capturer.
    #[must_use]
    pub fn dib_alloc_count(&self) -> u64 {
        #[cfg(target_os = "windows")]
        {
            self.inner.dib_alloc_count()
        }
        #[cfg(not(target_os = "windows"))]
        {
            0
        }
    }

    /// Captures `[x, y, src_w, src_h]` into `out` (`dst_w × dst_h` raw `BGRA8`), returning `true`
    /// only when capture succeeds, contains visible pixels, and differs from `out`'s previous contents.
    #[allow(clippy::too_many_arguments)]
    pub fn capture_bgra_into(
        &mut self,
        x: i32,
        y: i32,
        src_w: i32,
        src_h: i32,
        dst_w: u32,
        dst_h: u32,
        out: &mut Vec<u8>,
    ) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.inner
                .capture_bgra_into(x, y, src_w, src_h, dst_w, dst_h, out)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (x, y, src_w, src_h, dst_w, dst_h, out);
            false
        }
    }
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
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, COLORONCOLOR, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HALFTONE, HBITMAP, HDC,
        HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
    };

    #[derive(Default)]
    pub struct PersistentCapturer {
        screen_dc: HDC,
        mem_dc: HDC,
        hbm: HBITMAP,
        prev_obj: HGDIOBJ,
        bits: *mut u8,
        dst_w: u32,
        dst_h: u32,
        dib_allocs: u64,
    }

    impl PersistentCapturer {
        pub const fn dib_alloc_count(&self) -> u64 {
            self.dib_allocs
        }
        fn release_dib(&mut self) {
            if !self.mem_dc.is_null() && !self.prev_obj.is_null() {
                // SAFETY: Restoring original GDI object before deleting our DIB bitmap.
                unsafe {
                    SelectObject(self.mem_dc, self.prev_obj);
                }
                self.prev_obj = null_mut();
            }
            if !self.hbm.is_null() {
                // SAFETY: Deleting DIB bitmap owned by this capturer.
                unsafe {
                    DeleteObject(self.hbm.cast());
                }
                self.hbm = null_mut();
            }
            self.bits = null_mut();
            self.dst_w = 0;
            self.dst_h = 0;
        }

        fn release_all(&mut self) {
            self.release_dib();
            if !self.mem_dc.is_null() {
                // SAFETY: Deleting memory DC owned by this capturer.
                unsafe {
                    DeleteDC(self.mem_dc);
                }
                self.mem_dc = null_mut();
            }
            if !self.screen_dc.is_null() {
                // SAFETY: Releasing desktop screen DC acquired via `GetDC(null_mut())`.
                unsafe {
                    ReleaseDC(null_mut(), self.screen_dc);
                }
                self.screen_dc = null_mut();
            }
        }

        fn ensure_ready(&mut self, dst_w: u32, dst_h: u32) -> bool {
            // SAFETY: Acquiring reusable screen/memory DCs and top-down 32bpp `BGRA8` DIB surface.
            unsafe {
                if self.screen_dc.is_null() {
                    self.screen_dc = GetDC(null_mut());
                    if self.screen_dc.is_null() {
                        return false;
                    }
                }
                if self.mem_dc.is_null() {
                    self.mem_dc = CreateCompatibleDC(self.screen_dc);
                    if self.mem_dc.is_null() {
                        return false;
                    }
                    let _ = SetStretchBltMode(self.mem_dc, COLORONCOLOR);
                }
                if self.dst_w != dst_w || self.dst_h != dst_h || self.bits.is_null() {
                    let Ok(width_i32) = i32::try_from(dst_w) else {
                        return false;
                    };
                    let Ok(height_i32) = i32::try_from(dst_h) else {
                        return false;
                    };
                    let Some(neg_height_i32) = height_i32.checked_neg() else {
                        return false;
                    };
                    if (dst_w as usize)
                        .checked_mul(dst_h as usize)
                        .and_then(|px| px.checked_mul(4))
                        .is_none()
                    {
                        return false;
                    }
                    self.release_dib();
                    let bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: width_i32,
                            biHeight: neg_height_i32, // top-down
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
                        self.mem_dc,
                        &raw const bmi,
                        DIB_RGB_COLORS,
                        &raw mut bits,
                        null_mut(),
                        0,
                    );
                    if hbm.is_null() || bits.is_null() {
                        if !hbm.is_null() {
                            DeleteObject(hbm.cast());
                        }
                        return false;
                    }
                    let prev = SelectObject(self.mem_dc, hbm.cast());
                    // HGDI_ERROR is (-1isize) as *mut c_void; null also indicates SelectObject failure.
                    if prev.is_null() || prev == (-1isize as HGDIOBJ) {
                        DeleteObject(hbm.cast());
                        return false;
                    }
                    self.prev_obj = prev;
                    self.hbm = hbm;
                    self.bits = bits.cast::<u8>();
                    self.dst_w = dst_w;
                    self.dst_h = dst_h;
                    self.dib_allocs = self.dib_allocs.saturating_add(1);
                }
                true
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn capture_bgra_into(
            &mut self,
            x: i32,
            y: i32,
            src_w: i32,
            src_h: i32,
            dst_w: u32,
            dst_h: u32,
            out: &mut Vec<u8>,
        ) -> bool {
            if src_w <= 0 || src_h <= 0 || dst_w == 0 || dst_h == 0 {
                return false;
            }
            let (Ok(dst_w_i32), Ok(dst_h_i32)) = (i32::try_from(dst_w), i32::try_from(dst_h)) else {
                return false;
            };
            let Some(byte_len) = (dst_w as usize)
                .checked_mul(dst_h as usize)
                .and_then(|px| px.checked_mul(4))
            else {
                return false;
            };
            if !self.ensure_ready(dst_w, dst_h) {
                return false;
            }

            // SAFETY: Blits desktop strip into our persistent top-down DIB buffer (`byte_len` bytes).
            let ok = unsafe {
                if src_w == dst_w_i32 && src_h == dst_h_i32 {
                    BitBlt(
                        self.mem_dc,
                        0,
                        0,
                        dst_w_i32,
                        dst_h_i32,
                        self.screen_dc,
                        x,
                        y,
                        SRCCOPY,
                    )
                } else {
                    StretchBlt(
                        self.mem_dc,
                        0,
                        0,
                        dst_w_i32,
                        dst_h_i32,
                        self.screen_dc,
                        x,
                        y,
                        src_w,
                        src_h,
                        SRCCOPY,
                    )
                }
            };
            if ok == 0 {
                // Release cached DCs/DIB so a display switch, lock screen, UAC desktop, or GPU
                // driver reset recovers cleanly by re-acquiring fresh handles on the next capture.
                self.release_all();
                return false;
            }

            // SAFETY: `self.bits` points to `byte_len` valid bytes owned by `self.hbm`.
            let raw = unsafe { std::slice::from_raw_parts(self.bits, byte_len) };

            if !bgra_has_non_black(raw) {
                return false;
            }
            if out.as_slice() == raw {
                return false;
            }

            out.clear();
            out.extend_from_slice(raw);
            true
        }
    }

    impl Drop for PersistentCapturer {
        fn drop(&mut self) {
            self.release_all();
        }
    }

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
        let (Ok(dst_w_i32), Ok(dst_h_i32)) = (i32::try_from(dst_w), i32::try_from(dst_h)) else {
            return None;
        };
        let neg_dst_h_i32 = dst_h_i32.checked_neg()?;
        let px_count = (dst_w as usize).checked_mul(dst_h as usize)?;
        let rgba_len = px_count.checked_mul(4)?;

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
                    biWidth: dst_w_i32,
                    biHeight: neg_dst_h_i32, // top-down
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
                dst_w_i32,
                dst_h_i32,
                screen_dc,
                x,
                y,
                src_w,
                src_h,
                SRCCOPY,
            );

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

            let mut rgba = Vec::with_capacity(rgba_len);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_non_black_check_detects_visible_pixels() {
        assert!(!bgra_has_non_black(&[0, 0, 0, 255, 0, 0, 0, 0]));
        assert!(bgra_has_non_black(&[0, 0, 0, 0, 12, 0, 0, 0]));
        assert!(bgra_has_non_black(&[0, 1, 0, 0]));
    }

    #[test]
    fn capturer_rejects_overflowing_and_invalid_dimensions_cleanly() {
        let mut cap = DesktopStripCapturer::new();
        let mut buf = Vec::new();
        assert!(!cap.capture_bgra_into(0, 0, 100, 50, u32::MAX, 1, &mut buf));
        assert!(!cap.capture_bgra_into(0, 0, 100, 50, 1, u32::MAX, &mut buf));
        assert!(!cap.capture_bgra_into(0, 0, 100, 50, i32::MAX as u32 + 1, 2, &mut buf));
        assert!(capture_desktop_strip_rgba(0, 0, 100, 50, u32::MAX, 1).is_none());
        assert!(capture_desktop_strip_rgba(0, 0, 100, 50, 0x4000_0000, 4).is_none());
    }

    #[test]
    fn dedicated_capturers_do_not_reallocate_dib_in_steady_state() {
        let mut bar_cap = DesktopStripCapturer::new();
        let mut notch_cap = DesktopStripCapturer::new();
        let mut bar_buf = Vec::new();
        let mut notch_buf = Vec::new();

        for _ in 0..8 {
            let _ = bar_cap.capture_bgra_into(0, 0, 320, 64, 160, 32, &mut bar_buf);
            let _ = notch_cap.capture_bgra_into(0, 0, 192, 96, 96, 48, &mut notch_buf);
        }

        // Dedicated capturers allocate their DIB section at most once each (0 reallocations
        // in steady state), whereas a single shared capturer would thrash on every alternation.
        assert!(
            bar_cap.dib_alloc_count() <= 1,
            "bar capturer reallocated DIB in steady state: {}",
            bar_cap.dib_alloc_count()
        );
        assert!(
            notch_cap.dib_alloc_count() <= 1,
            "notch capturer reallocated DIB in steady state: {}",
            notch_cap.dib_alloc_count()
        );
    }
}
