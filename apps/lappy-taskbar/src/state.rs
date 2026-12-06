//! State definitions shared between the Replacement Taskbar overlay (`BarOverlayState`),
//! the Settings window (`SettingsState`), and the background Win32 poller thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use lappy_taskbar::{
    EntryAction, ReplacementTaskbarConfig, TaskbarEntry, resolve_entry_activation,
    sample_taskbar_entries, save_custom_order,
};
use lappy_win32::{SystemMetricsSnapshot, actions, shell};
use rune::{
    Align, AppHandle, LiveText, OverlayHandle, OverlayPlacement, Pixels, ScreenEdge,
};

/// Live Win32 hardware telemetry handles bound to `El::live_text` for zero-rebuild updates.
#[derive(Clone)]
pub struct LiveTelemetry {
    pub clock_hm: LiveText,
    pub date_short: LiveText,
    pub cpu_ram_short: LiveText,
    pub battery_text: LiveText,
}

impl Default for LiveTelemetry {
    fn default() -> Self {
        let snap = SystemMetricsSnapshot::deterministic_default();
        Self {
            clock_hm: LiveText::new(snap.clock_hm.clone()),
            date_short: LiveText::new(snap.date_short.clone()),
            cpu_ram_short: LiveText::new(snap.format_cpu_ram_short()),
            battery_text: LiveText::new(snap.format_battery()),
        }
    }
}

impl LiveTelemetry {
    pub fn publish(&self, snap: &SystemMetricsSnapshot) {
        self.clock_hm.set(snap.clock_hm.as_str());
        self.date_short.set(snap.date_short.as_str());
        self.cpu_ram_short.set(snap.format_cpu_ram_short());
        self.battery_text.set(snap.format_battery());
    }
}

/// Active horizontal drag state for smooth taskbar icon reordering.
#[derive(Clone, Debug)]
pub struct DragIconState {
    pub entry_id: String,
    pub original_idx: usize,
    pub current_idx: usize,
    pub total_dx: f32,
    pub moved: bool,
}

/// Executes a resolved taskbar activation action via Win32.
pub fn execute_resolved_action(action: EntryAction) {
    match action {
        EntryAction::Focus(hwnd) => actions::focus_window(hwnd),
        EntryAction::FocusOrToggle(hwnd) => actions::focus_or_toggle_window(hwnd),
        EntryAction::Launch(path) => actions::launch_shortcut(&path),
        EntryAction::None => {}
    }
}

/// Runtime state owned by the live desktop Replacement Taskbar overlay.
pub struct BarOverlayState {
    pub config: ReplacementTaskbarConfig,
    pub entries: Vec<TaskbarEntry>,
    pub icons: HashMap<String, Pixels>,
    pub hovered_entry_id: Option<String>,
    pub telemetry: LiveTelemetry,
    pub app_handle: Option<AppHandle<SettingsState>>,
    pub shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    pub shared_order: Arc<Mutex<Vec<String>>>,
    pub shared_entries: Arc<Mutex<Vec<TaskbarEntry>>>,
    pub hotkeys_enabled: Arc<AtomicBool>,
    pub shared_revealed: Arc<AtomicBool>,
    pub hold_open_count: Arc<AtomicUsize>,
    pub auto_hide_revealed: bool,
    pub dragging: Option<DragIconState>,
    pub persist_order: bool,
    pub monitor_width_pt: f32,
}

impl Default for BarOverlayState {
    fn default() -> Self {
        Self {
            config: ReplacementTaskbarConfig::default(),
            entries: sample_taskbar_entries(),
            icons: HashMap::new(),
            hovered_entry_id: None,
            telemetry: LiveTelemetry::default(),
            app_handle: None,
            shared_config: Arc::new(Mutex::new(ReplacementTaskbarConfig::default())),
            shared_order: Arc::new(Mutex::new(Vec::new())),
            shared_entries: Arc::new(Mutex::new(sample_taskbar_entries())),
            hotkeys_enabled: Arc::new(AtomicBool::new(true)),
            shared_revealed: Arc::new(AtomicBool::new(true)),
            hold_open_count: Arc::new(AtomicUsize::new(0)),
            auto_hide_revealed: true,
            dragging: None,
            persist_order: !cfg!(test),
            monitor_width_pt: 1920.0,
        }
    }
}

impl BarOverlayState {
    /// Increments the active interaction hold counter so popup menus and drags do not auto-hide.
    pub fn acquire_hold_open(&self) {
        self.hold_open_count.fetch_add(1, Ordering::AcqRel);
    }

    /// Decrements the active interaction hold counter safely.
    pub fn release_hold_open(&self) {
        let _ = self
            .hold_open_count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                Some(n.saturating_sub(1))
            });
    }

    /// Mirrors the current ordered entry list for the global `Win + 1..0` hotkey handler.
    pub fn sync_shared_entries(&self) {
        if let Ok(mut guard) = self.shared_entries.lock() {
            *guard = self.entries.clone();
        }
    }

    /// Activates the taskbar item at `idx` using normal or new-instance semantics.
    pub fn activate_entry_at(&self, idx: usize, new_instance: bool) {
        if let Some(entry) = self.entries.get(idx) {
            execute_resolved_action(resolve_entry_activation(entry, new_instance));
        }
    }
}

/// Navigation pages in the two-pane LappyTools Studio window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Dimensions,
    ShellPrivacy,
    Shortcuts,
    Diagnostics,
}

impl SettingsTab {
    pub const TASKBAR_GROUP: [Self; 3] = [Self::Appearance, Self::Dimensions, Self::ShellPrivacy];
    pub const WORKSPACE_GROUP: [Self; 2] = [Self::Shortcuts, Self::Diagnostics];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "nav-appearance",
            Self::Dimensions => "nav-dimensions",
            Self::ShellPrivacy => "nav-shell",
            Self::Shortcuts => "nav-shortcuts",
            Self::Diagnostics => "nav-diagnostics",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Dimensions => "Dimensions",
            Self::ShellPrivacy => "Shell & Privacy",
            Self::Shortcuts => "Shortcuts",
            Self::Diagnostics => "Diagnostics",
        }
    }

    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Layout structure, glass optics, and color palette",
            Self::Dimensions => "Bar sizing, corner rounding, floating offset, and slot ordering",
            Self::ShellPrivacy => "Native Windows shell integration, behavior, and screenshot privacy",
            Self::Shortcuts => "Global Win + 1..0 keybindings and direct gesture reference",
            Self::Diagnostics => "In-memory safety checks, live display telemetry, and instant recovery",
        }
    }
}

/// Runtime state owned by the LappyTools Studio / Settings window & `--snap` previews.
pub struct SettingsState {
    pub active_tab: SettingsTab,
    pub config: ReplacementTaskbarConfig,
    pub preview_entries: Vec<TaskbarEntry>,
    pub telemetry: LiveTelemetry,
    pub bar_handle: Option<OverlayHandle<BarOverlayState>>,
    pub shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    pub shared_order: Arc<Mutex<Vec<String>>>,
    pub hotkeys_enabled: Arc<AtomicBool>,
    pub auto_hide_revealed: Arc<AtomicBool>,
    pub monitor_width_pt: f32,
    pub monitor_scale: f32,
    pub is_headless: bool,
    pub status_line: String,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::default(),
            config: ReplacementTaskbarConfig::default(),
            preview_entries: sample_taskbar_entries(),
            telemetry: LiveTelemetry::default(),
            bar_handle: None,
            shared_config: Arc::new(Mutex::new(ReplacementTaskbarConfig::default())),
            shared_order: Arc::new(Mutex::new(Vec::new())),
            hotkeys_enabled: Arc::new(AtomicBool::new(true)),
            auto_hide_revealed: Arc::new(AtomicBool::new(true)),
            monitor_width_pt: 1920.0,
            monitor_scale: 1.0,
            is_headless: cfg!(test),
            status_line: "Ready · In-memory replacement active (no registry edits)".to_owned(),
        }
    }
}

/// Applies Win32 taskbar visibility and work-area reservation cleanly (zero registry writes).
pub fn sync_shell_visibility_and_work_area(cfg: &ReplacementTaskbarConfig) {
    if cfg.hide_native_taskbar {
        shell::hide_native_taskbar(cfg.include_secondary_monitors);
    } else {
        shell::restore_native_taskbar_now();
    }

    if cfg.effective_reserve_work_area() {
        let bottom = cfg.position == lappy_taskbar::BarPosition::Bottom;
        shell::reserve_work_area(bottom, cfg.reserved_height_pt());
    } else {
        shell::restore_work_area();
    }
}

impl SettingsState {
    /// Applies current config to the Win32 shell (if not headless) and updates the live overlay bar.
    pub fn apply_config(&mut self) {
        if let Ok(mut guard) = self.shared_config.lock() {
            *guard = self.config.clone();
        }
        self.hotkeys_enabled.store(
            self.config.enable_win_number_shortcuts && !self.is_headless,
            Ordering::Release,
        );
        if !self.config.auto_hide {
            self.auto_hide_revealed.store(true, Ordering::Release);
        }

        if !self.is_headless {
            sync_shell_visibility_and_work_area(&self.config);
        }

        self.status_line = format!(
            "{} · {} · {} · {} pt height · {}{}",
            self.config.layout.label(),
            self.config.theme.label(),
            self.config.position.label(),
            self.config.bar_height.round() as i32,
            if self.config.hide_native_taskbar {
                "Native hidden"
            } else {
                "Native visible"
            },
            if self.config.auto_hide {
                " · Auto-Hide"
            } else {
                ""
            }
        );

        if let Some(ref handle) = self.bar_handle {
            let cfg = self.config.clone();
            let edge = match cfg.position {
                lappy_taskbar::BarPosition::Bottom => ScreenEdge::Bottom,
                lappy_taskbar::BarPosition::Top => ScreenEdge::Top,
            };
            handle.set_placement(Some(OverlayPlacement::Edge {
                edge,
                margin: 0.0,
                align: Align::Center,
                inset: 0.0,
            }));
            handle.resize((self.monitor_width_pt, cfg.canvas_height_pt()));
            let exclude_capture = cfg.hide_in_screenshots;
            handle.update(move |st, tx| {
                if !cfg.auto_hide {
                    st.auto_hide_revealed = true;
                }
                st.config = cfg;
                tx.animated();
            });
            handle.set_exclude_from_capture(exclude_capture);
            handle.show();
        }
    }

    /// Clears custom drag-reordered icon slots and persists the empty order in AppData.
    pub fn reset_custom_icon_order(&mut self) {
        if let Ok(mut guard) = self.shared_order.lock() {
            guard.clear();
        }
        if !self.is_headless {
            save_custom_order(&[]);
        }
        self.status_line = "Icon order reset to default".to_owned();
    }

    /// Restores all taskbar settings to curated defaults and applies them immediately.
    pub fn reset_config_to_defaults(&mut self) {
        self.config = ReplacementTaskbarConfig::default();
        self.apply_config();
    }
}

/// Applies `cfg` cleanly when changed directly from the right-click context menu on the bar.
pub fn apply_bar_config_from_overlay(
    cfg: ReplacementTaskbarConfig,
    shared: &Arc<Mutex<ReplacementTaskbarConfig>>,
    hotkeys_enabled: &Arc<AtomicBool>,
    auto_hide_revealed: &Arc<AtomicBool>,
    app_handle: &Option<AppHandle<SettingsState>>,
) {
    if let Ok(mut guard) = shared.lock() {
        *guard = cfg.clone();
    }
    hotkeys_enabled.store(cfg.enable_win_number_shortcuts, Ordering::Release);
    if !cfg.auto_hide {
        auto_hide_revealed.store(true, Ordering::Release);
    }
    sync_shell_visibility_and_work_area(&cfg);
    if let Some(app) = app_handle {
        app.update(move |st, _| {
            st.config = cfg;
            if let Some(ref bar) = st.bar_handle {
                bar.set_exclude_from_capture(st.config.hide_in_screenshots);
            }
        });
    }
}
