//! **LappyTools — Taskbar Customizer Studio**
//!
//! Built with [Rune (`anomalyco/rune`)](https://github.com/anomalyco/rune).
//!
//! - Interactive window: `cargo run -p lappy-taskbar-app`
//! - Headless PNG snapshot: `cargo run -p lappy-taskbar-app -- --snap taskbar.png --scale 2`
//! - Headless scenes: `--scene acrylic | clear | blur | solid | light | overlay`
//! - Element tree JSON: `cargo run -p lappy-taskbar-app -- --tree`

use std::sync::{Arc, Mutex};
use lappy_core::{ACCENT_PALETTE, CustomizerModule};
use lappy_taskbar::{BackdropKind, OverlayBarMode, PRESETS, TaskbarConfig, TaskbarModule};
use lappy_win32::{
    SystemMetricsSnapshot, SystemTelemetrySampler, TaskbarBackendMode, Win32TaskbarSpec,
    apply_taskbar_spec,
};
use rune::tok::{self, Theme, motion, radius, space, type_};
use rune::{
    Align, App, AppSpec, Color, Cx, Drag, El, Live, LiveText, OverlayHandle, OverlaySpec, Phase,
    ScreenEdge, ScrollSpec, Spring, TextStyle, col, el, oklch, oklcha, row, text,
};

const METER_TRACK_W: f32 = 38.0;
const METER_TRACK_H: f32 = 4.0;

/// Shared `rune::LiveText` and `rune::Live` handles bound across both the Studio preview
/// and the live desktop `App::overlay` bar. Equal values never wake or rebuild views.
#[derive(Clone)]
struct LiveWidgets {
    active_window: LiveText,
    cpu_ram_short: LiveText,
    cpu_ram_detailed: LiveText,
    clock_hm: LiveText,
    clock_hms: LiveText,
    cpu_bar_rect: Live<[f32; 4]>,
    ram_bar_rect: Live<[f32; 4]>,
}

impl Default for LiveWidgets {
    fn default() -> Self {
        let snap = SystemMetricsSnapshot::deterministic_default();
        let cpu_w = (snap.cpu_usage_pct / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
        let ram_w = (snap.memory_load_pct as f32 / 100.0 * METER_TRACK_W).clamp(2.0, METER_TRACK_W);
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
    fn publish(&self, snap: &SystemMetricsSnapshot) {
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

#[derive(Clone, Default)]
struct OverlayState {
    config: TaskbarConfig,
    widgets: LiveWidgets,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StudioAppearance {
    #[default]
    Dark,
    Light,
    Auto,
}

struct AppState {
    appearance: StudioAppearance,
    module: TaskbarModule,
    widgets: LiveWidgets,
    overlay_handle: Option<OverlayHandle<OverlayState>>,
    shared_win32_spec: Arc<Mutex<Option<Win32TaskbarSpec>>>,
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
        let mut module = TaskbarModule::new(mode);
        // Populate initial telemetry readout using safe simulation so startup is side-effect free.
        let saved_mode = module.backend_mode;
        module.backend_mode = TaskbarBackendMode::Simulated;
        let _ = module.apply();
        module.backend_mode = saved_mode;

        Self {
            appearance: StudioAppearance::Dark,
            module,
            widgets: LiveWidgets::default(),
            overlay_handle: None,
            shared_win32_spec: Arc::new(Mutex::new(None)),
        }
    }
}

impl AppState {
    fn sync_overlay(&self) {
        let Some(ref handle) = self.overlay_handle else {
            return;
        };
        let cfg = self.module.config.clone();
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

    fn apply_all(&mut self) {
        let _ = self.module.apply();
        if let Ok(mut guard) = self.shared_win32_spec.lock() {
            *guard = Some(self.module.config.to_win32_spec());
        }
        self.sync_overlay();
    }

    fn reset_all(&mut self) {
        let _ = self.module.restore_default();
        if let Ok(mut guard) = self.shared_win32_spec.lock() {
            *guard = None;
        }
        self.sync_overlay();
    }

    fn trigger_apply_if_auto(&mut self) {
        if self.module.config.auto_apply {
            self.apply_all();
        }
    }
}

#[derive(Clone, Copy)]
struct Paint {
    t: Theme,
    dark: bool,
    accent: Color,
    hair: f32,
}

fn rgba_to_rune(c: lappy_core::RgbaColor) -> Color {
    let [r, g, b, a] = c.to_f32_array();
    Color { r, g, b, a }
}

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = match s.appearance {
        StudioAppearance::Auto => cx.system_dark(),
        StudioAppearance::Dark => true,
        StudioAppearance::Light => false,
    };
    let accent_meta = s.module.config.accent();
    let accent_color = oklch(
        if dark { 0.72 } else { 0.58 },
        0.16,
        accent_meta.oklch_hue,
    );
    let p = Paint {
        t: tok::theme(dark),
        dark,
        accent: accent_color,
        hair: 1.0 / cx.env().scale.max(1.0),
    };

    col()
        .key("window")
        .role("window")
        .w_full()
        .h_full()
        .fill(p.t.bg)
        .child(header_bar(s, p))
        .child(el().w_full().h(p.hair).fill(p.t.separator).a11y_hidden())
        .child(
            row()
                .key("workspace")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(20.0)
                .gap(20.0)
                .child(left_preview_column(s, p))
                .child(right_inspector_column(s, p)),
        )
}

fn header_bar(s: &AppState, p: Paint) -> El {
    let active_badge_color = if s.module.is_enabled() {
        p.accent
    } else {
        p.t.text_secondary
    };
    let status_text = if s.module.is_enabled() {
        format!(
            "Active · {} + {}",
            s.module.config.backdrop.label(),
            s.module.config.overlay_mode.label()
        )
    } else {
        "Stock Windows Default".to_owned()
    };

    row()
        .key("header")
        .w_full()
        .h(54.0)
        .px(20.0)
        .center_y()
        .justify_between()
        .child(
            row()
                .gap(space::S3)
                .center_y()
                .child(
                    el()
                        .size(28.0, 28.0)
                        .radius(8.0)
                        .fill(p.accent)
                        .center()
                        .child(
                            text("LT")
                                .font(TextStyle::new(12.0, 700.0))
                                .color(Color::WHITE)
                                .a11y_hidden(),
                        ),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text("LappyTools Studio")
                                .key("app-title")
                                .font(type_::TITLE)
                                .color(p.t.text),
                        )
                        .child(
                            text("Windows UI Customizer · Taskbar")
                                .font(TextStyle::new(11.0, 450.0))
                                .color(p.t.text_secondary),
                        ),
                )
                .child(
                    row()
                        .key("status-pill")
                        .px(10.0)
                        .py(4.0)
                        .radius(radius::SM)
                        .fill(active_badge_color.alpha(0.14))
                        .border(p.hair, active_badge_color.alpha(0.35))
                        .gap(6.0)
                        .center_y()
                        .child(
                            el()
                                .size(6.0, 6.0)
                                .radius(3.0)
                                .fill(active_badge_color)
                                .a11y_hidden(),
                        )
                        .child(
                            text(status_text)
                                .font(TextStyle::new(11.0, 600.0))
                                .color(p.t.text),
                        ),
                ),
        )
        .child(
            row()
                .gap(space::S3)
                .center_y()
                .child(appearance_segmented(p, s.appearance))
                .child(
                    el()
                        .key("btn-reset")
                        .role("button")
                        .label("Reset Default")
                        .focusable(true)
                        .px(12.0)
                        .h(30.0)
                        .radius(radius::MD)
                        .fill(p.t.card)
                        .border(p.hair, p.t.card_border)
                        .hover(p.t.hover)
                        .press(p.t.press)
                        .press_scale(0.97)
                        .center()
                        .on_press(|s: &mut AppState| {
                            s.reset_all();
                        })
                        .child(
                            text("Reset Default")
                                .font(type_::LABEL)
                                .color(p.t.text)
                                .a11y_hidden(),
                        ),
                )
                .child(
                    el()
                        .key("btn-apply")
                        .role("button")
                        .label("Apply to Taskbar")
                        .focusable(true)
                        .px(14.0)
                        .h(30.0)
                        .radius(radius::MD)
                        .fill(p.accent)
                        .hover(p.accent.alpha(0.88))
                        .press(p.accent.alpha(0.76))
                        .press_scale(0.97)
                        .center()
                        .on_press(|s: &mut AppState| {
                            s.apply_all();
                        })
                        .child(
                            text("Apply to Taskbar")
                                .font(TextStyle::new(12.0, 600.0))
                                .color(Color::WHITE)
                                .a11y_hidden(),
                        ),
                ),
        )
}

fn left_preview_column(s: &AppState, p: Paint) -> El {
    col()
        .key("left-column")
        .w(430.0)
        .h_full()
        .min_h(0.0)
        .gap(16.0)
        .child(live_desktop_preview(s, p))
        .child(preset_gallery_card(s, p))
        .child(telemetry_card(s, p))
}

fn live_desktop_preview(s: &AppState, p: Paint) -> El {
    let cfg = &s.module.config;
    let sigma = cfg.backdrop.effective_blur_sigma(cfg.blur_sigma);
    let tint_rgba = cfg.resolved_tint_rgba();
    let bar_fill = match cfg.backdrop {
        BackdropKind::Clear => rgba_to_rune(tint_rgba).alpha(cfg.tint_opacity * 0.35),
        BackdropKind::Native => {
            if p.dark {
                oklcha(0.18, 0.01, 260.0, 0.82)
            } else {
                oklcha(0.94, 0.01, 260.0, 0.85)
            }
        }
        BackdropKind::Solid => rgba_to_rune(tint_rgba).alpha(1.0),
        BackdropKind::Blur | BackdropKind::Acrylic => rgba_to_rune(tint_rgba),
    };

    let wallpaper_top = oklch(if p.dark { 0.24 } else { 0.84 }, 0.09, 250.0);
    let wallpaper_bottom = oklch(
        if p.dark { 0.14 } else { 0.72 },
        0.11,
        cfg.accent().oklch_hue,
    );

    // Simulated desktop windows & colorful orbs positioned behind the taskbar and top overlay
    // so Rune's GPU `backdrop_blur` visibly refracts them in real time.
    let desktop_scene = el()
        .key("desktop-wallpaper")
        .w_full()
        .h_full()
        .gradient(wallpaper_top, wallpaper_bottom)
        .child(
            // Simulated code window on the desktop
            col()
                .absolute(22.0, 38.0)
                .size(230.0, 145.0)
                .radius(10.0)
                .fill(if p.dark {
                    oklcha(0.16, 0.02, 260.0, 0.90)
                } else {
                    oklcha(0.98, 0.01, 260.0, 0.92)
                })
                .border(p.hair, Color::WHITE.alpha(0.16))
                .padding(10.0)
                .gap(6.0)
                .child(
                    row()
                        .gap(5.0)
                        .child(el().size(8.0, 8.0).radius(4.0).fill(oklch(0.68, 0.19, 25.0)))
                        .child(el().size(8.0, 8.0).radius(4.0).fill(oklch(0.78, 0.17, 85.0)))
                        .child(el().size(8.0, 8.0).radius(4.0).fill(oklch(0.72, 0.18, 150.0))),
                )
                .child(
                    el()
                        .w(150.0)
                        .h(8.0)
                        .radius(4.0)
                        .fill(p.accent.alpha(0.55)),
                )
                .child(
                    el()
                        .w(190.0)
                        .h(8.0)
                        .radius(4.0)
                        .fill(p.t.text_secondary.alpha(0.35)),
                )
                .child(
                    el()
                        .w(120.0)
                        .h(8.0)
                        .radius(4.0)
                        .fill(oklch(0.74, 0.17, 160.0).alpha(0.6)),
                ),
        )
        .child(
            // Bright aurora accent card near the bottom edge so taskbar blur is unmistakable
            col()
                .absolute(155.0, 118.0)
                .size(250.0, 112.0)
                .radius(12.0)
                .fill(oklch(0.66, 0.20, cfg.accent().oklch_hue).alpha(0.85))
                .padding(12.0)
                .gap(4.0)
                .child(
                    text("Rune 120Hz GPU Surface")
                        .font(TextStyle::new(11.0, 650.0))
                        .color(Color::WHITE),
                )
                .child(
                    text("Dual-filter Kawase pyramid blur behind taskbar")
                        .font(TextStyle::new(10.0, 450.0))
                        .color(Color::WHITE.alpha(0.85)),
                ),
        )
        .child(
            // Vibrant orb near bottom-left under Start button
            el()
                .absolute(28.0, 156.0)
                .size(110.0, 68.0)
                .radius(24.0)
                .fill(oklch(0.75, 0.18, (cfg.accent().oklch_hue + 65.0) % 360.0)),
        );

    let border_color = if cfg.show_border {
        p.accent.alpha(0.68)
    } else {
        Color::TRANSPARENT
    };

    let margin = cfg.floating_margin;
    let bar_h = 42.0;

    // Simulated Windows Taskbar at the bottom of the preview stage
    // Note: Rune's `El::pin` takes `(left, top, right, bottom)`.
    let taskbar_preview = row()
        .key("preview-taskbar")
        .pin(Some(margin), None, Some(margin), Some(margin))
        .h(bar_h)
        .radius(cfg.corner_radius)
        .backdrop_blur(sigma)
        .fill(bar_fill)
        .border(if cfg.show_border { 1.0 } else { 0.0 }, border_color)
        .px(14.0)
        .center_y()
        .justify_between()
        .motion(motion::SNAPPY)
        .child(
            // Weather / Widget chip on the left
            row()
                .gap(6.0)
                .center_y()
                .child(
                    el()
                        .size(18.0, 18.0)
                        .radius(5.0)
                        .fill(p.accent.alpha(0.35))
                        .center()
                        .child(
                            text("W")
                                .font(TextStyle::new(9.0, 700.0))
                                .color(Color::WHITE),
                        ),
                )
                .child(
                    text(cfg.backdrop.label())
                        .font(TextStyle::new(10.5, 600.0))
                        .color(Color::WHITE),
                ),
        )
        .child(
            // Centered Windows 11 Start + Pinned App Icons
            row()
                .key("preview-dock-icons")
                .gap(8.0)
                .center_y()
                .child(taskbar_app_icon(oklch(0.68, 0.19, 240.0), true))
                .child(taskbar_app_icon(oklch(0.74, 0.17, 160.0), false))
                .child(taskbar_app_icon(p.accent, true))
                .child(taskbar_app_icon(oklch(0.76, 0.16, 70.0), false))
                .child(taskbar_app_icon(oklch(0.68, 0.18, 300.0), false)),
        )
        .child(
            // System tray area on the right
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(format!("σ {:.0}pt", sigma))
                        .font(TextStyle::new(10.0, 550.0))
                        .color(Color::WHITE.alpha(0.9)),
                )
                .child(
                    text("88:88")
                        .key("preview-clock-hm")
                        .live_text(&s.widgets.clock_hm)
                        .font(TextStyle::new(10.5, 600.0).features("'tnum' 1"))
                        .color(Color::WHITE),
                ),
        );

    let mut stage = el()
        .key("preview-stage")
        .w_full()
        .h(232.0)
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .border(p.hair, p.t.card_border)
        .shadow(4.0, 16.0, p.t.shadow_soft)
        .child(desktop_scene);

    // Hybrid Rune GPU Overlay Pill preview when enabled (`pin(left, top, right, bottom)`)
    if cfg.overlay_mode != OverlayBarMode::Off {
        let overlay_el = match cfg.overlay_mode {
            OverlayBarMode::TopPill => row()
                .key("preview-overlay-pill")
                .pin(Some(24.0), Some(10.0), Some(24.0), None)
                .h(28.0)
                .radius(14.0)
                .backdrop_blur(sigma.max(10.0))
                .fill(bar_fill.alpha(0.76))
                .border(p.hair, p.accent.alpha(0.55))
                .px(12.0)
                .center_y()
                .justify_between()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(6.0, 6.0).radius(3.0).fill(p.accent))
                        .child(
                            el().w(140.0).child(
                                text("WS 1 · LappyTools Studio          ")
                                    .key("preview-live-window")
                                    .live_text(&s.widgets.active_window)
                                    .truncate_fade()
                                    .font(TextStyle::new(10.0, 600.0))
                                    .color(Color::WHITE),
                            ),
                        ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text("CPU 99% · RAM 99%")
                                .key("preview-live-metrics")
                                .live_text(&s.widgets.cpu_ram_short)
                                .font(TextStyle::new(9.5, 550.0).features("'tnum' 1"))
                                .color(Color::WHITE.alpha(0.9)),
                        )
                        .child(live_mini_meter(&s.widgets.cpu_bar_rect, p.accent))
                        .child(
                            text("88:88:88")
                                .key("preview-live-clock")
                                .live_text(&s.widgets.clock_hms)
                                .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                                .color(Color::WHITE),
                        ),
                ),
            OverlayBarMode::BottomDock => row()
                .key("preview-overlay-pill")
                .pin(Some(32.0), None, Some(32.0), Some(bar_h + margin + 8.0))
                .h(26.0)
                .radius(13.0)
                .backdrop_blur(sigma.max(10.0))
                .fill(bar_fill.alpha(0.80))
                .border(p.hair, p.accent.alpha(0.55))
                .px(12.0)
                .center_y()
                .justify_between()
                .child(
                    el().w(135.0).child(
                        text("WS 1 · LappyTools Studio          ")
                            .key("preview-live-window")
                            .live_text(&s.widgets.active_window)
                            .truncate_fade()
                            .font(TextStyle::new(10.0, 600.0))
                            .color(Color::WHITE),
                    ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text("CPU 99% · RAM 99%")
                                .key("preview-live-metrics")
                                .live_text(&s.widgets.cpu_ram_short)
                                .font(TextStyle::new(9.5, 550.0).features("'tnum' 1"))
                                .color(Color::WHITE.alpha(0.9)),
                        )
                        .child(
                            text("88:88:88")
                                .key("preview-live-clock")
                                .live_text(&s.widgets.clock_hms)
                                .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                                .color(Color::WHITE),
                        ),
                ),
            OverlayBarMode::CompactHud => row()
                .key("preview-overlay-pill")
                .pin(None, Some(10.0), Some(10.0), None)
                .w(215.0)
                .h(26.0)
                .radius(8.0)
                .backdrop_blur(sigma.max(10.0))
                .fill(bar_fill.alpha(0.82))
                .border(p.hair, p.accent.alpha(0.55))
                .px(10.0)
                .center_y()
                .justify_between()
                .child(
                    text("CPU 99% · RAM 99%")
                        .key("preview-live-metrics")
                        .live_text(&s.widgets.cpu_ram_short)
                        .font(TextStyle::new(9.5, 550.0).features("'tnum' 1"))
                        .color(Color::WHITE),
                )
                .child(
                    text("88:88:88")
                        .key("preview-live-clock")
                        .live_text(&s.widgets.clock_hms)
                        .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                        .color(Color::WHITE),
                ),
            OverlayBarMode::Off => el(),
        };
        stage = stage.child(overlay_el);
    }

    stage.child(taskbar_preview)
}

fn live_mini_meter(bar_rect: &Live<[f32; 4]>, fill_color: Color) -> El {
    el().size(METER_TRACK_W, METER_TRACK_H)
        .radius(METER_TRACK_H / 2.0)
        .fill(Color::WHITE.alpha(0.22))
        .child(
            el().radius(METER_TRACK_H / 2.0)
                .fill(fill_color)
                .live_rect(bar_rect.smooth(Spring::new(0.24, 0.0))),
        )
}

fn taskbar_app_icon(color: Color, active: bool) -> El {
    col()
        .center()
        .gap(2.0)
        .child(
            el()
                .size(22.0, 22.0)
                .radius(6.0)
                .fill(color)
                .border(0.5, Color::WHITE.alpha(0.35)),
        )
        .child(
            el()
                .size(if active { 10.0 } else { 4.0 }, 2.5)
                .radius(1.25)
                .fill(if active {
                    Color::WHITE
                } else {
                    Color::WHITE.alpha(0.45)
                }),
        )
}

fn preset_gallery_card(s: &AppState, p: Paint) -> El {
    let mut grid = col().key("preset-grid").gap(space::S2);
    for pair in PRESETS.chunks(2) {
        let mut r = row().w_full().gap(space::S2);
        for preset in pair {
            let idx = PRESETS
                .iter()
                .position(|item| item.id == preset.id)
                .unwrap_or(0);
            let is_active = s.module.active_preset_id == Some(preset.id);
            let border_col = if is_active {
                p.accent
            } else {
                p.t.card_border
            };
            let bg_col = if is_active {
                p.accent.alpha(if p.dark { 0.16 } else { 0.10 })
            } else {
                p.t.card
            };
            r = r.child(
                col()
                    .key(preset.id)
                    .role("button")
                    .label(preset.name)
                    .focusable(true)
                    .grow(1.0)
                    .padding(10.0)
                    .radius(radius::MD)
                    .fill(bg_col)
                    .border(if is_active { 1.5 } else { p.hair }, border_col)
                    .hover(p.t.hover)
                    .press(p.t.press)
                    .press_scale(0.98)
                    .gap(2.0)
                    .on_press(move |s: &mut AppState| {
                        s.module.select_preset(idx);
                        s.trigger_apply_if_auto();
                    })
                    .child(
                        text(preset.name)
                            .font(TextStyle::new(12.0, 600.0))
                            .color(p.t.text)
                            .a11y_hidden(),
                    )
                    .child(
                        text(preset.tag)
                            .font(TextStyle::new(10.0, 450.0))
                            .color(p.t.text_secondary)
                            .a11y_hidden(),
                    ),
            );
        }
        grid = grid.child(r);
    }

    col()
        .key("presets-section")
        .gap(space::S2)
        .child(
            text("Quick Presets")
                .font(type_::SECTION)
                .color(p.t.text_secondary)
                .ml(space::S1),
        )
        .child(grid)
}

fn telemetry_card(s: &AppState, p: Paint) -> El {
    let spec = s.module.config.to_win32_spec();
    let abgr = spec.tint.to_abgr_u32();
    let report_line = s
        .module
        .last_report()
        .map(|r| r.summary.as_str())
        .unwrap_or("Ready to apply taskbar composition");

    col()
        .key("telemetry-card")
        .w_full()
        .padding(12.0)
        .radius(radius::LG)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("Win32 / DWM Composition Telemetry")
                        .font(TextStyle::new(11.0, 650.0))
                        .color(p.t.text),
                )
                .child(
                    text(format!("Applies: {}", s.module.apply_count))
                        .font(TextStyle::new(11.0, 500.0))
                        .color(p.accent),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(format!("WCA State: {:?}", spec.accent_state))
                        .font(TextStyle::new(11.0, 450.0))
                        .color(p.t.text_secondary),
                )
                .child(
                    text(format!(
                        "ABGR: 0x{:08X} ({})",
                        abgr,
                        s.module.config.accent().tint.to_hex_rgb()
                    ))
                    .font(TextStyle::new(11.0, 500.0))
                    .color(p.t.text_secondary),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text("CPU 99% · RAM 99.9/99 GB (99%)")
                        .key("telemetry-live-cpu-ram")
                        .live_text(&s.widgets.cpu_ram_detailed)
                        .font(TextStyle::new(10.5, 550.0).features("'tnum' 1"))
                        .color(p.accent),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(live_mini_meter(&s.widgets.cpu_bar_rect, p.accent))
                        .child(live_mini_meter(
                            &s.widgets.ram_bar_rect,
                            oklch(0.72, 0.16, 160.0),
                        )),
                ),
        )
        .child(
            text(report_line)
                .key("telemetry-summary")
                .font(TextStyle::new(10.5, 450.0))
                .color(p.t.text)
                .truncate(),
        )
}

fn right_inspector_column(s: &AppState, p: Paint) -> El {
    let cfg = &s.module.config;
    let controls = col()
        .key("inspector-controls")
        .w_full()
        .gap(14.0)
        .pb(12.0)
        .child(section_card(
            p,
            "sec-backdrop",
            "Backdrop & Hybrid Overlay",
            [
                setting_row(
                    p,
                    "row-backdrop",
                    "Taskbar Backdrop",
                    Some(cfg.backdrop.subtitle()),
                    None,
                    backdrop_segmented(p, cfg.backdrop),
                ),
                setting_row(
                    p,
                    "row-overlay",
                    "Rune GPU Overlay",
                    Some("Secondary 120Hz desktop bar"),
                    None,
                    overlay_segmented(p, cfg.overlay_mode),
                ),
                setting_row(
                    p,
                    "row-accent",
                    "Tint Palette",
                    Some(cfg.accent().name),
                    None,
                    accent_swatches(p, cfg.accent_index),
                ),
            ],
        ))
        .child(section_card(
            p,
            "sec-geometry",
            "Surface & Geometry",
            [
                setting_row(
                    p,
                    "row-opacity",
                    "Tint Opacity",
                    None,
                    None,
                    slider_control(
                        p,
                        "slider-opacity",
                        "Tint Opacity",
                        cfg.tint_opacity,
                        format!("{:.0}%", cfg.tint_opacity * 100.0),
                        |s, v| {
                            s.module.config.tint_opacity = v;
                            s.module.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-blur",
                    "Backdrop Blur (σ)",
                    None,
                    None,
                    slider_control(
                        p,
                        "slider-blur",
                        "Backdrop Blur",
                        cfg.blur_sigma / 32.0,
                        format!("{:.0} pt", cfg.blur_sigma),
                        |s, v| {
                            s.module.config.blur_sigma = (v * 32.0).round();
                            s.module.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-radius",
                    "Corner Radius",
                    None,
                    None,
                    slider_control(
                        p,
                        "slider-radius",
                        "Corner Radius",
                        cfg.corner_radius / 24.0,
                        format!("{:.0} pt", cfg.corner_radius),
                        |s, v| {
                            s.module.config.corner_radius = (v * 24.0).round();
                            s.module.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-margin",
                    "Floating Margin",
                    None,
                    None,
                    slider_control(
                        p,
                        "slider-margin",
                        "Floating Margin",
                        cfg.floating_margin / 16.0,
                        format!("{:.0} pt", cfg.floating_margin),
                        |s, v| {
                            s.module.config.floating_margin = (v * 16.0).round();
                            s.module.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
            ],
        ))
        .child(section_card(
            p,
            "sec-behavior",
            "Windows Shell Integration",
            [
                toggle_row(
                    p,
                    "toggle-border",
                    "Specular Top Border",
                    Some("DWMWA_BORDER_COLOR accent highlight"),
                    cfg.show_border,
                    |s| {
                        s.module.config.show_border = !s.module.config.show_border;
                        s.module.mark_custom_edit();
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-secondary",
                    "Style Secondary Monitors",
                    Some("Include Shell_SecondaryTrayWnd taskbars"),
                    cfg.secondary_monitors,
                    |s| {
                        s.module.config.secondary_monitors = !s.module.config.secondary_monitors;
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-auto-apply",
                    "Live Auto-Apply",
                    Some("Push slider changes immediately to Explorer"),
                    cfg.auto_apply,
                    |s| {
                        s.module.config.auto_apply = !s.module.config.auto_apply;
                        s.trigger_apply_if_auto();
                    },
                ),
            ],
        ));

    col()
        .key("right-column")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .key("inspector-scroll")
                .w_full()
                .h_full()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(controls),
        )
}

fn section_card<const N: usize>(p: Paint, key: &str, title: &str, rows: [El; N]) -> El {
    let mut card = col()
        .key("card")
        .w_full()
        .padding(space::S1)
        .fill(p.t.card)
        .radius(radius::LG)
        .border(p.hair, p.t.card_border)
        .shadow(1.0, 2.0, p.t.shadow)
        .shadow(6.0, 20.0, p.t.shadow_soft);

    for (i, r) in rows.into_iter().enumerate() {
        card = card.child(r);
        if i + 1 < N {
            card = card.child(
                el().key(format!("sep{i}"))
                    .h(p.hair)
                    .ml(space::S3)
                    .mr(space::S3)
                    .fill(p.t.separator)
                    .a11y_hidden(),
            );
        }
    }

    col()
        .key(key)
        .w_full()
        .gap(space::S2)
        .child(
            text(title)
                .key("header")
                .font(type_::SECTION)
                .color(p.t.text_secondary)
                .ml(space::S2),
        )
        .child(card)
}

fn setting_row(
    p: Paint,
    key: &str,
    label: &str,
    subtitle: Option<&str>,
    on_press: Option<fn(&mut AppState)>,
    control: El,
) -> El {
    let label_col = if let Some(sub) = subtitle {
        col()
            .gap(1.0)
            .child(
                text(label)
                    .key("label")
                    .font(type_::BODY)
                    .color(p.t.text)
                    .a11y_hidden(),
            )
            .child(
                text(sub)
                    .font(TextStyle::new(11.0, 450.0))
                    .color(p.t.text_secondary)
                    .a11y_hidden(),
            )
    } else {
        col().child(
            text(label)
                .key("label")
                .font(type_::BODY)
                .color(p.t.text)
                .a11y_hidden(),
        )
    };

    let mut r = row()
        .key(key)
        .w_full()
        .h(42.0)
        .px(space::S3)
        .center_y()
        .justify_between()
        .radius(radius::MD)
        .label(label)
        .child(label_col)
        .child(control);

    if let Some(f) = on_press {
        r = r.hover(p.t.hover).press(p.t.press).focusable(true).on_press(f);
    }
    r
}

fn toggle_row(
    p: Paint,
    key: &str,
    label: &str,
    subtitle: Option<&str>,
    on: bool,
    flip: fn(&mut AppState),
) -> El {
    setting_row(p, key, label, subtitle, Some(flip), switch_control(p, on).a11y_hidden())
        .role("switch")
        .checked(on)
}

fn switch_control(p: Paint, on: bool) -> El {
    let (w, h, k) = (38.0, 22.0, 18.0);
    let inset = (h - k) / 2.0;
    el().key("switch")
        .role("switch")
        .size(w, h)
        .radius(h / 2.0)
        .fill(if on { p.accent } else { p.t.control_off })
        .motion(motion::SNAPPY)
        .child(
            el().key("knob")
                .size(k, k)
                .absolute(if on { w - k - inset } else { inset }, inset)
                .radius(k / 2.0)
                .fill(p.t.knob)
                .shadow(1.0, 3.0, p.t.knob_shadow)
                .shadow(0.0, 0.5, p.t.edge),
        )
}

fn appearance_segmented(p: Paint, current: StudioAppearance) -> El {
    const MODES: [(StudioAppearance, &str); 3] = [
        (StudioAppearance::Dark, "Dark"),
        (StudioAppearance::Light, "Light"),
        (StudioAppearance::Auto, "Auto"),
    ];
    let (w, h, pad) = (156.0, 28.0, 2.0);
    let seg = (w - 2.0 * pad) / 3.0;
    let idx = MODES.iter().position(|(m, _)| *m == current).unwrap_or(0);
    let mut segs = row().key("segments");
    for (i, (mode, name)) in MODES.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(name)
                .role("segment")
                .label(name)
                .checked(selected)
                .focusable(true)
                .size(seg, h - 2.0 * pad)
                .center()
                .radius(radius::SM)
                .hover(if selected {
                    Color::TRANSPARENT
                } else {
                    p.t.hover
                })
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.appearance = mode;
                    tx.color_motion(motion::CALM);
                })
                .child(
                    text(name)
                        .font(type_::LABEL)
                        .color(if selected { p.t.text } else { p.t.text_secondary })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("appearance-segmented")
        .role("segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().key("indicator")
                .size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn backdrop_segmented(p: Paint, current: BackdropKind) -> El {
    let (w, h, pad) = (274.0, 28.0, 2.0);
    let count = BackdropKind::ALL.len() as f32;
    let seg = (w - 2.0 * pad) / count;
    let idx = BackdropKind::ALL
        .iter()
        .position(|k| *k == current)
        .unwrap_or(0);
    let mut segs = row().key("segments");
    for (i, kind) in BackdropKind::ALL.into_iter().enumerate() {
        let selected = i == idx;
        let name = kind.label();
        segs = segs.child(
            el().key(name)
                .role("segment")
                .label(name)
                .checked(selected)
                .focusable(true)
                .size(seg, h - 2.0 * pad)
                .center()
                .radius(radius::SM)
                .hover(if selected {
                    Color::TRANSPARENT
                } else {
                    p.t.hover
                })
                .on_press(move |s: &mut AppState| {
                    s.module.config.backdrop = kind;
                    s.module.mark_custom_edit();
                    s.trigger_apply_if_auto();
                })
                .child(
                    text(name)
                        .font(TextStyle::new(11.0, if selected { 600.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("backdrop-segmented")
        .role("segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().key("indicator")
                .size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn overlay_segmented(p: Paint, current: OverlayBarMode) -> El {
    let (w, h, pad) = (274.0, 28.0, 2.0);
    let count = OverlayBarMode::ALL.len() as f32;
    let seg = (w - 2.0 * pad) / count;
    let idx = OverlayBarMode::ALL
        .iter()
        .position(|m| *m == current)
        .unwrap_or(0);
    let mut segs = row().key("segments");
    for (i, mode) in OverlayBarMode::ALL.into_iter().enumerate() {
        let selected = i == idx;
        let name = mode.label();
        segs = segs.child(
            el().key(name)
                .role("segment")
                .label(name)
                .checked(selected)
                .focusable(true)
                .size(seg, h - 2.0 * pad)
                .center()
                .radius(radius::SM)
                .hover(if selected {
                    Color::TRANSPARENT
                } else {
                    p.t.hover
                })
                .on_press(move |s: &mut AppState| {
                    s.module.config.overlay_mode = mode;
                    s.module.mark_custom_edit();
                    s.sync_overlay();
                })
                .child(
                    text(name)
                        .font(TextStyle::new(10.5, if selected { 600.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("overlay-segmented")
        .role("segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().key("indicator")
                .size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn accent_swatches(p: Paint, current: usize) -> El {
    let (d, gap, ring_w) = (18.0, 12.0, 2.0);
    let ring = d + 2.0 * (ring_w + 2.0);
    let mut r = row()
        .key("accent-swatches")
        .role("radiogroup")
        .label("Tint Palette")
        .gap(gap)
        .motion(motion::SNAPPY);

    r = r.child(
        el().key("ring")
            .size(ring, ring)
            .absolute(
                current as f32 * (d + gap) - (ring - d) / 2.0,
                -(ring - d) / 2.0,
            )
            .radius(ring / 2.0)
            .border(ring_w, p.accent)
            .lead(Spring::new(0.22, 0.0), Spring::new(0.28, 0.0))
            .a11y_hidden(),
    );

    for (i, swatch) in ACCENT_PALETTE.iter().enumerate() {
        let color = oklch(if p.dark { 0.68 } else { 0.58 }, 0.16, swatch.oklch_hue);
        r = r.child(
            el().key(swatch.id)
                .role("radio")
                .label(swatch.name)
                .checked(i == current)
                .focusable(true)
                .size(d, d)
                .radius(d / 2.0)
                .fill(color)
                .border(p.hair, Color::BLACK.alpha(if p.dark { 0.0 } else { 0.12 }))
                .on_press(move |s: &mut AppState| {
                    s.module.config.accent_index = i;
                    s.module.mark_custom_edit();
                    s.trigger_apply_if_auto();
                }),
        );
    }
    r
}

fn slider_control(
    p: Paint,
    key: &str,
    label: &str,
    normalized: f32,
    readout: String,
    set_val: fn(&mut AppState, f32),
) -> El {
    let v = normalized.clamp(0.0, 1.0);
    let (w, h, k, bar) = (176.0, 22.0, 16.0, 4.0);
    let travel = w - k;
    let to_value = move |x: f32| ((x - k / 2.0) / travel).clamp(0.0, 1.0);

    row()
        .gap(space::S3)
        .center_y()
        .child(
            el().key(key)
                .role("slider")
                .label(label)
                .focusable(true)
                .range_value(f64::from(v), 0.0, 1.0)
                .range_step(0.05)
                .a11y_value(readout.clone())
                .on_step(move |s: &mut AppState, steps, _| {
                    let next = (v + steps as f32 * 0.05).clamp(0.0, 1.0);
                    set_val(s, next);
                })
                .size(w, h)
                .motion(motion::SNAPPY)
                .on_drag(move |s: &mut AppState, d: &mut Drag, tx| match d.phase {
                    Phase::Down => {
                        d.data = v;
                        let knob = k / 2.0 + v * travel;
                        if (d.x - knob).abs() > k / 2.0 + 2.0 {
                            set_val(s, to_value(d.x));
                        }
                    }
                    Phase::Move => {
                        let knob = k / 2.0 + d.data * travel;
                        let grab = if (d.start_x - knob).abs() <= k / 2.0 + 2.0 {
                            d.start_x - knob
                        } else {
                            0.0
                        };
                        set_val(s, to_value(d.x - grab));
                        tx.instant();
                    }
                    Phase::Up => {
                        if d.cancelled() {
                            set_val(s, d.data);
                        }
                    }
                })
                .child(
                    el().key("track")
                        .size(w, bar)
                        .absolute(0.0, (h - bar) / 2.0)
                        .radius(bar / 2.0)
                        .fill(p.t.control_off)
                        .a11y_hidden(),
                )
                .child(
                    el().key("fill")
                        .size(k / 2.0 + v * travel, bar)
                        .absolute(0.0, (h - bar) / 2.0)
                        .radius(bar / 2.0)
                        .fill(p.accent)
                        .a11y_hidden(),
                )
                .child(
                    el().key("knob")
                        .size(k, k)
                        .absolute(v * travel, (h - k) / 2.0)
                        .radius(k / 2.0)
                        .fill(p.t.knob)
                        .shadow(1.0, 3.0, p.t.knob_shadow)
                        .shadow(0.0, 0.5, p.t.edge)
                        .a11y_hidden(),
                ),
        )
        .child(
            el().w(46.0).child(
                text(readout)
                    .key("value")
                    .font(TextStyle::new(11.5, 550.0).features("'tnum' 1"))
                    .color(p.t.text_secondary)
                    .a11y_hidden(),
            ),
        )
}

fn overlay_bar_view(s: &OverlayState, _: &mut Cx<OverlayState>) -> El {
    let cfg = &s.config;
    let accent = oklch(0.72, 0.16, cfg.accent().oklch_hue);
    let sigma = cfg.backdrop.effective_blur_sigma(cfg.blur_sigma).max(10.0);
    let fill = rgba_to_rune(cfg.resolved_tint_rgba()).alpha(cfg.tint_opacity.clamp(0.55, 0.92));
    let radius_pt = cfg.corner_radius.clamp(10.0, 18.0);

    let mut bar = row()
        .key("desktop-overlay-bar")
        .w_full()
        .h_full()
        .radius(radius_pt)
        .backdrop_blur(sigma)
        .fill(fill)
        .border(if cfg.show_border { 1.0 } else { 0.0 }, accent.alpha(0.68))
        .px(14.0)
        .center_y()
        .justify_between();

    if cfg.overlay_mode != OverlayBarMode::CompactHud {
        bar = bar.child(
            row()
                .gap(8.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(accent))
                .child(
                    el().w(210.0).child(
                        text("WS 1 · LappyTools — Taskbar Studio          ")
                            .key("overlay-active-window")
                            .live_text(&s.widgets.active_window)
                            .truncate_fade()
                            .font(TextStyle::new(11.5, 600.0))
                            .color(Color::WHITE),
                    ),
                ),
        );
    }

    bar.child(
        row()
            .gap(10.0)
            .center_y()
            .child(
                text("CPU 99% · RAM 99%")
                    .key("overlay-cpu-ram")
                    .live_text(&s.widgets.cpu_ram_short)
                    .font(TextStyle::new(11.0, 550.0).features("'tnum' 1"))
                    .color(Color::WHITE.alpha(0.92)),
            )
            .child(live_mini_meter(&s.widgets.cpu_bar_rect, accent))
            .child(live_mini_meter(
                &s.widgets.ram_bar_rect,
                oklch(0.74, 0.16, 160.0),
            ))
            .child(
                text("88:88:88")
                    .key("overlay-clock")
                    .live_text(&s.widgets.clock_hms)
                    .font(TextStyle::new(11.5, 650.0).features("'tnum' 1"))
                    .color(Color::WHITE),
            ),
    )
}

fn main() {
    let is_headless = std::env::args().any(|a| {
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

    let shared_widgets = LiveWidgets::default();
    let shared_win32_spec: Arc<Mutex<Option<Win32TaskbarSpec>>> = Arc::new(Mutex::new(None));
    if !is_headless {
        let producer_widgets = shared_widgets.clone();
        let enforcer_spec = shared_win32_spec.clone();
        std::thread::spawn(move || {
            let mut sampler = SystemTelemetrySampler::new();
            let mut tick: u32 = 0;
            loop {
                // Re-assert Windows 11 taskbar composition + rounded region every 150ms
                // so Explorer redraws never overwrite the active taskbar customization.
                if let Ok(guard) = enforcer_spec.lock()
                    && let Some(spec) = *guard
                {
                    let _ = apply_taskbar_spec(&spec, TaskbarBackendMode::LiveWin32);
                }
                if tick.is_multiple_of(5) {
                    let snap = sampler.sample_live();
                    producer_widgets.publish(&snap);
                }
                tick = tick.wrapping_add(1);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        });
    }

    let spec = AppSpec::<AppState> {
        min_size: Some((860.0, 580.0)),
        scenes: &[
            ("acrylic", |s| s.module.select_preset(0)),
            ("clear", |s| s.module.select_preset(1)),
            ("blur", |s| s.module.select_preset(2)),
            ("emerald", |s| s.module.select_preset(3)),
            ("solid", |s| s.module.select_preset(4)),
            ("native", |s| s.module.select_preset(5)),
            ("light", |s| {
                s.appearance = StudioAppearance::Light;
                s.module.select_preset(0);
            }),
            ("overlay", |s| {
                s.module.select_preset(3);
                s.module.config.overlay_mode = OverlayBarMode::BottomDock;
            }),
        ],
        ..AppSpec::new(
            "LappyTools — Taskbar Customizer",
            (960.0, 660.0),
            AppState::default,
            view,
        )
    };

    let mut app = App::new(spec);
    let overlay_handle = app.overlay(
        OverlaySpec {
            name: "LappyTools Hybrid Overlay",
            size: (540.0, 34.0),
            edge: ScreenEdge::Top,
            margin: 10.0,
            align: Align::Center,
            inset: 0.0,
            interactive: false,
            view: overlay_bar_view,
        },
        OverlayState {
            config: TaskbarConfig::default(),
            widgets: shared_widgets.clone(),
        },
    );

    app.init(move || {
        let mut state = AppState {
            widgets: shared_widgets,
            overlay_handle: Some(overlay_handle),
            shared_win32_spec,
            ..AppState::default()
        };
        if !is_headless {
            // Apply initial taskbar customization and show the live Rune GPU overlay bar on launch.
            state.apply_all();
        }
        state
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn switching_presets_and_applying_updates_taskbar_state() {
        let mut rt = Runtime::new(
            AppState::default(),
            view,
            (960.0, 660.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.module.config.backdrop, BackdropKind::Acrylic);

        // Click the "crystal-clear" preset card
        let (x, y) = rt.find("crystal-clear").expect("crystal-clear preset exists");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.module.config.backdrop, BackdropKind::Clear);

        // Click "Apply to Taskbar" button
        let (ax, ay) = rt.find("btn-apply").expect("btn-apply button exists");
        rt.pointer_down(ax, ay);
        rt.pointer_up(ax, ay);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.module.apply_count >= 2);

        // Click "Reset Default" button
        let (rx, ry) = rt.find("btn-reset").expect("btn-reset button exists");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.module.config.backdrop, BackdropKind::Native);
    }

    #[test]
    fn live_widgets_update_studio_and_overlay_without_rebuild() {
        let widgets = LiveWidgets::default();
        let mut overlay_rt = Runtime::new(
            OverlayState {
                config: TaskbarConfig::preset_acrylic_cyber(),
                widgets: widgets.clone(),
            },
            overlay_bar_view,
            (540.0, 34.0),
            Env::new(true, 2.0),
        );
        overlay_rt.frame(0.0);
        assert!(overlay_rt.find("overlay-active-window").is_some());
        assert!(overlay_rt.find("overlay-cpu-ram").is_some());
        assert!(overlay_rt.find("overlay-clock").is_some());

        let snap = SystemMetricsSnapshot {
            cpu_usage_pct: 48.0,
            memory_load_pct: 65,
            memory_used_gb: 10.4,
            memory_total_gb: 16.0,
            clock_hm: "18:15".to_owned(),
            clock_hms: "18:15:42".to_owned(),
            active_window_title: "Cargo Build".to_owned(),
        };
        widgets.publish(&snap);
        overlay_rt.frame(1.0 / 60.0);
        assert_eq!(&*widgets.clock_hms.get(), "18:15:42");
        assert_eq!(&*widgets.active_window.get(), "WS 1 · Cargo Build");
        assert_eq!(&*widgets.cpu_ram_short.get(), "CPU 48% · RAM 65%");
    }
}
