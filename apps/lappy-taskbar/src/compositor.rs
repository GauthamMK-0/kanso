//! GPU Compositor integrating `rune-fx` (`FxRenderer`) for optical **Liquid Glass** (`Fx::lens`)
//! on the Start Menu, Taskbar, and Overlay Bar, plus 120 Hz procedural shader wallpapers.

use lappy_wallpaper::ShaderWallpaperKind;
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, Instance, KIND_EFFECT};
use rune_fx::{
    AuroraParams, FireParams, FlutedGlassParams, Fx, FxFrame, FxLayer, FxOptions, FxRenderer,
    FxSlot, LensParams, LiquidMetalParams, MeshGradientParams, Shape, rgb,
};

use crate::state::AppState;

/// Effect slot marks used by `El::effect(mark)`.
pub const MARK_WALLPAPER_AURORA: u32 = 10;
pub const MARK_WALLPAPER_MESH: u32 = 11;
pub const MARK_WALLPAPER_CHROME: u32 = 12;
pub const MARK_WALLPAPER_PRISM: u32 = 13;
pub const MARK_WALLPAPER_PLASMA: u32 = 14;

pub const MARK_LIQUID_GLASS_TASKBAR: u32 = 20;
pub const MARK_LIQUID_GLASS_START_MENU: u32 = 21;
pub const MARK_LIQUID_GLASS_OVERLAY: u32 = 22;

#[must_use]
pub const fn mark_for_shader_wallpaper(kind: ShaderWallpaperKind) -> u32 {
    match kind {
        ShaderWallpaperKind::AuroraBorealis => MARK_WALLPAPER_AURORA,
        ShaderWallpaperKind::CyberMeshDusk => MARK_WALLPAPER_MESH,
        ShaderWallpaperKind::LiquidChrome => MARK_WALLPAPER_CHROME,
        ShaderWallpaperKind::FlutedPrism => MARK_WALLPAPER_PRISM,
        ShaderWallpaperKind::SolarPlasma => MARK_WALLPAPER_PLASMA,
    }
}

/// Custom Rune compositor driving `rune-fx` shaders and Liquid Glass refraction slots.
#[derive(Default)]
pub struct LappyCompositor {
    device_key: Option<DeviceKey>,
    fx: Option<FxRenderer>,
    animating: bool,
}

impl LappyCompositor {
    fn build_effect_for_mark(mark: u32, state: &AppState) -> Fx {
        let cfg = &state.taskbar.config;
        let glass = &cfg.glass;
        let accent_hex = cfg.accent().highlight.to_rgb_hex_u32();

        match mark {
            MARK_WALLPAPER_AURORA => Fx::aurora(AuroraParams {
                a: rgb(0x10b981),
                b: rgb(0x06b6d4),
                c: rgb(0x8b5cf6),
                scale: 110.0,
                speed: 0.28,
                intensity: 0.72,
                feather: 24.0,
            }),
            MARK_WALLPAPER_MESH => Fx::fill(MeshGradientParams::dusk()),
            MARK_WALLPAPER_CHROME => Fx::fill(LiquidMetalParams::chrome()),
            MARK_WALLPAPER_PRISM => Fx::fill(FlutedGlassParams {
                rib: 11.0,
                frost: 0.35,
                ..FlutedGlassParams::reeded()
            }),
            MARK_WALLPAPER_PLASMA => Fx::fire(FireParams::plasma()),
            MARK_LIQUID_GLASS_TASKBAR
            | MARK_LIQUID_GLASS_START_MENU
            | MARK_LIQUID_GLASS_OVERLAY => Fx::lens(LensParams {
                bevel: glass.bevel_pt,
                depth: glass.depth_pt,
                dispersion: glass.dispersion,
                magnification: glass.magnification,
                presence: 1.0,
                frost: glass.frost,
                shadow: 0.35,
                rim: glass.rim_intensity,
                light_angle: -2.09,
                tint: rgb(accent_hex),
                tint_amount: (cfg.tint_opacity * 0.42).clamp(0.0, 0.65),
                second: None,
                union_k: 22.0,
                morph: 0.0,
            }),
            _ => Fx::fill(MeshGradientParams::dusk()),
        }
    }
}

impl Compositor<AppState> for LappyCompositor {
    fn animating(&self) -> bool {
        self.animating
    }

    fn render(&mut self, f: &mut Frame<'_, AppState>) {
        let key = f.device_key();
        let (device, queue, size) = (f.device, f.queue, f.size);
        if self.device_key != Some(key) {
            self.fx = None;
            self.device_key = Some(key);
        }

        let t = f.rt.t as f32;
        let state = &f.rt.state;
        let marks = &f.rt.marks;

        let slots: Vec<(u32, Instance, u32)> = f
            .rt
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.params[1] == KIND_EFFECT)
            .map(|(n, i)| (n as u32, *i, marks.get(n).copied().unwrap_or(1)))
            .collect();

        let mut any_anim = false;
        let layers: Vec<FxLayer> = slots
            .iter()
            .map(|(_, i, m)| {
                let k = i.params[3].max(0.001);
                let [x, y, w, h] = i.rect.map(|v| v / k);
                let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                let layer = Self::build_effect_for_mark(*m, state)
                    .on(Shape::rounded(x, y, w, h, r))
                    .at(t);
                // Keep animating only when a time-varying wallpaper shader is on stage, so resting glass sleeps at 0% GPU.
                if matches!(
                    *m,
                    MARK_WALLPAPER_AURORA
                        | MARK_WALLPAPER_MESH
                        | MARK_WALLPAPER_CHROME
                        | MARK_WALLPAPER_PLASMA
                ) {
                    any_anim |= layer.is_animating();
                }
                layer
            })
            .collect();
        self.animating = any_anim;

        let fx = self
            .fx
            .get_or_insert_with(|| FxRenderer::new(device, f.format, FxOptions::default()));
        fx.set_srgb_blend(f.srgb_blend());
        fx.add_format(device, wgpu::TextureFormat::Rgba16Float);

        let placements: Vec<FxSlot> = slots
            .iter()
            .map(|(_, i, _)| FxSlot::default().scale(i.params[3]).clip(i.clip, i.fade))
            .collect();

        fx.prepare_with_slots(
            device,
            queue,
            &FxFrame {
                viewport: [size.0, size.1],
                scale: 1.0,
                layers: &layers,
                backdrop: None,
                sources: &[],
            },
            &placements,
        );

        let clear = f.rt.clear_color();
        f.ui.prepare(
            device,
            queue,
            &mut f.rt.text.atlas,
            &f.rt.instances,
            size,
        );

        f.ui.draw_with_backdrop(
            f.encoder,
            f.target,
            clear,
            &mut |phase, site: &EffectSite<'_>| match phase {
                EffectPhase::Backdrop(enc) => {
                    if let (Some(bd), Some(k)) = (
                        site.backdrop,
                        slots.iter().position(|(at, _, _)| *at == site.index),
                    ) {
                        fx.blur_backdrop(device, queue, enc, bd, k);
                    }
                }
                EffectPhase::Draw(pass) => {
                    if let Some(k) = slots.iter().position(|(at, _, _)| *at == site.index) {
                        fx.draw_layer_in(pass, site.format, site.origin, k);
                    }
                }
            },
        );
    }
}
