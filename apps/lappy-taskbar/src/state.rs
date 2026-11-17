//! Modular application state for **LappyTools Studio**, including Taskbar/Start Menu Liquid Glass,
//! Wallpaper Switcher (`.mp4`, `.gif`, GPU Shaders, Images), and `rune::LiveText` widgets.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lappy_core::CustomizerModule;
use lappy_taskbar::{OverlayBarMode, TaskbarConfig, TaskbarModule};
use lappy_wallpaper::{
    GifFrame, WallpaperModule, WallpaperSource, decode_gif_frames, decode_static_image_rgba,
};
use lappy_win32::{SystemMetricsSnapshot, TaskbarBackendMode, Win32TaskbarSpec};
use rune::{Align, Live, LiveText, OverlayHandle, Pixels, Player, ScreenEdge};

pub const METER_TRACK_W: f32 = 38.0;
pub const METER_TRACK_H: f32 = 4.0;

/// Primary navigation tabs in the left Studio rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudioTab {
    #[default]
    Taskbar,
    LiquidGlass,
    Wallpapers,
    BackgroundDaemon,
}

impl StudioTab {
    pub const ALL: [Self; 4] = [
        Self::Taskbar,
        Self::LiquidGlass,
        Self::Wallpapers,
        Self::BackgroundDaemon,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Taskbar => "tab-taskbar",
            Self::LiquidGlass => "tab-glass",
            Self::Wallpapers => "tab-wallpapers",
            Self::BackgroundDaemon => "tab-daemon",
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Taskbar => "Taskbar & Dock",
            Self::LiquidGlass => "Start Menu & Glass",
            Self::Wallpapers => "Wallpaper Switcher",
            Self::BackgroundDaemon => "Background Service",
        }
    }

    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Taskbar => "Backdrop, geometry & overlay",
            Self::LiquidGlass => "Optical lens, bevel & frost",
            Self::Wallpapers => "Shaders, GIF, MP4 & transitions",
            Self::BackgroundDaemon => "Daemon, tray & Win11 hooks",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudioAppearance {
    #[default]
    Dark,
    Light,
    Auto,
}

/// Shared `rune::LiveText` and `rune::Live` handles bound across both the Studio preview
/// and the live desktop `App::overlay` bar. Equal values never wake or rebuild views.
#[derive(Clone)]
pub struct LiveWidgets {
    pub active_window: LiveText,
    pub cpu_ram_short: LiveText,
    pub cpu_ram_detailed: LiveText,
    pub clock_hm: LiveText,
    pub clock_hms: LiveText,
    pub cpu_bar_rect: Live<[f32; 4]>,
    pub ram_bar_rect: Live<[f32; 4]>,
}

impl Default for LiveWidgets {
    fn default() -> Self {
        let snap = SystemMetricsSnapshot::deterministic_default();
        let cpu_w = (snap.cpu_usage_pct / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
        let ram_w =
            (snap.memory_load_pct as f32 / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
        Self {
            active_window: LiveText::new(format!("WS 1 · {}", snap.active_window_title)),
            cpu_ram_short: LiveText::new(snap.format_cpu_ram_short()),
            cpu_ram_detailed: LiveText::new(snap.format_cpu_ram_detailed()),
            clock_hm: LiveText::new(snap.clock_hm),
            clock_hms: LiveText::new(snap.clock_hms),
            cpu_bar_rect: Live::new([0.0, 0.0, cpu_w, METER_TRACK_H]),
            ram_bar_rect: Live::new([0.0, 0.0, ram_w, METER_TRACK_H]),
        }
    }
}

impl LiveWidgets {
    pub fn publish(&self, snap: &SystemMetricsSnapshot) {
        self.active_window
            .set(format!("WS 1 · {}", snap.active_window_title));
        self.cpu_ram_short.set(snap.format_cpu_ram_short());
        self.cpu_ram_detailed.set(snap.format_cpu_ram_detailed());
        self.clock_hm.set(snap.clock_hm.as_str());
        self.clock_hms.set(snap.clock_hms.as_str());

        let cpu_w = (snap.cpu_usage_pct / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
        let ram_w =
            (snap.memory_load_pct as f32 / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
        self.cpu_bar_rect.set([0.0, 0.0, cpu_w, METER_TRACK_H]);
        self.ram_bar_rect.set([0.0, 0.0, ram_w, METER_TRACK_H]);
    }
}

/// Runtime GPU textures and media decoders for `.mp4`, `.gif`, and static image wallpapers.
pub struct MediaWallpaperRuntime {
    pub video_player: Option<Player>,
    pub gif_pixels: Pixels,
    pub static_pixels: Pixels,
    pub shared_gif_frames: Arc<Mutex<Vec<GifFrame>>>,
}

impl Default for MediaWallpaperRuntime {
    fn default() -> Self {
        let gif_pixels = Pixels::new();
        let static_pixels = Pixels::new();
        // Initialize with a clean 2x2 dark pixel so empty draws are valid
        gif_pixels.set(2, 2, vec![16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255]);
        static_pixels.set(2, 2, vec![16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255]);
        Self {
            video_player: None,
            gif_pixels,
            static_pixels,
            shared_gif_frames: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl MediaWallpaperRuntime {
    /// Loads the media backing `source` into the GPU runtime (`Player` for MP4, `Pixels` for GIF/Image).
    pub fn load_source(&mut self, source: &WallpaperSource) {
        match source {
            WallpaperSource::Shader(_) => {
                if let Some(ref player) = self.video_player {
                    player.pause();
                }
                if let Ok(mut guard) = self.shared_gif_frames.lock() {
                    guard.clear();
                }
            }
            WallpaperSource::VideoMp4(path) => {
                if let Ok(mut guard) = self.shared_gif_frames.lock() {
                    guard.clear();
                }
                let player = Player::file(path.to_string_lossy().as_ref());
                player.set_looping(true);
                player.set_muted(true);
                player.play();
                self.video_player = Some(player);
            }
            WallpaperSource::AnimatedGif(path) => {
                if let Some(ref player) = self.video_player {
                    player.pause();
                }
                if let Ok(frames) = decode_gif_frames(path) {
                    if let Some(first) = frames.first() {
                        self.gif_pixels
                            .set(first.width, first.height, first.rgba.clone());
                    }
                    if let Ok(mut guard) = self.shared_gif_frames.lock() {
                        *guard = frames;
                    }
                }
            }
            WallpaperSource::StaticImage(path) => {
                if let Some(ref player) = self.video_player {
                    player.pause();
                }
                if let Ok(mut guard) = self.shared_gif_frames.lock() {
                    guard.clear();
                }
                if let Ok((w, h, rgba)) = decode_static_image_rgba(path) {
                    self.static_pixels.set(w, h, rgba);
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct OverlayState {
    pub config: TaskbarConfig,
    pub widgets: LiveWidgets,
}

pub struct AppState {
    pub tab: StudioTab,
    pub appearance: StudioAppearance,
    pub taskbar: TaskbarModule,
    pub wallpaper: WallpaperModule,
    pub media: MediaWallpaperRuntime,
    pub widgets: LiveWidgets,
    pub keep_running_in_bg: bool,
    pub continuous_enforcer: bool,
    pub overlay_handle: Option<OverlayHandle<OverlayState>>,
    pub shared_win32_spec: Arc<Mutex<Option<Win32TaskbarSpec>>>,
}

impl Default for AppState {
    fn default() -> Self {
        let is_headless = cfg!(test)
            || std::env::args().any(|a| {
                matches!(
                    a.as_str(),
                    "--snap"
                        | "--trace"
                        | "--tree"
                        | "--frames"
                        | "--strip"
                        | "--first-pixels"
                        | "--list-scenes"
                        | "--list-windows"
                        | "--script"
                )
            });
        let mode = if is_headless {
            TaskbarBackendMode::Simulated
        } else {
            TaskbarBackendMode::LiveWin32
        };

        let mut taskbar = TaskbarModule::new(mode);
        let mut wallpaper = WallpaperModule::new(mode);

        // Populate initial telemetry readouts safely via simulation
        let saved_tb = taskbar.backend_mode;
        taskbar.backend_mode = TaskbarBackendMode::Simulated;
        let _ = taskbar.apply();
        taskbar.backend_mode = saved_tb;

        let saved_wp = wallpaper.backend_mode;
        wallpaper.backend_mode = TaskbarBackendMode::Simulated;
        let _ = wallpaper.apply();
        wallpaper.backend_mode = saved_wp;

        Self {
            tab: StudioTab::Taskbar,
            appearance: StudioAppearance::Dark,
            taskbar,
            wallpaper,
            media: MediaWallpaperRuntime::default(),
            widgets: LiveWidgets::default(),
            keep_running_in_bg: true,
            continuous_enforcer: true,
            overlay_handle: None,
            shared_win32_spec: Arc::new(Mutex::new(None)),
        }
    }
}

impl AppState {
    pub fn sync_overlay(&self) {
        let Some(ref handle) = self.overlay_handle else {
            return;
        };
        let cfg = self.taskbar.config.clone();
        match cfg.overlay_mode {
            OverlayBarMode::Off => {
                handle.hide();
            }
            OverlayBarMode::TopPill => {
                handle.place(ScreenEdge::Top, 10.0);
                handle.set_align(Align::Center, 0.0);
                handle.resize((540.0, 34.0));
                handle.update(move |st, _| st.config = cfg);
                handle.show();
            }
            OverlayBarMode::BottomDock => {
                handle.place(ScreenEdge::Bottom, cfg.floating_margin.max(8.0));
                handle.set_align(Align::Center, 0.0);
                handle.resize((560.0, 38.0));
                handle.update(move |st, _| st.config = cfg);
                handle.show();
            }
            OverlayBarMode::CompactHud => {
                handle.place(ScreenEdge::Top, 12.0);
                handle.set_align(Align::End, 16.0);
                handle.resize((270.0, 34.0));
                handle.update(move |st, _| st.config = cfg);
                handle.show();
            }
        }
    }

    pub fn apply_all(&mut self) {
        let _ = self.taskbar.apply();
        if let Ok(mut guard) = self.shared_win32_spec.lock() {
            if self.continuous_enforcer {
                *guard = Some(self.taskbar.config.to_win32_spec());
            } else {
                *guard = None;
            }
        }
        self.sync_overlay();
    }

    pub fn reset_all(&mut self) {
        let _ = self.taskbar.restore_default();
        if let Ok(mut guard) = self.shared_win32_spec.lock() {
            *guard = None;
        }
        self.sync_overlay();
    }

    pub fn trigger_apply_if_auto(&mut self) {
        if self.taskbar.config.auto_apply {
            self.apply_all();
        }
    }

    pub fn select_wallpaper_and_apply(&mut self, index: usize) {
        self.wallpaper.select_wallpaper(index);
        let source = self.wallpaper.active_item().source.clone();
        self.media.load_source(&source);
        let _ = self.wallpaper.apply();
    }

    pub fn import_wallpaper_file(&mut self, path: PathBuf) {
        let idx = self.wallpaper.add_custom_file(path);
        let source = self.wallpaper.active_item().source.clone();
        self.media.load_source(&source);
        let _ = self.wallpaper.apply();
        let _ = idx;
    }
}
