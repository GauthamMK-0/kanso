//! Safe Win32 and DWM taskbar composition backend (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`).
//!
//! Uses `SetWindowCompositionAttribute` (`WCA_ACCENT_POLICY = 19`) in `user32.dll` and
//! `DwmSetWindowAttribute` (`DWMWA_WINDOW_CORNER_PREFERENCE`, `DWMWA_BORDER_COLOR`) in `dwmapi.dll`.
//! Also supports a deterministic [`TaskbarBackendMode::Simulated`] mode so headless Rune renders
//! (`--snap`, `--tree`) and `cargo test` never mutate the host desktop unexpectedly.

use lappy_core::{ApplyReport, RgbaColor};

/// `WINDOWCOMPOSITIONATTRIB::WCA_ACCENT_POLICY` constant (`19`).
pub const WCA_ACCENT_POLICY: u32 = 19;

/// `DWMWA_WINDOW_CORNER_PREFERENCE` (`33`, Windows 11 Build 22000+).
pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;

/// `DWMWA_BORDER_COLOR` (`34`, Windows 11 Build 22000+).
pub const DWMWA_BORDER_COLOR: u32 = 34;

/// Special DWM `COLORREF` value (`0xFFFFFFFE`) that suppresses the window border completely.
pub const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

///Special DWM `COLORREF` value (`0xFFFFFFFF`) that restores the default system border color.
pub const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// Win32 `ACCENT_STATE` values accepted by `SetWindowCompositionAttribute`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentState {
    /// `ACCENT_DISABLED` (`0`): Stock Windows Explorer taskbar rendering.
    Disabled = 0,
    /// `ACCENT_ENABLE_GRADIENT` (`1`): Solid opaque color fill.
    EnableGradient = 1,
    /// `ACCENT_ENABLE_TRANSPARENTGRADIENT` (`2`): Crystal-clear transparent fill with tint.
    EnableTransparentGradient = 2,
    /// `ACCENT_ENABLE_BLURBEHIND` (`3`): Classic DWM Aero Gaussian blur behind window.
    EnableBlurBehind = 3,
    /// `ACCENT_ENABLE_ACRYLICBLURBEHIND` (`4`): Windows 10/11 Frosted Acrylic blur with noise & tint.
    EnableAcrylicBlurBehind = 4,
}

/// Windows 11 `DWM_WINDOW_CORNER_PREFERENCE` values.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DwmCornerPreference {
    Default = 0,
    DoNotRound = 1,
    Round = 2,
    RoundSmall = 3,
}

impl DwmCornerPreference {
    /// Maps a logical corner radius in points (`0.0..=24.0`) to a DWM corner preference.
    #[must_use]
    pub fn from_radius_pt(radius_pt: f32) -> Self {
        if radius_pt <= 0.5 {
            Self::DoNotRound
        } else if radius_pt <= 8.0 {
            Self::RoundSmall
        } else {
            Self::Round
        }
    }
}

/// Raw Win32 `ACCENT_POLICY` structure passed to `SetWindowCompositionAttribute`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentPolicy {
    pub accent_state: u32,
    pub accent_flags: u32,
    pub gradient_color: u32,
    pub animation_id: u32,
}

impl AccentPolicy {
    /// Builds an [`AccentPolicy`] from an [`AccentState`] and [`RgbaColor`].
    ///
    /// Note: Windows DWM ignores `ACCENT_ENABLE_ACRYLICBLURBEHIND` when the alpha byte of
    /// `gradient_color` is `0x00`. We automatically clamp alpha to at least `0x01` in Acrylic mode.
    #[must_use]
    pub const fn from_state_and_color(state: AccentState, mut color: RgbaColor) -> Self {
        match state {
            AccentState::Disabled => Self {
                accent_state: AccentState::Disabled as u32,
                accent_flags: 0,
                gradient_color: 0,
                animation_id: 0,
            },
            AccentState::EnableGradient => {
                color.a = 255;
                Self {
                    accent_state: AccentState::EnableGradient as u32,
                    accent_flags: 2,
                    gradient_color: color.to_abgr_u32(),
                    animation_id: 0,
                }
            }
            AccentState::EnableTransparentGradient => Self {
                accent_state: AccentState::EnableTransparentGradient as u32,
                accent_flags: 2,
                gradient_color: color.to_abgr_u32(),
                animation_id: 0,
            },
            AccentState::EnableBlurBehind => Self {
                accent_state: AccentState::EnableBlurBehind as u32,
                accent_flags: 2,
                gradient_color: color.to_abgr_u32(),
                animation_id: 0,
            },
            AccentState::EnableAcrylicBlurBehind => {
                if color.a == 0 {
                    color.a = 1;
                }
                Self {
                    accent_state: AccentState::EnableAcrylicBlurBehind as u32,
                    accent_flags: 2,
                    gradient_color: color.to_abgr_u32(),
                    animation_id: 0,
                }
            }
        }
    }
}

/// Raw Win32 `WINDOWCOMPOSITIONATTRIBDATA` structure.
#[repr(C)]
pub struct WindowCompositionAttribData {
    pub attrib: u32,
    pub pv_data: *mut AccentPolicy,
    pub cb_data: usize,
}

/// Low-level specification of the Win32/DWM attributes to apply to taskbar windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Win32TaskbarSpec {
    pub accent_state: AccentState,
    pub tint: RgbaColor,
    pub corner_preference: DwmCornerPreference,
    pub border_colorref: u32,
    pub include_secondary_monitors: bool,
}

/// Controls whether taskbar operations call live Win32 APIs or run in deterministic simulation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarBackendMode {
    /// Deterministic dry-run mode used during headless `--snap`/`--tree` and unit tests.
    Simulated,
    /// Applies changes to live `Shell_TrayWnd` and `Shell_SecondaryTrayWnd` windows on Windows.
    LiveWin32,
}

/// Applies the given [`Win32TaskbarSpec`] to the Windows taskbar according to `mode`.
pub fn apply_taskbar_spec(
    spec: &Win32TaskbarSpec,
    mode: TaskbarBackendMode,
) -> Result<ApplyReport, String> {
    let policy = AccentPolicy::from_state_and_color(spec.accent_state, spec.tint);

    if mode == TaskbarBackendMode::Simulated {
        let simulated_handles = if spec.include_secondary_monitors { 2 } else { 1 };
        return Ok(ApplyReport {
            module_id: "taskbar",
            windows_affected: simulated_handles,
            simulated: true,
            abgr_color: policy.gradient_color,
            summary: format!(
                "Ready · {:?} · Corner {:?} · {} display(s)",
                spec.accent_state, spec.corner_preference, simulated_handles
            ),
        });
    }

    #[cfg(target_os = "windows")]
    {
        win32_imp::apply_live(spec, policy)
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(ApplyReport {
            module_id: "taskbar",
            windows_affected: 0,
            simulated: true,
            abgr_color: policy.gradient_color,
            summary: "Non-Windows host: simulated taskbar composition update".to_owned(),
        })
    }
}

#[cfg(target_os = "windows")]
mod win32_imp {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{BOOL, HWND};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};

    type SetWindowCompositionAttributeFn =
        unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

    /// Null-terminated UTF-16 class name for primary taskbar (`Shell_TrayWnd`).
    const SHELL_TRAY_WND: &[u16] = &[
        b'S' as u16,
        b'h' as u16,
        b'e' as u16,
        b'l' as u16,
        b'l' as u16,
        b'_' as u16,
        b'T' as u16,
        b'r' as u16,
        b'a' as u16,
        b'y' as u16,
        b'W' as u16,
        b'n' as u16,
        b'd' as u16,
        0,
    ];

    /// Null-terminated UTF-16 class name for secondary monitor taskbars (`Shell_SecondaryTrayWnd`).
    const SHELL_SECONDARY_TRAY_WND: &[u16] = &[
        b'S' as u16,
        b'h' as u16,
        b'e' as u16,
        b'l' as u16,
        b'l' as u16,
        b'_' as u16,
        b'S' as u16,
        b'e' as u16,
        b'c' as u16,
        b'o' as u16,
        b'n' as u16,
        b'd' as u16,
        b'a' as u16,
        b'r' as u16,
        b'y' as u16,
        b'T' as u16,
        b'r' as u16,
        b'a' as u16,
        b'y' as u16,
        b'W' as u16,
        b'n' as u16,
        b'd' as u16,
        0,
    ];

    const USER32_DLL: &[u16] = &[
        b'u' as u16,
        b's' as u16,
        b'e' as u16,
        b'r' as u16,
        b'3' as u16,
        b'2' as u16,
        b'.' as u16,
        b'd' as u16,
        b'l' as u16,
        b'l' as u16,
        0,
    ];

    pub fn discover_taskbar_hwnds(include_secondary: bool) -> Vec<HWND> {
        let mut hwnds = Vec::new();
        // SAFETY: `SHELL_TRAY_WND` is a valid null-terminated UTF-16 string and window title is null.
        let primary = unsafe { FindWindowW(SHELL_TRAY_WND.as_ptr(), null_mut()) };
        if !primary.is_null() {
            hwnds.push(primary);
        }

        if include_secondary {
            let mut current: HWND = null_mut();
            loop {
                // SAFETY: `SHELL_SECONDARY_TRAY_WND` is null-terminated UTF-16; iterates top-level windows.
                let next = unsafe {
                    FindWindowExW(
                        null_mut(),
                        current,
                        SHELL_SECONDARY_TRAY_WND.as_ptr(),
                        null_mut(),
                    )
                };
                if next.is_null() {
                    break;
                }
                hwnds.push(next);
                current = next;
            }
        }
        hwnds
    }

    fn resolve_set_window_composition_attribute()
    -> Result<SetWindowCompositionAttributeFn, String> {
        // SAFETY: `user32.dll` is a standard system DLL; `SetWindowCompositionAttribute` is null-terminated ASCII.
        unsafe {
            let mut module = GetModuleHandleW(USER32_DLL.as_ptr());
            if module.is_null() {
                module = LoadLibraryW(USER32_DLL.as_ptr());
            }
            if module.is_null() {
                return Err("Failed to obtain module handle for user32.dll".to_owned());
            }
            let proc = GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast());
            let Some(proc_fn) = proc else {
                return Err(
                    "SetWindowCompositionAttribute not found in user32.dll".to_owned(),
                );
            };
            Ok(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetWindowCompositionAttributeFn,
            >(proc_fn))
        }
    }

    pub fn apply_live(
        spec: &Win32TaskbarSpec,
        policy: AccentPolicy,
    ) -> Result<ApplyReport, String> {
        let hwnds = discover_taskbar_hwnds(spec.include_secondary_monitors);
        if hwnds.is_empty() {
            return Err("No Windows taskbar handle (Shell_TrayWnd) found".to_owned());
        }

        let set_wca = resolve_set_window_composition_attribute()?;
        let mut applied_count = 0usize;

        for hwnd in hwnds {
            let mut local_policy = policy;
            let mut data = WindowCompositionAttribData {
                attrib: WCA_ACCENT_POLICY,
                pv_data: &raw mut local_policy,
                cb_data: size_of::<AccentPolicy>(),
            };

            // SAFETY: `hwnd` is a valid taskbar handle and `data` points to a stack `AccentPolicy`.
            let ok = unsafe { set_wca(hwnd, &raw mut data) };
            if ok != 0 {
                applied_count += 1;
            }

            let corner_pref = spec.corner_preference as u32;
            // SAFETY: `DwmSetWindowAttribute` reads `size_of::<u32>()` bytes from `corner_pref`.
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const corner_pref).cast::<c_void>(),
                    size_of::<u32>() as u32,
                )
            };

            let border_color = spec.border_colorref;
            // SAFETY: `DwmSetWindowAttribute` reads `size_of::<u32>()` bytes from `border_color`.
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    (&raw const border_color).cast::<c_void>(),
                    size_of::<u32>() as u32,
                )
            };
        }

        Ok(ApplyReport {
            module_id: "taskbar",
            windows_affected: applied_count,
            simulated: false,
            abgr_color: policy.gradient_color,
            summary: format!(
                "Applied {:?} (ABGR 0x{:08X}) to {} Windows taskbar handle(s)",
                spec.accent_state, policy.gradient_color, applied_count
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acrylic_clamps_zero_alpha_to_one() {
        let clear_cyan = RgbaColor::new(10, 200, 240, 0);
        let policy =
            AccentPolicy::from_state_and_color(AccentState::EnableAcrylicBlurBehind, clear_cyan);
        assert_eq!(policy.accent_state, 4);
        assert_eq!(policy.gradient_color >> 24, 1);
    }

    #[test]
    fn solid_gradient_forces_full_opacity() {
        let semi = RgbaColor::new(20, 40, 60, 90);
        let policy = AccentPolicy::from_state_and_color(AccentState::EnableGradient, semi);
        assert_eq!(policy.accent_state, 1);
        assert_eq!(policy.gradient_color >> 24, 255);
    }

    #[test]
    fn simulated_backend_reports_deterministic_summary() {
        let spec = Win32TaskbarSpec {
            accent_state: AccentState::EnableAcrylicBlurBehind,
            tint: RgbaColor::new(16, 32, 48, 160),
            corner_preference: DwmCornerPreference::from_radius_pt(14.0),
            border_colorref: 0x0030_2010,
            include_secondary_monitors: true,
        };
        let report = apply_taskbar_spec(&spec, TaskbarBackendMode::Simulated).unwrap();
        assert!(report.simulated);
        assert_eq!(report.windows_affected, 2);
        assert_eq!(spec.corner_preference, DwmCornerPreference::Round);
    }
}
