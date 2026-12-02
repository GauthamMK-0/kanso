//! Seelen-UI-inspired Windows 11 Replacement Taskbar domain model for **LappyTools**.
//!
//! Defines layout modes ([`BarLayout`]: Split Islands, Floating Dock, Full Bar),
//! themes ([`BarTheme`]), positioning ([`BarPosition`]), configuration
//! ([`ReplacementTaskbarConfig`]), and live pinned + running window merging
//! ([`merge_taskbar_entries`]).

use lappy_core::RgbaColor;
use lappy_win32::{DesktopWindow, PinnedShortcut};

/// Visual structure of the replacement taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarLayout {
    /// Signature Seelen-style 3-island layout: Start/Search left pill, centered App Dock, right System/Clock pill.
    #[default]
    SplitIslands,
    /// Single centered floating dock pill containing Start, Apps, System telemetry & Clock.
    FloatingDock,
    /// Sleek edge-to-edge full-width taskbar with rounded subtle elevation.
    FullBar,
}

impl BarLayout {
    pub const ALL: [Self; 3] = [Self::SplitIslands, Self::FloatingDock, Self::FullBar];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SplitIslands => "split-islands",
            Self::FloatingDock => "floating-dock",
            Self::FullBar => "full-bar",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SplitIslands => "Split Islands",
            Self::FloatingDock => "Floating Dock",
            Self::FullBar => "Full Bar",
        }
    }
}

/// Screen edge where the replacement taskbar sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPosition {
    #[default]
    Bottom,
    Top,
}

impl BarPosition {
    pub const ALL: [Self; 2] = [Self::Bottom, Self::Top];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Top => "Top",
        }
    }
}

/// Visual color palette for the replacement taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarTheme {
    #[default]
    ObsidianGlass,
    MidnightFrost,
    EmeraldCarbon,
    DaylightGlass,
}

/// Resolved RGBA tokens for a [`BarTheme`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarThemePalette {
    pub dark: bool,
    pub surface: RgbaColor,
    pub border: RgbaColor,
    pub chip_bg: RgbaColor,
    pub active_chip_bg: RgbaColor,
    pub text: RgbaColor,
    pub text_muted: RgbaColor,
    pub accent_hue: f32,
}

impl BarTheme {
    pub const ALL: [Self; 4] = [
        Self::ObsidianGlass,
        Self::MidnightFrost,
        Self::EmeraldCarbon,
        Self::DaylightGlass,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ObsidianGlass => "Obsidian",
            Self::MidnightFrost => "Frost Blue",
            Self::EmeraldCarbon => "Emerald",
            Self::DaylightGlass => "Daylight",
        }
    }

    #[must_use]
    pub const fn palette(self) -> BarThemePalette {
        match self {
            Self::ObsidianGlass => BarThemePalette {
                dark: true,
                surface: RgbaColor::new(16, 19, 27, 232),
                border: RgbaColor::new(255, 255, 255, 42),
                chip_bg: RgbaColor::new(255, 255, 255, 18),
                active_chip_bg: RgbaColor::new(56, 189, 248, 52),
                text: RgbaColor::new(244, 247, 252, 255),
                text_muted: RgbaColor::new(168, 179, 198, 255),
                accent_hue: 205.0,
            },
            Self::MidnightFrost => BarThemePalette {
                dark: true,
                surface: RgbaColor::new(12, 26, 44, 224),
                border: RgbaColor::new(125, 211, 252, 64),
                chip_bg: RgbaColor::new(186, 230, 253, 22),
                active_chip_bg: RgbaColor::new(59, 130, 246, 68),
                text: RgbaColor::new(240, 248, 255, 255),
                text_muted: RgbaColor::new(165, 194, 224, 255),
                accent_hue: 225.0,
            },
            Self::EmeraldCarbon => BarThemePalette {
                dark: true,
                surface: RgbaColor::new(12, 28, 24, 230),
                border: RgbaColor::new(110, 231, 183, 56),
                chip_bg: RgbaColor::new(167, 243, 208, 20),
                active_chip_bg: RgbaColor::new(16, 185, 129, 64),
                text: RgbaColor::new(238, 252, 246, 255),
                text_muted: RgbaColor::new(158, 208, 188, 255),
                accent_hue: 162.0,
            },
            Self::DaylightGlass => BarThemePalette {
                dark: false,
                surface: RgbaColor::new(244, 247, 252, 236),
                border: RgbaColor::new(15, 23, 42, 34),
                chip_bg: RgbaColor::new(15, 23, 42, 14),
                active_chip_bg: RgbaColor::new(37, 99, 235, 36),
                text: RgbaColor::new(18, 24, 38, 255),
                text_muted: RgbaColor::new(78, 89, 110, 255),
                accent_hue: 245.0,
            },
        }
    }
}

/// Headroom above/below the bar inside the Rune overlay canvas so hover tooltip pills never clip.
pub const TOOLTIP_HEADROOM_PT: f32 = 38.0;

/// Declarative configuration for the Replacement Taskbar.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplacementTaskbarConfig {
    pub layout: BarLayout,
    pub position: BarPosition,
    pub theme: BarTheme,
    /// Height of the visible taskbar pills/bar (`44.0..=60.0` pt).
    pub bar_height: f32,
    /// Distance from screen edges (`0.0..=16.0` pt; forced to `0.0` in [`BarLayout::FullBar`]).
    pub margin: f32,
    /// Corner radius of pills (`8.0..=24.0` pt; clamped to `0.0` in [`BarLayout::FullBar`]).
    pub corner_radius: f32,
    /// Whether to hide the native Windows `Shell_TrayWnd` while our replacement taskbar is active.
    pub hide_native_taskbar: bool,
    /// Whether to reserve desktop work area (`SPI_SETWORKAREA`) in memory so maximized windows sit cleanly beside the bar.
    pub reserve_work_area: bool,
    /// Whether to show live CPU/RAM metrics in the right system cluster.
    pub show_system_metrics: bool,
    /// Whether to include pinned Windows shortcuts alongside running apps.
    pub show_pinned_apps: bool,
    /// Whether to also hide secondary monitor native taskbars (`Shell_SecondaryTrayWnd`).
    pub include_secondary_monitors: bool,
}

impl Default for ReplacementTaskbarConfig {
    fn default() -> Self {
        Self {
            layout: BarLayout::SplitIslands,
            position: BarPosition::Bottom,
            theme: BarTheme::ObsidianGlass,
            bar_height: 48.0,
            margin: 8.0,
            corner_radius: 16.0,
            hide_native_taskbar: true,
            reserve_work_area: true,
            show_system_metrics: true,
            show_pinned_apps: true,
            include_secondary_monitors: false,
        }
    }
}

impl ReplacementTaskbarConfig {
    #[must_use]
    pub fn effective_margin(&self) -> f32 {
        match self.layout {
            BarLayout::FullBar => 0.0,
            BarLayout::SplitIslands | BarLayout::FloatingDock => self.margin.clamp(0.0, 16.0),
        }
    }

    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        match self.layout {
            BarLayout::FullBar => 0.0,
            BarLayout::SplitIslands | BarLayout::FloatingDock => {
                self.corner_radius.clamp(6.0, self.bar_height / 2.0)
            }
        }
    }

    /// Logical height reserved along the screen edge (`bar_height + effective_margin`).
    #[must_use]
    pub fn reserved_height_pt(&self) -> f32 {
        self.bar_height.clamp(42.0, 64.0) + self.effective_margin()
    }

    /// Total logical height of the transparent overlay surface including hover tooltip headroom.
    #[must_use]
    pub fn canvas_height_pt(&self) -> f32 {
        self.reserved_height_pt() + TOOLTIP_HEADROOM_PT
    }
}

/// Merged pinned shortcut + live running window group rendered as a single taskbar icon tile.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarEntry {
    pub id: String,
    pub label: String,
    pub tooltip: String,
    pub icon_key: String,
    pub launch_path: Option<String>,
    pub windows: Vec<DesktopWindow>,
    pub is_focused: bool,
    pub is_minimized: bool,
    pub accent_hue: f32,
}

fn deterministic_hue(seed: &str) -> f32 {
    let mut hash: u32 = 2166136261;
    for b in seed.bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(16777619);
    }
    ((hash % 12) as f32 * 30.0 + 195.0) % 360.0
}

fn shortcut_matches_window(pinned: &PinnedShortcut, win: &DesktopWindow) -> bool {
    if let Some(ref target_stem) = pinned.target_exe_stem
        && !target_stem.is_empty()
        && !win.exe_stem.is_empty()
        && target_stem == &win.exe_stem
    {
        return true;
    }
    let pname = pinned.name.to_ascii_lowercase();
    if pname.contains("file explorer") && win.exe_stem == "explorer" {
        return true;
    }
    if pname.contains("terminal") && matches!(win.exe_stem.as_str(), "windowsterminal" | "wt") {
        return true;
    }
    if !win.exe_stem.is_empty() && pname.contains(&win.exe_stem) {
        return true;
    }
    false
}

/// Merges Windows pinned taskbar shortcuts with live open desktop windows into unified taskbar entries.
#[must_use]
pub fn merge_taskbar_entries(
    pinned: &[PinnedShortcut],
    windows: &[DesktopWindow],
    show_pinned: bool,
) -> Vec<TaskbarEntry> {
    let mut entries = Vec::new();
    let mut used = vec![false; windows.len()];

    if show_pinned {
        for (idx, p) in pinned.iter().enumerate() {
            let mut matched = Vec::new();
            for (wi, win) in windows.iter().enumerate() {
                if !used[wi] && shortcut_matches_window(p, win) {
                    used[wi] = true;
                    matched.push(win.clone());
                }
            }
            let is_focused = matched.iter().any(|w| w.is_focused);
            let is_minimized = !matched.is_empty() && matched.iter().all(|w| w.is_minimized);
            let tooltip = matched
                .iter()
                .find(|w| w.is_focused)
                .or_else(|| matched.first())
                .map(|w| w.title.clone())
                .unwrap_or_else(|| p.name.clone());
            let icon_key = matched
                .first()
                .filter(|w| !w.exe_path.is_empty())
                .map(|w| w.exe_path.clone())
                .unwrap_or_else(|| p.lnk_path.clone());

            entries.push(TaskbarEntry {
                id: format!("pin-{idx}-{}", p.name.to_ascii_lowercase()),
                label: p.name.clone(),
                tooltip,
                icon_key,
                launch_path: Some(p.lnk_path.clone()),
                windows: matched,
                is_focused,
                is_minimized,
                accent_hue: deterministic_hue(&p.name),
            });
        }
    }

    // Group remaining unmatched running windows by `exe_stem` (or `hwnd` when stem unavailable).
    let mut group_order: Vec<String> = Vec::new();
    let mut groups: Vec<(String, Vec<DesktopWindow>)> = Vec::new();

    for (wi, win) in windows.iter().enumerate() {
        if used[wi] {
            continue;
        }
        let group_key = if !win.exe_stem.is_empty() {
            format!("exe:{}", win.exe_stem)
        } else {
            format!("hwnd:{}", win.hwnd)
        };
        if let Some(pos) = group_order.iter().position(|k| k == &group_key) {
            groups[pos].1.push(win.clone());
        } else {
            group_order.push(group_key.clone());
            groups.push((group_key, vec![win.clone()]));
        }
    }

    for (key, wins) in groups {
        let primary = &wins[0];
        let is_focused = wins.iter().any(|w| w.is_focused);
        let is_minimized = wins.iter().all(|w| w.is_minimized);
        let label = if !primary.exe_stem.is_empty() {
            let mut chars = primary.exe_stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => primary.title.clone(),
            }
        } else {
            primary.title.clone()
        };
        let tooltip = wins
            .iter()
            .find(|w| w.is_focused)
            .unwrap_or(primary)
            .title
            .clone();
        let icon_key = if !primary.exe_path.is_empty() {
            primary.exe_path.clone()
        } else {
            format!("hwnd:{}", primary.hwnd)
        };

        entries.push(TaskbarEntry {
            id: key.clone(),
            label,
            tooltip,
            icon_key,
            launch_path: None,
            windows: wins,
            is_focused,
            is_minimized,
            accent_hue: deterministic_hue(&key),
        });
    }

    entries
}

/// Deterministic preview entries shown in Settings preview and `--snap` headless renders.
#[must_use]
pub fn sample_taskbar_entries() -> Vec<TaskbarEntry> {
    let mk_win = |hwnd: isize, title: &str, stem: &str, focused: bool, minimized: bool| DesktopWindow {
        hwnd,
        pid: 1000 + hwnd as u32,
        title: title.to_owned(),
        exe_path: String::new(),
        exe_stem: stem.to_owned(),
        is_focused: focused,
        is_minimized: minimized,
    };

    vec![
        TaskbarEntry {
            id: "sample-explorer".into(),
            label: "Files".into(),
            tooltip: "File Explorer · C:\\ML_Projects\\LappyTools".into(),
            icon_key: "sample-explorer".into(),
            launch_path: None,
            windows: vec![mk_win(1, "File Explorer", "explorer", false, false)],
            is_focused: false,
            is_minimized: false,
            accent_hue: 45.0,
        },
        TaskbarEntry {
            id: "sample-zen".into(),
            label: "Zen".into(),
            tooltip: "Zen Browser — GitHub · anomalyco/rune".into(),
            icon_key: "sample-zen".into(),
            launch_path: None,
            windows: vec![mk_win(2, "Zen Browser", "zen", true, false)],
            is_focused: true,
            is_minimized: false,
            accent_hue: 215.0,
        },
        TaskbarEntry {
            id: "sample-code".into(),
            label: "IDE".into(),
            tooltip: "Antigravity IDE — LappyTools".into(),
            icon_key: "sample-code".into(),
            launch_path: None,
            windows: vec![mk_win(3, "Antigravity IDE", "antigravity", false, false)],
            is_focused: false,
            is_minimized: false,
            accent_hue: 265.0,
        },
        TaskbarEntry {
            id: "sample-terminal".into(),
            label: "Term".into(),
            tooltip: "Windows Terminal (PowerShell)".into(),
            icon_key: "sample-terminal".into(),
            launch_path: None,
            windows: vec![mk_win(4, "Windows Terminal", "windowsterminal", false, true)],
            is_focused: false,
            is_minimized: true,
            accent_hue: 165.0,
        },
        TaskbarEntry {
            id: "sample-music".into(),
            label: "Music".into(),
            tooltip: "Spotify (Pinned)".into(),
            icon_key: "sample-music".into(),
            launch_path: Some("Spotify.lnk".into()),
            windows: Vec::new(),
            is_focused: false,
            is_minimized: false,
            accent_hue: 145.0,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_pinned_shortcuts_and_open_windows_cleanly() {
        let pinned = vec![
            PinnedShortcut {
                name: "File Explorer".into(),
                lnk_path: "Explorer.lnk".into(),
                target_exe_stem: Some("explorer".into()),
            },
            PinnedShortcut {
                name: "Terminal".into(),
                lnk_path: "Terminal.lnk".into(),
                target_exe_stem: Some("wt".into()),
            },
        ];
        let windows = vec![
            DesktopWindow {
                hwnd: 10,
                pid: 100,
                title: "Documents".into(),
                exe_path: "C:\\Windows\\explorer.exe".into(),
                exe_stem: "explorer".into(),
                is_focused: false,
                is_minimized: false,
            },
            DesktopWindow {
                hwnd: 20,
                pid: 200,
                title: "Zen Browser".into(),
                exe_path: "C:\\Program Files\\Zen\\zen.exe".into(),
                exe_stem: "zen".into(),
                is_focused: true,
                is_minimized: false,
            },
        ];

        let merged = merge_taskbar_entries(&pinned, &windows, true);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].windows.len(), 1);
        assert_eq!(merged[0].tooltip, "Documents");
        assert!(merged[1].windows.is_empty());
        assert_eq!(merged[2].label, "Zen");
        assert!(merged[2].is_focused);

        // Without pinned shortcuts, only running windows appear
        let running_only = merge_taskbar_entries(&pinned, &windows, false);
        assert_eq!(running_only.len(), 2);
    }

    #[test]
    fn full_bar_forces_zero_margin_and_radius() {
        let mut cfg = ReplacementTaskbarConfig::default();
        assert_eq!(cfg.effective_margin(), 8.0);
        cfg.layout = BarLayout::FullBar;
        assert_eq!(cfg.effective_margin(), 0.0);
        assert_eq!(cfg.effective_radius(), 0.0);
    }
}
