//! Hybrid Windows Taskbar & Start Menu Customizer module for **LappyTools**.
//!
//! Combines native Win32/DWM taskbar and Start Menu styling (`Shell_TrayWnd`,
//! `Shell_SecondaryTrayWnd`, `Windows.UI.Core.CoreWindow`) with **Liquid Glass**
//! (`rune_fx::LensParams`) and Rune GPU overlay bar configuration.

use lappy_core::{
    ACCENT_PALETTE, ApplyReport, CustomizerModule, LiquidGlassConfig, RgbaColor, ThemeAccent,
    accent_by_index,
};
use lappy_win32::{
    AccentState, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE, DwmCornerPreference, TaskbarBackendMode,
    Win32TaskbarSpec, apply_taskbar_spec,
};

/// Composition backdrop mode for the Windows Taskbar, Start Menu, and Rune surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropKind {
    /// Stock Windows Explorer taskbar (`ACCENT_DISABLED`).
    Native,
    /// Full transparent taskbar (`ACCENT_ENABLE_TRANSPARENTGRADIENT`).
    Clear,
    /// Classic DWM Aero Gaussian blur (`ACCENT_ENABLE_BLURBEHIND`).
    Blur,
    /// Frosted Acrylic blur with noise & tint (`ACCENT_ENABLE_ACRYLICBLURBEHIND`).
    Acrylic,
    /// Optical **Liquid Glass** (superellipse bevel refraction, chromatic dispersion & frosted pyramid blur).
    #[default]
    LiquidGlass,
    /// Opaque solid fill (`ACCENT_ENABLE_GRADIENT`).
    Solid,
}

impl BackdropKind {
    /// Ordered list of all backdrop modes for segmented UI controls.
    pub const ALL: [Self; 6] = [
        Self::Native,
        Self::Clear,
        Self::Blur,
        Self::Acrylic,
        Self::LiquidGlass,
        Self::Solid,
    ];

    /// Short UI label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Native => "Native",
            Self::Clear => "Clear",
            Self::Blur => "Blur",
            Self::Acrylic => "Acrylic",
            Self::LiquidGlass => "Liquid Glass",
            Self::Solid => "Solid",
        }
    }

    /// Descriptive subtitle shown in the Studio inspector.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Native => "Stock Windows DWM backdrop",
            Self::Clear => "Crystal-clear transparent surface",
            Self::Blur => "DWM Aero Gaussian glass blur",
            Self::Acrylic => "Frosted Acrylic blur with tint",
            Self::LiquidGlass => "Optical bevel refraction, dispersion & frost",
            Self::Solid => "Opaque high-contrast surface",
        }
    }

    /// Maps to the underlying Win32 `ACCENT_STATE`.
    #[must_use]
    pub const fn to_accent_state(self) -> AccentState {
        match self {
            Self::Native => AccentState::Disabled,
            Self::Clear => AccentState::EnableTransparentGradient,
            Self::Blur => AccentState::EnableBlurBehind,
            Self::Acrylic | Self::LiquidGlass => AccentState::EnableAcrylicBlurBehind,
            Self::Solid => AccentState::EnableGradient,
        }
    }

    /// Effective Gaussian blur sigma (in points) for Rune's `El::backdrop_blur` preview & overlay.
    #[must_use]
    pub fn effective_blur_sigma(self, configured_sigma: f32) -> f32 {
        match self {
            Self::Native => 6.0,
            Self::Clear | Self::Solid => 0.0,
            Self::Blur => configured_sigma.clamp(2.0, 24.0),
            Self::Acrylic | Self::LiquidGlass => configured_sigma.clamp(4.0, 32.0),
        }
    }
}

/// Hybrid Rune GPU overlay bar mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayBarMode {
    /// Only style the native Windows taskbar; no secondary Rune overlay bar.
    #[default]
    Off,
    /// Floating frosted status pill anchored to the top display edge.
    TopPill,
    /// Custom Rune dock bar anchored to the bottom edge.
    BottomDock,
    /// Compact corner telemetry HUD (workspace + clock + media).
    CompactHud,
}

impl OverlayBarMode {
    pub const ALL: [Self; 4] = [
        Self::Off,
        Self::TopPill,
        Self::BottomDock,
        Self::CompactHud,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::TopPill => "Top Pill",
            Self::BottomDock => "Dock Bar",
            Self::CompactHud => "Corner HUD",
        }
    }
}

/// Complete declarative state for the Taskbar & Start Menu Customizer.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarConfig {
    pub backdrop: BackdropKind,
    pub accent_index: usize,
    /// Tint opacity in `0.0..=1.0`.
    pub tint_opacity: f32,
    /// Gaussian blur sigma in `0.0..=32.0` points.
    pub blur_sigma: f32,
    /// Corner radius in `0.0..=24.0` points.
    pub corner_radius: f32,
    /// Floating margin around the bar in `0.0..=16.0` points.
    pub floating_margin: f32,
    /// Whether to paint the specular top border / DWM border highlight.
    pub show_border: bool,
    /// Whether to also style secondary monitor taskbars (`Shell_SecondaryTrayWnd`).
    pub secondary_monitors: bool,
    /// Hybrid Rune GPU overlay bar mode.
    pub overlay_mode: OverlayBarMode,
    /// Whether changes in the Studio automatically apply to the live Windows taskbar.
    pub auto_apply: bool,
    /// Optical Liquid Glass parameters for Start Menu and Taskbar.
    pub glass: LiquidGlassConfig,
}

impl Default for TaskbarConfig {
    fn default() -> Self {
        Self::preset_liquid_glass()
    }
}

impl TaskbarConfig {
    /// Flagship **Liquid Glass** preset (optical bevel refraction + Start Menu Liquid Glass).
    #[must_use]
    pub const fn preset_liquid_glass() -> Self {
        Self {
            backdrop: BackdropKind::LiquidGlass,
            accent_index: 1, // Cyber Cyan
            tint_opacity: 0.36,
            blur_sigma: 18.0,
            corner_radius: 16.0,
            floating_margin: 6.0,
            show_border: true,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig::preset_vision_regular(),
        }
    }

    /// **Acrylic Cyber** preset.
    #[must_use]
    pub const fn preset_acrylic_cyber() -> Self {
        Self {
            backdrop: BackdropKind::Acrylic,
            accent_index: 1,
            tint_opacity: 0.58,
            blur_sigma: 16.0,
            corner_radius: 14.0,
            floating_margin: 6.0,
            show_border: true,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig {
                enabled: false,
                ..LiquidGlassConfig::preset_vision_regular()
            },
        }
    }

    /// **Crystal Clear** preset (invisible background, floating icons).
    #[must_use]
    pub const fn preset_crystal_clear() -> Self {
        Self {
            backdrop: BackdropKind::Clear,
            accent_index: 0,
            tint_opacity: 0.06,
            blur_sigma: 0.0,
            corner_radius: 0.0,
            floating_margin: 0.0,
            show_border: false,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig {
                enabled: false,
                show_start_menu_on_stage: false,
                ..LiquidGlassConfig::preset_vision_regular()
            },
        }
    }

    /// **Crystal Prism Lens** preset (unfrosted high-dispersion Liquid Glass).
    #[must_use]
    pub const fn preset_crystal_prism() -> Self {
        Self {
            backdrop: BackdropKind::LiquidGlass,
            accent_index: 2, // Royal Blue
            tint_opacity: 0.24,
            blur_sigma: 8.0,
            corner_radius: 18.0,
            floating_margin: 8.0,
            show_border: true,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig::preset_crystal_lens(),
        }
    }

    /// **Emerald Float** preset (deep frosted emerald dock with generous margins).
    #[must_use]
    pub const fn preset_emerald_float() -> Self {
        Self {
            backdrop: BackdropKind::LiquidGlass,
            accent_index: 3, // Emerald Glass
            tint_opacity: 0.52,
            blur_sigma: 20.0,
            corner_radius: 18.0,
            floating_margin: 10.0,
            show_border: true,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig::preset_vision_regular(),
        }
    }

    /// **Windows Default** preset (restores stock Windows Explorer taskbar).
    #[must_use]
    pub const fn preset_windows_native() -> Self {
        Self {
            backdrop: BackdropKind::Native,
            accent_index: 0,
            tint_opacity: 0.75,
            blur_sigma: 6.0,
            corner_radius: 0.0,
            floating_margin: 0.0,
            show_border: true,
            secondary_monitors: true,
            overlay_mode: OverlayBarMode::Off,
            auto_apply: true,
            glass: LiquidGlassConfig {
                enabled: false,
                style_start_menu: false,
                show_start_menu_on_stage: false,
                ..LiquidGlassConfig::preset_vision_regular()
            },
        }
    }

    /// Returns the active [`ThemeAccent`].
    #[must_use]
    pub const fn accent(&self) -> ThemeAccent {
        accent_by_index(self.accent_index)
    }

    /// Computes the RGBA tint color with the current `tint_opacity` applied.
    #[must_use]
    pub fn resolved_tint_rgba(&self) -> RgbaColor {
        let base = self.accent().tint;
        match self.backdrop {
            BackdropKind::Native => base.with_alpha(0.75),
            BackdropKind::Solid => base.with_alpha(1.0),
            BackdropKind::Clear
            | BackdropKind::Blur
            | BackdropKind::Acrylic
            | BackdropKind::LiquidGlass => base.with_alpha(self.tint_opacity),
        }
    }

    /// Converts this high-level configuration into a low-level [`Win32TaskbarSpec`].
    #[must_use]
    pub fn to_win32_spec(&self) -> Win32TaskbarSpec {
        let tint = self.resolved_tint_rgba();
        let border_colorref = if self.backdrop == BackdropKind::Native {
            DWMWA_COLOR_DEFAULT
        } else if self.show_border {
            self.accent().highlight.to_colorref()
        } else {
            DWMWA_COLOR_NONE
        };

        let corner_preference = if self.backdrop == BackdropKind::Native {
            DwmCornerPreference::Default
        } else {
            DwmCornerPreference::from_radius_pt(self.corner_radius)
        };

        let is_liquid = self.backdrop == BackdropKind::LiquidGlass || self.glass.enabled;
        let accent_state = if is_liquid && self.glass.frost < 0.35 {
            AccentState::EnableBlurBehind
        } else {
            self.backdrop.to_accent_state()
        };

        let xaml_mode = match self.backdrop {
            BackdropKind::Native => 0,
            BackdropKind::Clear => 1,
            BackdropKind::Blur => 2,
            BackdropKind::Acrylic => 3,
            BackdropKind::LiquidGlass => 4,
            BackdropKind::Solid => 5,
        };

        Win32TaskbarSpec {
            accent_state,
            tint,
            highlight: self.accent().highlight,
            frost_pct: (self.glass.frost * 100.0).round().clamp(0.0, 100.0) as u32,
            xaml_mode,
            show_border: self.show_border,
            corner_preference,
            corner_radius_pt: self.corner_radius,
            floating_margin_pt: self.floating_margin,
            border_colorref,
            include_secondary_monitors: self.secondary_monitors,
            style_start_menu: self.glass.style_start_menu,
            liquid_glass_mode: is_liquid,
        }
    }
}

/// Named preset descriptor for the Studio preset gallery.
#[derive(Clone, Copy, Debug)]
pub struct TaskbarPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub tag: &'static str,
    pub build: fn() -> TaskbarConfig,
}

/// The 6 built-in Taskbar & Start Menu Customizer presets.
pub const PRESETS: [TaskbarPreset; 6] = [
    TaskbarPreset {
        id: "liquid-glass",
        name: "Liquid Glass",
        tag: "Refractive lens + Start Menu",
        build: TaskbarConfig::preset_liquid_glass,
    },
    TaskbarPreset {
        id: "crystal-clear",
        name: "Crystal Clear",
        tag: "Zero-tint transparent",
        build: TaskbarConfig::preset_crystal_clear,
    },
    TaskbarPreset {
        id: "crystal-prism",
        name: "Crystal Prism",
        tag: "High-dispersion clear glass",
        build: TaskbarConfig::preset_crystal_prism,
    },
    TaskbarPreset {
        id: "emerald-dock",
        name: "Emerald Float",
        tag: "Rounded 18pt glass dock",
        build: TaskbarConfig::preset_emerald_float,
    },
    TaskbarPreset {
        id: "acrylic-cyber",
        name: "Acrylic Cyber",
        tag: "Frosted 14pt native bar",
        build: TaskbarConfig::preset_acrylic_cyber,
    },
    TaskbarPreset {
        id: "windows-native",
        name: "Windows Default",
        tag: "Stock Explorer DWM",
        build: TaskbarConfig::preset_windows_native,
    },
];

/// Stateful Taskbar & Start Menu Customizer module implementing [`CustomizerModule`].
pub struct TaskbarModule {
    pub config: TaskbarConfig,
    pub active_preset_id: Option<&'static str>,
    pub backend_mode: TaskbarBackendMode,
    pub apply_count: usize,
    last_report: Option<ApplyReport>,
}

impl Default for TaskbarModule {
    fn default() -> Self {
        Self::new(TaskbarBackendMode::Simulated)
    }
}

impl TaskbarModule {
    /// Creates a new [`TaskbarModule`] with the specified backend mode.
    #[must_use]
    pub fn new(backend_mode: TaskbarBackendMode) -> Self {
        Self {
            config: TaskbarConfig::default(),
            active_preset_id: Some(PRESETS[0].id),
            backend_mode,
            apply_count: 0,
            last_report: None,
        }
    }

    /// Selects one of the built-in presets by index (`0..PRESETS.len()`).
    pub fn select_preset(&mut self, index: usize) {
        if let Some(preset) = PRESETS.get(index) {
            let preserve_auto = self.config.auto_apply;
            self.config = (preset.build)();
            self.config.auto_apply = preserve_auto;
            self.config.glass.enabled = self.config.backdrop == BackdropKind::LiquidGlass;
            self.active_preset_id = Some(preset.id);
            if self.backend_mode == TaskbarBackendMode::Simulated {
                let spec = self.config.to_win32_spec();
                self.last_report = apply_taskbar_spec(&spec, TaskbarBackendMode::Simulated).ok();
            }
        }
    }

    /// Re-evaluates whether `active_preset_id` still matches; call when individual sliders change.
    pub fn mark_custom_edit(&mut self) {
        self.active_preset_id = None;
    }

    /// Returns the palette slice of all 6 curated accents.
    #[must_use]
    pub const fn accents() -> &'static [ThemeAccent; 6] {
        &ACCENT_PALETTE
    }
}

impl CustomizerModule for TaskbarModule {
    fn id(&self) -> &'static str {
        "taskbar"
    }

    fn name(&self) -> &'static str {
        "Taskbar & Start Menu"
    }

    fn description(&self) -> &'static str {
        "Liquid Glass optical refraction + Win32/DWM Taskbar & Start Menu customizer"
    }

    fn is_enabled(&self) -> bool {
        self.config.backdrop != BackdropKind::Native
            || self.config.overlay_mode != OverlayBarMode::Off
    }

    fn apply(&mut self) -> Result<ApplyReport, String> {
        let spec = self.config.to_win32_spec();
        let report = apply_taskbar_spec(&spec, self.backend_mode)?;
        self.apply_count += 1;
        self.last_report = Some(report.clone());
        Ok(report)
    }

    fn restore_default(&mut self) -> Result<ApplyReport, String> {
        self.select_preset(5); // Windows Default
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
    fn presets_produce_expected_win32_specs() {
        let mut module = TaskbarModule::new(TaskbarBackendMode::Simulated);
        assert_eq!(module.config.backdrop, BackdropKind::LiquidGlass);
        assert!(module.config.glass.enabled);

        let report = module.apply().unwrap();
        assert_eq!(module.apply_count, 1);
        assert!(report.simulated);

        // Switch to Crystal Clear preset
        module.select_preset(1);
        assert_eq!(module.config.backdrop, BackdropKind::Clear);
        let clear_spec = module.config.to_win32_spec();
        assert_eq!(
            clear_spec.accent_state,
            AccentState::EnableTransparentGradient
        );
        assert_eq!(clear_spec.border_colorref, DWMWA_COLOR_NONE);

        // Restore Windows Default
        let reset_report = module.restore_default().unwrap();
        assert_eq!(module.config.backdrop, BackdropKind::Native);
        assert_eq!(reset_report.abgr_color, 0);
    }
}
