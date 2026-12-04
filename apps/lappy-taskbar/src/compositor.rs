//! GPU Compositors driving `rune-fx` optical **Liquid Glass** & **Frozen Glass** (`Fx::lens`)
//! across both the live desktop Replacement Taskbar (`BarGlassCompositor`) and the Settings
//! window preview (`SettingsGlassCompositor`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lappy_taskbar::ReplacementTaskbarConfig;
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, Instance, KIND_EFFECT};
use rune_fx::{Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, LensParams, Shape, rgb};

use crate::state::{BarOverlayState, SettingsState};

/// Effect slot marks placed with `El::effect(mark).effect_backdrop(true)`.
pub const MARK_GLASS_ISLAND: u32 = 100;
pub const MARK_GLASS_TOOLTIP: u32 = 101;

/// Shared captured live desktop strip behind the taskbar overlay (`Bgra8Unorm`, straight BGRA).
#[derive(Clone, Debug)]
pub struct SharedBackdrop {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Default for SharedBackdrop {
    fn default() -> Self {
        let w = 256;
        let h = 48;
        Self {
            generation: 0,
            width: w,
            height: h,
            bgra: synthesize_ambient_backdrop_bgra(w, h, true, 205.0),
        }
    }
}

/// Generates a rich multi-tone ambient fallback strip in native `BGRA8` byte order so glass
/// refraction & frost look luminous before the first live desktop capture arrives.
#[must_use]
pub fn synthesize_ambient_backdrop_bgra(
    width: u32,
    height: u32,
    dark: bool,
    accent_hue: f32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    let hue_shift = (accent_hue / 360.0) * std::f32::consts::TAU;
    for y in 0..height {
        let ny = y as f32 / height.max(1) as f32;
        for x in 0..width {
            let nx = x as f32 / width.max(1) as f32;
            let wave_a = (nx * 5.2 + hue_shift).sin() * 0.5 + 0.5;
            let wave_b = (nx * 9.5 + ny * 2.4 - hue_shift * 0.7).cos() * 0.5 + 0.5;
            let (r, g, b) = if dark {
                (
                    (22.0 + wave_a * 42.0 + wave_b * 28.0) as u8,
                    (36.0 + wave_a * 72.0 + (1.0 - ny) * 26.0) as u8,
                    (64.0 + wave_b * 96.0 + wave_a * 42.0) as u8,
                )
            } else {
                (
                    (172.0 + wave_a * 52.0) as u8,
                    (198.0 + wave_b * 44.0) as u8,
                    (228.0 + (1.0 - ny) * 24.0) as u8,
                )
            };
            out.extend_from_slice(&[b, g, r, 255]);
        }
    }
    out
}

fn build_lens_fx(cfg: &ReplacementTaskbarConfig, is_tooltip: bool) -> Fx {
    let gp = cfg.resolved_glass_params();
    let tint_hex = cfg.theme.palette().glass_tint.to_rgb_hex_u32();
    let scale = if is_tooltip { 0.65 } else { 1.0 };

    Fx::lens(LensParams {
        bevel: (gp.bevel_pt * scale).clamp(4.0, 18.0),
        depth: (gp.depth_pt * scale).clamp(2.0, 18.0),
        dispersion: gp.dispersion * scale,
        magnification: gp.magnification,
        presence: 1.0,
        frost: gp.frost,
        shadow: 0.0,
        rim: gp.rim,
        light_angle: -2.09,
        tint: rgb(tint_hex),
        tint_amount: gp.tint_amount,
        second: None,
        union_k: 20.0,
        morph: 0.0,
    })
}

/// GPU compositor for the live Windows 11 desktop Replacement Taskbar overlay (`BarOverlayState`).
/// Feeds captured desktop pixels beneath the bar into `rune_fx::FxRenderer` so real desktop icons,
/// wallpaper, and windows refract & frost smoothly behind every glass island.
pub struct BarGlassCompositor {
    device_key: Option<DeviceKey>,
    fx: Option<FxRenderer>,
    desktop_tex: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    uploaded_gen: u64,
    shared_backdrop: Arc<Mutex<SharedBackdrop>>,
    backdrop_animating: Arc<AtomicBool>,
}

impl BarGlassCompositor {
    #[must_use]
    pub fn new(shared_backdrop: Arc<Mutex<SharedBackdrop>>, backdrop_animating: Arc<AtomicBool>) -> Self {
        Self {
            device_key: None,
            fx: None,
            desktop_tex: None,
            uploaded_gen: u64::MAX,
            shared_backdrop,
            backdrop_animating,
        }
    }

    fn ensure_desktop_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> &wgpu::TextureView {
        if let Ok(guard) = self.shared_backdrop.lock() {
            let bd_gen = guard.generation;
            let w = guard.width.max(1);
            let h = guard.height.max(1);

            let dims_match = self
                .desktop_tex
                .as_ref()
                .is_some_and(|(tw, th, _, _)| *tw == w && *th == h);

            if dims_match && self.uploaded_gen == bd_gen {
                drop(guard);
                return &self.desktop_tex.as_ref().expect("desktop_tex initialized").3;
            }

            if !dims_match {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("lappy desktop backdrop"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                self.desktop_tex = Some((w, h, tex, view));
                self.uploaded_gen = u64::MAX;
            }

            if self.uploaded_gen != bd_gen
                && let Some((tw, th, ref tex, _)) = self.desktop_tex
                && guard.bgra.len() >= (tw * th * 4) as usize
            {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &guard.bgra[..(tw * th * 4) as usize],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * tw),
                        rows_per_image: Some(th),
                    },
                    wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                );
                self.uploaded_gen = bd_gen;
            }
            return &self.desktop_tex.as_ref().expect("desktop_tex initialized").3;
        }

        // Poisoned-lock fallback (only hit on panic during mutex hold).
        if self.desktop_tex.is_none() {
            let (w, h) = (256u32, 48u32);
            let bgra = synthesize_ambient_backdrop_bgra(w, h, true, 205.0);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("lappy desktop backdrop fallback"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bgra,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.desktop_tex = Some((w, h, tex, view));
        }

        &self.desktop_tex.as_ref().expect("desktop_tex initialized").3
    }
}

impl Compositor<BarOverlayState> for BarGlassCompositor {
    fn animating(&self) -> bool {
        self.backdrop_animating.load(Ordering::Relaxed)
    }

    fn render(&mut self, f: &mut Frame<'_, BarOverlayState>) {
        let key = f.device_key();
        let (device, queue, size) = (f.device, f.queue, f.size);
        if self.device_key != Some(key) {
            self.fx = None;
            self.desktop_tex = None;
            self.uploaded_gen = u64::MAX;
            self.device_key = Some(key);
        }

        let t = f.rt.t as f32;
        let cfg = f.rt.state.config.clone();
        let marks = &f.rt.marks;

        let max_y_px = size.1 as f32;
        let slots: Vec<(u32, Instance, u32)> = f
            .rt
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.params[1] == KIND_EFFECT
                    && i.rect[2] > 0.0
                    && i.rect[3] > 0.0
                    && i.rect[1] < max_y_px
                    && i.rect[1] + i.rect[3] > 0.0
            })
            .map(|(n, i)| (n as u32, *i, marks.get(n).copied().unwrap_or(1)))
            .collect();

        if slots.is_empty() {
            let clear = f.rt.clear_color();
            f.ui.prepare(
                device,
                queue,
                &mut f.rt.text.atlas,
                &f.rt.instances,
                size,
            );
            f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |_, _| {});
            return;
        }

        let layers: Vec<FxLayer> = slots
            .iter()
            .map(|(_, i, m)| {
                let k = i.params[3].max(0.001);
                let [x, y, w, h] = i.rect.map(|v| v / k);
                let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                let fx = build_lens_fx(&cfg, *m == MARK_GLASS_TOOLTIP);
                fx.on(Shape::rounded(x, y, w, h, r)).at(t)
            })
            .collect();

        let placements: Vec<FxSlot> = slots
            .iter()
            .map(|(_, i, _)| {
                FxSlot::default()
                    .scale(i.params[3])
                    .clip(i.clip, i.fade)
                    .backdrop_srgb(true)
            })
            .collect();

        let desktop_view = self.ensure_desktop_texture(device, queue).clone();
        let fx = self
            .fx
            .get_or_insert_with(|| FxRenderer::new(device, f.format, FxOptions::default()));
        fx.set_srgb_blend(f.srgb_blend());
        fx.add_format(device, wgpu::TextureFormat::Rgba16Float);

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
                    if let Some(k) = slots.iter().position(|(at, _, _)| *at == site.index) {
                        fx.blur_backdrop(device, queue, enc, &desktop_view, k);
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

/// GPU compositor for the Settings window live desktop preview (`SettingsState`).
#[derive(Default)]
pub struct SettingsGlassCompositor {
    device_key: Option<DeviceKey>,
    fx: Option<FxRenderer>,
}

impl Compositor<SettingsState> for SettingsGlassCompositor {
    fn animating(&self) -> bool {
        false
    }

    fn render(&mut self, f: &mut Frame<'_, SettingsState>) {
        let key = f.device_key();
        let (device, queue, size) = (f.device, f.queue, f.size);
        if self.device_key != Some(key) {
            self.fx = None;
            self.device_key = Some(key);
        }

        let t = f.rt.t as f32;
        let cfg = &f.rt.state.config;
        let marks = &f.rt.marks;

        let max_y_px = size.1 as f32;
        let slots: Vec<(u32, Instance, u32)> = f
            .rt
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.params[1] == KIND_EFFECT
                    && i.rect[2] > 0.0
                    && i.rect[3] > 0.0
                    && i.rect[1] < max_y_px
                    && i.rect[1] + i.rect[3] > 0.0
            })
            .map(|(n, i)| (n as u32, *i, marks.get(n).copied().unwrap_or(1)))
            .collect();

        let layers: Vec<FxLayer> = slots
            .iter()
            .map(|(_, i, m)| {
                let k = i.params[3].max(0.001);
                let [x, y, w, h] = i.rect.map(|v| v / k);
                let r = i.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                let fx = build_lens_fx(cfg, *m == MARK_GLASS_TOOLTIP);
                fx.on(Shape::rounded(x, y, w, h, r)).at(t)
            })
            .collect();

        let placements: Vec<FxSlot> = slots
            .iter()
            .map(|(_, i, _)| FxSlot::default().scale(i.params[3]).clip(i.clip, i.fade))
            .collect();

        let fx = self
            .fx
            .get_or_insert_with(|| FxRenderer::new(device, f.format, FxOptions::default()));
        fx.set_srgb_blend(f.srgb_blend());
        fx.add_format(device, wgpu::TextureFormat::Rgba16Float);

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
