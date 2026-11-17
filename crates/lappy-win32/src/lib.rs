//! Safe Win32 and DWM taskbar composition backend (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`).
//!
//! Uses `SetWindowCompositionAttribute` (`WCA_ACCENT_POLICY = 19`) in `user32.dll` and
//! `DwmSetWindowAttribute` (`DWMWA_WINDOW_CORNER_PREFERENCE`, `DWMWA_BORDER_COLOR`) in `dwmapi.dll`.
//! Also supports a deterministic [`TaskbarBackendMode::Simulated`] mode so headless Rune renders
//! (`--snap`, `--tree`) and `cargo test` never mutate the host desktop unexpectedly.

pub mod wallpaper;

use lappy_core::{ApplyReport, RgbaColor};

/// `WINDOWCOMPOSITIONATTRIB::WCA_ACCENT_POLICY` constant (`19`).
pub const WCA_ACCENT_POLICY: u32 = 19;

/// `DWMWA_WINDOW_CORNER_PREFERENCE` (`33`, Windows 11 Build 22000+).
pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;

/// `DWMWA_BORDER_COLOR` (`34`, Windows 11 Build 22000+).
pub const DWMWA_BORDER_COLOR: u32 = 34;

/// `DWMWA_SYSTEMBACKDROP_TYPE` (`38`, Windows 11 Build 22621+).
pub const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;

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

/// Low-level specification of the Win32/DWM attributes to apply to taskbar and Start Menu windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Win32TaskbarSpec {
    pub accent_state: AccentState,
    pub tint: RgbaColor,
    pub corner_preference: DwmCornerPreference,
    pub corner_radius_pt: f32,
    pub floating_margin_pt: f32,
    pub border_colorref: u32,
    pub include_secondary_monitors: bool,
    pub style_start_menu: bool,
    pub liquid_glass_mode: bool,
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

/// Real-time desktop & hardware metrics used by Rune `LiveText` and `Live` overlay widgets.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemMetricsSnapshot {
    pub cpu_usage_pct: f32,
    pub memory_load_pct: u32,
    pub memory_used_gb: f32,
    pub memory_total_gb: f32,
    pub clock_hm: String,
    pub clock_hms: String,
    pub active_window_title: String,
}

impl SystemMetricsSnapshot {
    /// Deterministic baseline snapshot used for initial placeholders and headless `--snap` scenes.
    #[must_use]
    pub fn deterministic_default() -> Self {
        Self {
            cpu_usage_pct: 6.0,
            memory_load_pct: 42,
            memory_used_gb: 6.7,
            memory_total_gb: 16.0,
            clock_hm: "18:09".to_owned(),
            clock_hms: "18:09:30".to_owned(),
            active_window_title: "LappyTools Studio".to_owned(),
        }
    }

    /// Formats a compact `"CPU 6% · RAM 42%"` string for overlay pills.
    #[must_use]
    pub fn format_cpu_ram_short(&self) -> String {
        format!(
            "CPU {:>2.0}% · RAM {:>2}%",
            self.cpu_usage_pct.clamp(0.0, 99.0),
            self.memory_load_pct.min(99)
        )
    }

    /// Formats a detailed `"CPU 6% · 6.7 / 16.0 GB (42%)"` readout.
    #[must_use]
    pub fn format_cpu_ram_detailed(&self) -> String {
        format!(
            "CPU {:>2.0}% · RAM {:.1}/{:.0} GB ({}%)",
            self.cpu_usage_pct.clamp(0.0, 99.0),
            self.memory_used_gb,
            self.memory_total_gb,
            self.memory_load_pct
        )
    }
}

/// Stateful sampler that computes delta CPU utilization (`GetSystemTimes`),
/// physical memory pressure (`GlobalMemoryStatusEx`), wall-clock time (`GetLocalTime`),
/// and the foreground window title (`GetForegroundWindow` + `GetWindowTextW`).
#[derive(Default)]
pub struct SystemTelemetrySampler {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    initialized: bool,
}

impl SystemTelemetrySampler {
    #[must_use]
    pub fn new() -> Self {
        let mut s = Self::default();
        #[cfg(target_os = "windows")]
        {
            if let Some((idle, kernel, user)) = win32_imp::read_system_times() {
                s.prev_idle = idle;
                s.prev_kernel = kernel;
                s.prev_user = user;
                s.initialized = true;
            }
        }
        s
    }

    /// Samples live Win32 system telemetry.
    pub fn sample_live(&mut self) -> SystemMetricsSnapshot {
        #[cfg(target_os = "windows")]
        {
            let cpu_usage_pct = if let Some((idle, kernel, user)) = win32_imp::read_system_times() {
                if self.initialized {
                    let d_idle = idle.saturating_sub(self.prev_idle);
                    let d_kernel = kernel.saturating_sub(self.prev_kernel);
                    let d_user = user.saturating_sub(self.prev_user);
                    let total = d_kernel + d_user;
                    self.prev_idle = idle;
                    self.prev_kernel = kernel;
                    self.prev_user = user;
                    if total > 0 {
                        ((total.saturating_sub(d_idle)) as f32 / total as f32 * 100.0)
                            .clamp(0.0, 100.0)
                    } else {
                        0.0
                    }
                } else {
                    self.prev_idle = idle;
                    self.prev_kernel = kernel;
                    self.prev_user = user;
                    self.initialized = true;
                    4.0
                }
            } else {
                0.0
            };

            let (memory_load_pct, memory_used_gb, memory_total_gb) =
                win32_imp::read_memory_status();
            let (clock_hm, clock_hms) = win32_imp::read_local_clock();
            let active_window_title = win32_imp::read_foreground_window_title();

            SystemMetricsSnapshot {
                cpu_usage_pct,
                memory_load_pct,
                memory_used_gb,
                memory_total_gb,
                clock_hm,
                clock_hms,
                active_window_title,
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            SystemMetricsSnapshot::deterministic_default()
        }
    }
}

#[cfg(target_os = "windows")]
mod win32_imp {
    use super::*;
    use std::ffi::c_void;
    use std::mem::{MaybeUninit, size_of};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{BOOL, FILETIME, HWND, RECT, SYSTEMTIME};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::System::SystemInformation::{
        GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
    };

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

            // Apply RoundedTB-style window region clipping when corner_radius or floating_margin > 0
            apply_taskbar_region(hwnd, spec);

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

        if spec.style_start_menu {
            let start_hwnds = discover_start_menu_hwnds();
            for hwnd in start_hwnds {
                let mut start_policy = policy;
                let mut data = WindowCompositionAttribData {
                    attrib: WCA_ACCENT_POLICY,
                    pv_data: &raw mut start_policy,
                    cb_data: size_of::<AccentPolicy>(),
                };
                // SAFETY: `hwnd` is a valid Start Menu / Search window handle.
                let ok = unsafe { set_wca(hwnd, &raw mut data) };
                if ok != 0 {
                    applied_count += 1;
                }

                let corner_pref = DwmCornerPreference::Round as u32;
                let _ = unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&raw const corner_pref).cast::<c_void>(),
                        size_of::<u32>() as u32,
                    )
                };

                let border_color = spec.border_colorref;
                let _ = unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_BORDER_COLOR,
                        (&raw const border_color).cast::<c_void>(),
                        size_of::<u32>() as u32,
                    )
                };

                if spec.liquid_glass_mode {
                    let backdrop_type: u32 = 3; // DWMSBT_TRANSIENTWINDOW (Acrylic/Glass)
                    let _ = unsafe {
                        DwmSetWindowAttribute(
                            hwnd,
                            DWMWA_SYSTEMBACKDROP_TYPE,
                            (&raw const backdrop_type).cast::<c_void>(),
                            size_of::<u32>() as u32,
                        )
                    };
                }
            }
        }

        Ok(ApplyReport {
            module_id: "taskbar",
            windows_affected: applied_count,
            simulated: false,
            abgr_color: policy.gradient_color,
            summary: format!(
                "Applied {:?} (ABGR 0x{:08X}) to {} shell surface(s)",
                spec.accent_state, policy.gradient_color, applied_count
            ),
        })
    }

    /// Discovers Windows 11 Start Menu (`Windows.UI.Core.CoreWindow` / `XamlExplorerHostIslandWindow`) handles.
    fn discover_start_menu_hwnds() -> Vec<HWND> {
        const CORE_WINDOW: &[u16] = &[
            b'W' as u16, b'i' as u16, b'n' as u16, b'd' as u16, b'o' as u16, b'w' as u16,
            b's' as u16, b'.' as u16, b'U' as u16, b'I' as u16, b'.' as u16, b'C' as u16,
            b'o' as u16, b'r' as u16, b'e' as u16, b'.' as u16, b'C' as u16, b'o' as u16,
            b'r' as u16, b'e' as u16, b'W' as u16, b'i' as u16, b'n' as u16, b'd' as u16,
            b'o' as u16, b'w' as u16, 0,
        ];
        const START_TITLE: &[u16] = &[
            b'S' as u16, b't' as u16, b'a' as u16, b'r' as u16, b't' as u16, 0,
        ];
        const SEARCH_TITLE: &[u16] = &[
            b'S' as u16, b'e' as u16, b'a' as u16, b'r' as u16, b'c' as u16, b'h' as u16, 0,
        ];

        let mut hwnds = Vec::new();
        // SAFETY: Valid null-terminated UTF-16 class and title strings.
        unsafe {
            let start = FindWindowW(CORE_WINDOW.as_ptr(), START_TITLE.as_ptr());
            if !start.is_null() {
                hwnds.push(start);
            }
            let search = FindWindowW(CORE_WINDOW.as_ptr(), SEARCH_TITLE.as_ptr());
            if !search.is_null() {
                hwnds.push(search);
            }
        }
        hwnds
    }

    fn apply_taskbar_region(hwnd: HWND, spec: &Win32TaskbarSpec) {
        // SAFETY: `hwnd` is a valid taskbar window handle.
        unsafe {
            if spec.accent_state == AccentState::Disabled
                || (spec.corner_radius_pt <= 0.5 && spec.floating_margin_pt <= 0.5)
            {
                let _ = SetWindowRgn(hwnd, null_mut(), 1);
                return;
            }

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &raw mut rect) == 0 {
                return;
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                return;
            }

            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let margin_px = (spec.floating_margin_pt * scale).round() as i32;
            let diameter_px = (spec.corner_radius_pt * 2.0 * scale).round() as i32;

            let x1 = margin_px.clamp(0, width / 4);
            let y1 = (margin_px / 2).clamp(0, height / 4);
            let x2 = (width - x1).max(x1 + 1);
            let y2 = (height - y1).max(y1 + 1);

            let hrgn = CreateRoundRectRgn(x1, y1, x2, y2, diameter_px, diameter_px);
            if !hrgn.is_null() {
                // Note: Once `SetWindowRgn` succeeds, the OS owns `hrgn`; we must not call `DeleteObject`.
                let _ = SetWindowRgn(hwnd, hrgn, 1);
            }
        }
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub fn read_system_times() -> Option<(u64, u64, u64)> {
        let mut idle = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: Pointers to valid stack `FILETIME` structs.
        let ok = unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) };
        if ok != 0 {
            Some((
                filetime_to_u64(idle),
                filetime_to_u64(kernel),
                filetime_to_u64(user),
            ))
        } else {
            None
        }
    }

    pub fn read_memory_status() -> (u32, f32, f32) {
        // SAFETY: `MEMORYSTATUSEX` is plain old data; `dwLength` must be initialized before `GlobalMemoryStatusEx`.
        unsafe {
            let mut mem: MEMORYSTATUSEX = MaybeUninit::zeroed().assume_init();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&raw mut mem) != 0 {
                let total_gb = (mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0)) as f32;
                let avail_gb = (mem.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0)) as f32;
                let used_gb = (total_gb - avail_gb).max(0.0);
                (mem.dwMemoryLoad, used_gb, total_gb.max(1.0))
            } else {
                (0, 0.0, 16.0)
            }
        }
    }

    pub fn read_local_clock() -> (String, String) {
        // SAFETY: `SYSTEMTIME` is plain old data populated by `GetLocalTime`.
        unsafe {
            let mut st: SYSTEMTIME = MaybeUninit::zeroed().assume_init();
            GetLocalTime(&raw mut st);
            let hm = format!("{:02}:{:02}", st.wHour, st.wMinute);
            let hms = format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
            (hm, hms)
        }
    }

    pub fn read_foreground_window_title() -> String {
        // SAFETY: `GetForegroundWindow` returns the current foreground HWND or null; `GetWindowTextW` writes UTF-16 up to buffer capacity.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return "Windows Desktop".to_owned();
            }
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if len <= 0 {
                return "Windows Desktop".to_owned();
            }
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            let trimmed = title.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Program Manager") {
                "Windows Desktop".to_owned()
            } else {
                // Keep a clean concise window title for overlay pills
                trimmed.chars().take(36).collect()
            }
        }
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
            corner_radius_pt: 14.0,
            floating_margin_pt: 6.0,
            border_colorref: 0x0030_2010,
            include_secondary_monitors: true,
            style_start_menu: true,
            liquid_glass_mode: true,
        };
        let report = apply_taskbar_spec(&spec, TaskbarBackendMode::Simulated).unwrap();
        assert!(report.simulated);
        assert_eq!(report.windows_affected, 2);
        assert_eq!(spec.corner_preference, DwmCornerPreference::Round);
    }

    #[test]
    fn live_telemetry_sampler_reads_valid_clock_and_memory() {
        let mut sampler = SystemTelemetrySampler::new();
        let snap = sampler.sample_live();
        assert_eq!(snap.clock_hm.len(), 5);
        assert_eq!(snap.clock_hms.len(), 8);
        assert!(snap.memory_total_gb > 0.0);
        assert!(snap.memory_load_pct <= 100);
        assert!(!snap.active_window_title.is_empty());
    }
}
