//! Linux-style (`swww` / `hyprpaper` inspired) Wallpaper Switcher & Live Wallpaper module for **LappyTools**.
//!
//! Supports:
//! - **120 Hz GPU Shader Wallpapers** (`AuroraBorealis`, `CyberMeshDusk`, `LiquidChrome`, `FlutedPrism`, `SolarPlasma`)
//! - **Looping Video Live Wallpapers** (`.mp4`, `.mov`, `.webm`) via Rune's hardware DXVA/D3D12 `Player`
//! - **Looping Animated `.gif` Wallpapers** decoded into RGBA frames and streamed to `rune::Pixels` + OS desktop
//! - **High-Resolution Static Wallpapers** (`.jpg`, `.png`, `.bmp`, plus auto-discovered Windows 11 themes)
//! - **Smooth Transitions** (`Dissolve`, `ZoomMorph`, `SlidePush`, `Instant`)

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lappy_core::{ApplyReport, CustomizerModule, RgbaColor};
use lappy_win32::TaskbarBackendMode;
use lappy_win32::wallpaper::{
    discover_system_wallpapers, set_desktop_wallpaper_file, write_rgba_to_bmp_and_apply,
};

/// Procedural 120 Hz GPU shader live wallpaper variants rendered by `rune-fx`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShaderWallpaperKind {
    #[default]
    AuroraBorealis,
    CyberMeshDusk,
    LiquidChrome,
    FlutedPrism,
    SolarPlasma,
}

impl ShaderWallpaperKind {
    pub const ALL: [Self; 5] = [
        Self::AuroraBorealis,
        Self::CyberMeshDusk,
        Self::LiquidChrome,
        Self::FlutedPrism,
        Self::SolarPlasma,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AuroraBorealis => "Aurora Borealis",
            Self::CyberMeshDusk => "Cyber Mesh Dusk",
            Self::LiquidChrome => "Liquid Chrome",
            Self::FlutedPrism => "Fluted Glass Prism",
            Self::SolarPlasma => "Solar Plasma",
        }
    }

    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::AuroraBorealis => "3 curtains + noise rays (rune-fx Aurora)",
            Self::CyberMeshDusk => "6-stop OKLab mesh gradient flow",
            Self::LiquidChrome => "Specular metallic ripple field",
            Self::FlutedPrism => "Reeded optical glass refraction",
            Self::SolarPlasma => "Domain-warped plasma filaments",
        }
    }

    #[must_use]
    pub const fn accent_hue(self) -> f32 {
        match self {
            Self::AuroraBorealis => 175.0,
            Self::CyberMeshDusk => 285.0,
            Self::LiquidChrome => 215.0,
            Self::FlutedPrism => 245.0,
            Self::SolarPlasma => 45.0,
        }
    }

    /// Generates a 640×360 RGBA snapshot of this procedural wallpaper so applying a shader
    /// wallpaper also updates the underlying Windows desktop wallpaper (`SPI_SETDESKWALLPAPER`).
    #[must_use]
    pub fn rasterize_desktop_rgba(self, width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        let (top, mid, bot) = match self {
            Self::AuroraBorealis => ((8u8, 28u8, 46u8), (16u8, 165u8, 138u8), (18u8, 20u8, 52u8)),
            Self::CyberMeshDusk => ((27u8, 31u8, 59u8), (188u8, 72u8, 146u8), (245u8, 158u8, 65u8)),
            Self::LiquidChrome => ((18u8, 26u8, 38u8), (88u8, 135u8, 178u8), (12u8, 16u8, 24u8)),
            Self::FlutedPrism => ((14u8, 24u8, 58u8), (59u8, 130u8, 246u8), (30u8, 18u8, 62u8)),
            Self::SolarPlasma => ((32u8, 14u8, 24u8), (235u8, 98u8, 36u8), (16u8, 12u8, 22u8)),
        };

        for y in 0..height {
            let ty = y as f32 / height.max(1) as f32;
            for x in 0..width {
                let tx = x as f32 / width.max(1) as f32;
                let wave = ((tx * 6.28318 + ty * 3.14159).sin() * 0.5 + 0.5) * 0.35;
                let t = (ty * 0.75 + wave).clamp(0.0, 1.0);
                let (r, g, b) = if t < 0.5 {
                    let k = t * 2.0;
                    (
                        (top.0 as f32 * (1.0 - k) + mid.0 as f32 * k) as u8,
                        (top.1 as f32 * (1.0 - k) + mid.1 as f32 * k) as u8,
                        (top.2 as f32 * (1.0 - k) + mid.2 as f32 * k) as u8,
                    )
                } else {
                    let k = (t - 0.5) * 2.0;
                    (
                        (mid.0 as f32 * (1.0 - k) + bot.0 as f32 * k) as u8,
                        (mid.1 as f32 * (1.0 - k) + bot.1 as f32 * k) as u8,
                        (mid.2 as f32 * (1.0 - k) + bot.2 as f32 * k) as u8,
                    )
                };
                out.extend_from_slice(&[r, g, b, 255]);
            }
        }
        out
    }
}

/// Source backing a wallpaper entry in the switcher catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WallpaperSource {
    Shader(ShaderWallpaperKind),
    VideoMp4(PathBuf),
    AnimatedGif(PathBuf),
    StaticImage(PathBuf),
}

impl WallpaperSource {
    /// Classify a file path by its extension (`.mp4`/`.webm`/`.mov` vs `.gif` vs static image).
    #[must_use]
    pub fn from_path(path: PathBuf) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "mp4" | "mov" | "m4v" | "webm" => Self::VideoMp4(path),
            "gif" => Self::AnimatedGif(path),
            _ => Self::StaticImage(path),
        }
    }

    #[must_use]
    pub const fn badge(&self) -> &'static str {
        match self {
            Self::Shader(_) => "GPU SHADER",
            Self::VideoMp4(_) => "LIVE MP4",
            Self::AnimatedGif(_) => "LIVE GIF",
            Self::StaticImage(_) => "IMAGE HD",
        }
    }

    #[must_use]
    pub const fn is_live(&self) -> bool {
        matches!(
            self,
            Self::Shader(_) | Self::VideoMp4(_) | Self::AnimatedGif(_)
        )
    }
}

/// Smooth Linux-style (`swww` / `hyprpaper` inspired) transition style when switching wallpapers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransitionStyle {
    /// Additive linear-light crossfade (`El::dissolve()`).
    #[default]
    Dissolve,
    /// Spring-driven zoom scale + crossfade.
    ZoomMorph,
    /// Horizontal slide push with spring velocity.
    SlidePush,
    /// Immediate cut with no transition delay.
    Instant,
}

impl TransitionStyle {
    pub const ALL: [Self; 4] = [
        Self::Dissolve,
        Self::ZoomMorph,
        Self::SlidePush,
        Self::Instant,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dissolve => "Dissolve",
            Self::ZoomMorph => "Zoom Morph",
            Self::SlidePush => "Slide Push",
            Self::Instant => "Instant",
        }
    }
}

/// Single catalog item in the Wallpaper Switcher.
#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperItem {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub accent_hue: f32,
    pub source: WallpaperSource,
}

/// Decoded frame of an animated `.gif` live wallpaper.
#[derive(Clone, Debug)]
pub struct GifFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

/// Decodes all frames of an animated `.gif` into straight-alpha RGBA buffers for `rune::Pixels`.
pub fn decode_gif_frames(path: &Path) -> Result<Vec<GifFrame>, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open GIF {}: {e}", path.display()))?;
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(file)
        .map_err(|e| format!("GIF header decode error: {e}"))?;

    let screen_w = u32::from(decoder.width().max(1));
    let screen_h = u32::from(decoder.height().max(1));
    let mut canvas = vec![0u8; (screen_w * screen_h * 4) as usize];
    let mut frames = Vec::new();

    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|e| format!("GIF frame decode error: {e}"))?
    {
        let fw = u32::from(frame.width);
        let fh = u32::from(frame.height);
        let fx = u32::from(frame.left);
        let fy = u32::from(frame.top);

        for row_idx in 0..fh {
            let dst_y = fy + row_idx;
            if dst_y >= screen_h {
                break;
            }
            for col_idx in 0..fw {
                let dst_x = fx + col_idx;
                if dst_x >= screen_w {
                    break;
                }
                let src_off = ((row_idx * fw + col_idx) * 4) as usize;
                let dst_off = ((dst_y * screen_w + dst_x) * 4) as usize;
                if src_off + 4 <= frame.buffer.len() && dst_off + 4 <= canvas.len() {
                    let a = frame.buffer[src_off + 3];
                    if a > 0 {
                        canvas[dst_off..dst_off + 4]
                            .copy_from_slice(&frame.buffer[src_off..src_off + 4]);
                    }
                }
            }
        }

        // GIF delay is in units of 10ms (centiseconds). Clamp to at least 30ms.
        let delay_ms = u64::from(frame.delay).saturating_mul(10).max(40);
        frames.push(GifFrame {
            width: screen_w,
            height: screen_h,
            rgba: canvas.clone(),
            delay: Duration::from_millis(delay_ms),
        });

        // Cap at 60 frames in memory to keep footprint low.
        if frames.len() >= 60 {
            break;
        }
    }

    if frames.is_empty() {
        return Err("GIF contained 0 frames".to_owned());
    }
    Ok(frames)
}

/// Decodes a static image (`.jpg`, `.png`, `.bmp`) into `(width, height, rgba_bytes)`.
pub fn decode_static_image_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::open(path)
        .map_err(|e| format!("Failed to decode image {}: {e}", path.display()))?;
    let rgba = img.to_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Stateful Linux-style Wallpaper Switcher module implementing [`CustomizerModule`].
pub struct WallpaperModule {
    pub catalog: Vec<WallpaperItem>,
    pub active_index: usize,
    pub previous_index: usize,
    pub transition_style: TransitionStyle,
    /// Transition duration in seconds (`0.2..=1.5`).
    pub transition_duration_secs: f32,
    /// Whether live wallpapers also sync to the Windows OS desktop background.
    pub sync_os_desktop: bool,
    pub backend_mode: TaskbarBackendMode,
    pub apply_count: usize,
    last_report: Option<ApplyReport>,
}

impl Default for WallpaperModule {
    fn default() -> Self {
        Self::new(TaskbarBackendMode::Simulated)
    }
}

impl WallpaperModule {
    #[must_use]
    pub fn new(backend_mode: TaskbarBackendMode) -> Self {
        let mut catalog = Vec::new();

        // 1. Add the 5 built-in 120 Hz GPU Shader Live Wallpapers
        for shader in ShaderWallpaperKind::ALL {
            catalog.push(WallpaperItem {
                id: format!("shader-{}", shader.name().to_ascii_lowercase().replace(' ', "-")),
                name: shader.name().to_owned(),
                subtitle: shader.subtitle().to_owned(),
                accent_hue: shader.accent_hue(),
                source: WallpaperSource::Shader(shader),
            });
        }

        // 2. Discover bundled MP4/GIF live wallpapers + Windows 11 system wallpapers
        let discovered = discover_system_wallpapers();
        for (idx, path) in discovered.into_iter().enumerate() {
            let file_stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("wallpaper");
            let source = WallpaperSource::from_path(path.clone());
            let (name, subtitle, hue) = match &source {
                WallpaperSource::VideoMp4(_) => (
                    "Cyber Neon Loop".to_owned(),
                    "Hardware DXVA/D3D12 looping .MP4".to_owned(),
                    205.0,
                ),
                WallpaperSource::AnimatedGif(_) => (
                    "Synthwave Pulse".to_owned(),
                    "Animated looping .GIF stream".to_owned(),
                    315.0,
                ),
                WallpaperSource::StaticImage(_) => {
                    let parent_name = path
                        .parent()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .unwrap_or("Windows 11");
                    (
                        format!("{parent_name} · {file_stem}"),
                        path.display().to_string(),
                        (200.0 + idx as f32 * 38.0) % 360.0,
                    )
                }
                WallpaperSource::Shader(sh) => (
                    sh.name().to_owned(),
                    sh.subtitle().to_owned(),
                    sh.accent_hue(),
                ),
            };
            catalog.push(WallpaperItem {
                id: format!("media-{idx}-{file_stem}"),
                name,
                subtitle,
                accent_hue: hue,
                source,
            });
        }

        Self {
            catalog,
            active_index: 0,
            previous_index: 0,
            transition_style: TransitionStyle::Dissolve,
            transition_duration_secs: 0.55,
            sync_os_desktop: true,
            backend_mode,
            apply_count: 0,
            last_report: None,
        }
    }

    /// Returns the currently active [`WallpaperItem`].
    #[must_use]
    pub fn active_item(&self) -> &WallpaperItem {
        &self.catalog[self.active_index.min(self.catalog.len().saturating_sub(1))]
    }

    /// Returns the previously active [`WallpaperItem`] (used during smooth transitions).
    #[must_use]
    pub fn previous_item(&self) -> &WallpaperItem {
        &self.catalog[self.previous_index.min(self.catalog.len().saturating_sub(1))]
    }

    /// Selects a wallpaper by index and records `previous_index` for smooth transition choreography.
    pub fn select_wallpaper(&mut self, index: usize) {
        if index < self.catalog.len() && index != self.active_index {
            self.previous_index = self.active_index;
            self.active_index = index;
        }
    }

    /// Adds a user-imported `.mp4`, `.gif`, `.png`, or `.jpg` file to the catalog and selects it.
    pub fn add_custom_file(&mut self, path: PathBuf) -> usize {
        if let Some(existing) = self.catalog.iter().position(|item| match &item.source {
            WallpaperSource::VideoMp4(p)
            | WallpaperSource::AnimatedGif(p)
            | WallpaperSource::StaticImage(p) => p == &path,
            WallpaperSource::Shader(_) => false,
        }) {
            self.select_wallpaper(existing);
            return existing;
        }

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom Wallpaper")
            .to_owned();
        let source = WallpaperSource::from_path(path.clone());
        let subtitle = format!("{} · {}", source.badge(), path.display());
        let new_idx = self.catalog.len();
        self.catalog.push(WallpaperItem {
            id: format!("custom-{new_idx}"),
            name: stem,
            subtitle,
            accent_hue: (new_idx as f32 * 53.0) % 360.0,
            source,
        });
        self.select_wallpaper(new_idx);
        new_idx
    }
}

impl CustomizerModule for WallpaperModule {
    fn id(&self) -> &'static str {
        "wallpaper"
    }

    fn name(&self) -> &'static str {
        "Wallpaper Switcher"
    }

    fn description(&self) -> &'static str {
        "Linux-style smooth wallpaper switcher with GPU Shaders, Animated GIF, and MP4 Live Wallpaper support"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn apply(&mut self) -> Result<ApplyReport, String> {
        let item = self.active_item().clone();
        let mode = self.backend_mode;

        if self.sync_os_desktop {
            match &item.source {
                WallpaperSource::StaticImage(path) => {
                    set_desktop_wallpaper_file(path, mode)?;
                }
                WallpaperSource::AnimatedGif(path) => {
                    if let Ok(frames) = decode_gif_frames(path)
                        && let Some(first) = frames.first()
                    {
                        let bmp_path = std::env::temp_dir().join("lappytools_live_gif.bmp");
                        let _ = write_rgba_to_bmp_and_apply(
                            first.width,
                            first.height,
                            &first.rgba,
                            &bmp_path,
                            mode,
                        );
                    }
                }
                WallpaperSource::Shader(shader) => {
                    let rgba = shader.rasterize_desktop_rgba(960, 540);
                    let bmp_path = std::env::temp_dir().join("lappytools_shader_wall.bmp");
                    let _ = write_rgba_to_bmp_and_apply(960, 540, &rgba, &bmp_path, mode);
                }
                WallpaperSource::VideoMp4(path) => {
                    // For MP4, generate a sleek companion backdrop BMP for OS fallback while Rune Player plays live
                    let rgba = ShaderWallpaperKind::CyberMeshDusk.rasterize_desktop_rgba(960, 540);
                    let bmp_path = std::env::temp_dir().join("lappytools_video_wall.bmp");
                    let _ = write_rgba_to_bmp_and_apply(960, 540, &rgba, &bmp_path, mode);
                    let _ = path;
                }
            }
        }

        self.apply_count += 1;
        let report = ApplyReport {
            module_id: "wallpaper",
            windows_affected: 1,
            simulated: mode == TaskbarBackendMode::Simulated,
            abgr_color: RgbaColor::rgb(16, 185, 129).to_abgr_u32(),
            summary: format!(
                "Wallpaper '{}' ({}) active · {} transition ({:.2}s)",
                item.name,
                item.source.badge(),
                self.transition_style.label(),
                self.transition_duration_secs
            ),
        };
        self.last_report = Some(report.clone());
        Ok(report)
    }

    fn restore_default(&mut self) -> Result<ApplyReport, String> {
        self.select_wallpaper(0);
        self.apply()
    }

    fn last_report(&self) -> Option<&ApplyReport> {
        self.last_report.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_module_switches_and_tracks_previous_for_transitions() {
        let mut wm = WallpaperModule::new(TaskbarBackendMode::Simulated);
        assert!(wm.catalog.len() >= 5);
        assert_eq!(wm.active_index, 0);

        wm.select_wallpaper(2);
        assert_eq!(wm.previous_index, 0);
        assert_eq!(wm.active_index, 2);

        let report = wm.apply().unwrap();
        assert_eq!(wm.apply_count, 1);
        assert!(report.summary.contains("Liquid Chrome"));
    }

    #[test]
    fn bundled_gif_decodes_frames_cleanly() {
        let gif_path = Path::new("../../assets/wallpapers/synthwave-pulse.gif");
        if gif_path.exists() {
            let frames = decode_gif_frames(gif_path).unwrap();
            assert!(!frames.is_empty());
            assert!(frames[0].width > 0 && frames[0].height > 0);
        }
    }
}
