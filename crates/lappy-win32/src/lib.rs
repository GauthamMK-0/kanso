//! Zero-registry Windows taskbar replacement backend for **LappyTools**.
//!
//! Provides pure in-memory Win32 APIs for:
//! - [`shell`]: hiding/restoring the native Windows taskbar & reserving work area (`SPIF_SENDCHANGE` only)
//! - [`windows`]: live window enumeration (`EnumWindows` + `DWMWA_CLOAKED`), pinned `.lnk` discovery, & `HICON` RGBA extraction
//! - [`actions`]: window focus/minimize/close, `.lnk` launch, and native Windows Start/Search/TaskView/QuickSettings triggers
//! - [`telemetry`]: real-time CPU, RAM, Battery, Clock, and Date sampling

pub mod actions;
pub mod shell;
pub mod telemetry;
pub mod windows;

pub use shell::{
    MonitorGeometry, compute_reserved_work_area, hide_native_taskbar,
    install_emergency_restore_hooks, keep_native_taskbar_hidden, primary_monitor_geometry,
    reserve_work_area, restore_native_taskbar_now, restore_work_area,
};
pub use telemetry::{SystemMetricsSnapshot, SystemTelemetrySampler};
pub use windows::{
    DesktopWindow, PinnedShortcut, discover_pinned_shortcuts, enumerate_taskbar_windows,
    extract_file_icon_rgba, extract_window_icon_rgba, init_com_apartment,
};
