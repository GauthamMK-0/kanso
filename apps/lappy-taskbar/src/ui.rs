//! Modular UI design system and views for **LappyTools Studio**.
//!
//! Organized around four design principles:
//! 1. **Clear Spatial Hierarchy**: Left navigation rail + persistent live desktop stage + contextual tab inspector.
//! 2. **Direct Manipulation**: Clicking the simulated Start button toggles the Start Menu; dragging files onto the stage imports live wallpapers.
//! 3. **True Optical Materials**: `rune-fx` `Fx::lens` Liquid Glass with bevel refraction, chromatic dispersion, and frosted blur.
//! 4. **Zero-Cost Idle**: `LiveText` and `Live` bindings update telemetry without view rebuilds.

use lappy_core::{ACCENT_PALETTE, CustomizerModule, LiquidGlassConfig};
use lappy_taskbar::{BackdropKind, OverlayBarMode, PRESETS};
use lappy_wallpaper::{TransitionStyle, WallpaperSource};
use lappy_win32::wallpaper::open_wallpaper_file_dialog;
use rune::tok::{self, Theme, motion, radius, space, type_};
use rune::{
    Color, Cx, Drag, El, Live, Phase, ScrollSpec, Spring, SurfaceFit, TextStyle, Transition, col,
    effect, el, oklch, oklcha, row, text,
};

use crate::compositor::{
    MARK_LIQUID_GLASS_OVERLAY, MARK_LIQUID_GLASS_START_MENU, MARK_LIQUID_GLASS_TASKBAR,
    mark_for_shader_wallpaper,
};
use crate::state::{
    AppState, METER_TRACK_H, METER_TRACK_W, OverlayState, StudioAppearance, StudioTab,
};

#[derive(Clone, Copy)]
pub struct Paint {
    pub t: Theme,
    pub dark: bool,
    pub accent: Color,
    pub hair: f32,
}

#[must_use]
pub fn rgba_to_rune(c: lappy_core::RgbaColor) -> Color {
    let [r, g, b, a] = c.to_f32_array();
    Color { r, g, b, a }
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = match s.appearance {
        StudioAppearance::Auto => cx.system_dark(),
        StudioAppearance::Dark => true,
        StudioAppearance::Light => false,
    };
    let accent_meta = s.taskbar.config.accent();
    let accent_color = oklch(if dark { 0.72 } else { 0.58 }, 0.16, accent_meta.oklch_hue);
    let p = Paint {
        t: tok::theme(dark),
        dark,
        accent: accent_color,
        hair: 1.0 / cx.env().scale.max(1.0),
    };

    row()
        .key("window")
        .role("window")
        .w_full()
        .h_full()
        .fill(p.t.bg)
        .on_drop_files(|s: &mut AppState, files, _| {
            if let Some(first) = files.first() {
                s.import_wallpaper_file(first.clone());
                s.tab = StudioTab::Wallpapers;
            }
        })
        .child(left_navigation_rail(s, p))
        .child(el().w(p.hair).h_full().fill(p.t.separator).a11y_hidden())
        .child(right_main_workspace(s, p))
}

fn left_navigation_rail(s: &AppState, p: Paint) -> El {
    let mut nav_list = col().key("nav-tabs").w_full().gap(6.0);
    for tab in StudioTab::ALL {
        let selected = s.tab == tab;
        let bg = if selected {
            p.accent.alpha(if p.dark { 0.18 } else { 0.12 })
        } else {
            Color::TRANSPARENT
        };
        let border_col = if selected {
            p.accent.alpha(0.65)
        } else {
            Color::TRANSPARENT
        };

        nav_list = nav_list.child(
            row()
                .key(tab.id())
                .role("tab")
                .label(tab.title())
                .checked(selected)
                .focusable(true)
                .w_full()
                .px(12.0)
                .py(9.0)
                .radius(radius::MD)
                .fill(bg)
                .border(if selected { 1.0 } else { 0.0 }, border_col)
                .hover(if selected { bg } else { p.t.hover })
                .press(p.t.press)
                .gap(10.0)
                .center_y()
                .on_press(move |s: &mut AppState| s.tab = tab)
                .child(
                    el()
                        .size(4.0, if selected { 22.0 } else { 8.0 })
                        .radius(2.0)
                        .fill(if selected {
                            p.accent
                        } else {
                            p.t.text_secondary.alpha(0.35)
                        })
                        .motion(motion::SNAPPY)
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(
                            text(tab.title())
                                .font(TextStyle::new(12.5, if selected { 650.0 } else { 500.0 }))
                                .color(if selected { p.t.text } else { p.t.text_secondary })
                                .a11y_hidden(),
                        )
                        .child(
                            text(tab.subtitle())
                                .font(TextStyle::new(10.0, 450.0))
                                .color(p.t.text_secondary.alpha(0.8))
                                .a11y_hidden(),
                        ),
                ),
        );
    }

    let wp_item = s.wallpaper.active_item();

    col()
        .key("sidebar")
        .w(224.0)
        .h_full()
        .padding(16.0)
        .justify_between()
        .fill(p.t.card.alpha(if p.dark { 0.45 } else { 0.6 }))
        .child(
            col()
                .w_full()
                .gap(16.0)
                .child(
                    // Brand Identity
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(
                            el()
                                .size(32.0, 32.0)
                                .radius(9.0)
                                .fill(p.accent)
                                .center()
                                .child(
                                    text("LT")
                                        .font(TextStyle::new(13.0, 750.0))
                                        .color(Color::WHITE)
                                        .a11y_hidden(),
                                ),
                        )
                        .child(
                            col()
                                .gap(1.0)
                                .child(
                                    text("LappyTools")
                                        .font(TextStyle::new(14.5, 700.0))
                                        .color(p.t.text),
                                )
                                .child(
                                    text("v0.2 · Windows UI Suite")
                                        .font(TextStyle::new(10.5, 450.0))
                                        .color(p.t.text_secondary),
                                ),
                        ),
                )
                .child(appearance_segmented(p, s.appearance))
                .child(el().w_full().h(p.hair).fill(p.t.separator).a11y_hidden())
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(
                            text("MODULES")
                                .font(TextStyle::new(10.0, 650.0))
                                .color(p.t.text_secondary)
                                .ml(4.0),
                        )
                        .child(nav_list),
                ),
        )
        .child(
            // Bottom Daemon & Telemetry Status Card
            col()
                .key("sidebar-status-card")
                .w_full()
                .padding(12.0)
                .radius(radius::LG)
                .fill(p.t.card)
                .border(p.hair, p.t.card_border)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            row()
                                .gap(6.0)
                                .center_y()
                                .child(
                                    el()
                                        .size(7.0, 7.0)
                                        .radius(3.5)
                                        .fill(oklch(0.74, 0.18, 155.0))
                                        .a11y_hidden(),
                                )
                                .child(
                                    text(if s.keep_running_in_bg {
                                        "Daemon Active"
                                    } else {
                                        "Window Mode"
                                    })
                                    .font(TextStyle::new(11.0, 650.0))
                                    .color(p.t.text),
                                ),
                        )
                        .child(
                            text("88:88")
                                .live_text(&s.widgets.clock_hm)
                                .font(TextStyle::new(10.5, 600.0).features("'tnum' 1"))
                                .color(p.accent),
                        ),
                )
                .child(
                    text("CPU 99% · RAM 99%")
                        .live_text(&s.widgets.cpu_ram_short)
                        .font(TextStyle::new(10.5, 500.0).features("'tnum' 1"))
                        .color(p.t.text_secondary),
                )
                .child(
                    row()
                        .gap(6.0)
                        .child(live_mini_meter(&s.widgets.cpu_bar_rect, p.accent))
                        .child(live_mini_meter(
                            &s.widgets.ram_bar_rect,
                            oklch(0.72, 0.16, 160.0),
                        )),
                )
                .child(
                    text(format!("Wall: {}", wp_item.name))
                        .font(TextStyle::new(10.0, 450.0))
                        .color(p.t.text_secondary)
                        .truncate(),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .child(
                            el()
                                .key("btn-reset")
                                .role("button")
                                .label("Reset Default")
                                .focusable(true)
                                .grow(1.0)
                                .h(28.0)
                                .radius(radius::SM)
                                .fill(p.t.bg)
                                .border(p.hair, p.t.card_border)
                                .hover(p.t.hover)
                                .press(p.t.press)
                                .press_scale(0.97)
                                .center()
                                .on_press(|s: &mut AppState| s.reset_all())
                                .child(
                                    text("Reset")
                                        .font(TextStyle::new(11.0, 550.0))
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
                                .grow(1.2)
                                .h(28.0)
                                .radius(radius::SM)
                                .fill(p.accent)
                                .hover(p.accent.alpha(0.88))
                                .press(p.accent.alpha(0.76))
                                .press_scale(0.97)
                                .center()
                                .on_press(|s: &mut AppState| s.apply_all())
                                .child(
                                    text("Apply Now")
                                        .font(TextStyle::new(11.0, 650.0))
                                        .color(Color::WHITE)
                                        .a11y_hidden(),
                                ),
                        ),
                ),
        )
}

fn right_main_workspace(s: &AppState, p: Paint) -> El {
    let tab_content = match s.tab {
        StudioTab::Taskbar => tab_taskbar_view(s, p),
        StudioTab::LiquidGlass => tab_liquid_glass_view(s, p),
        StudioTab::Wallpapers => tab_wallpapers_view(s, p),
        StudioTab::BackgroundDaemon => tab_daemon_view(s, p),
    };

    col()
        .key("main-workspace")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .padding(18.0)
        .gap(14.0)
        .child(live_desktop_stage(s, p))
        .child(
            col()
                .key("inspector-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(tab_content),
        )
}

fn live_desktop_stage(s: &AppState, p: Paint) -> El {
    let cfg = &s.taskbar.config;
    let glass = &cfg.glass;
    let is_liquid = cfg.backdrop == BackdropKind::LiquidGlass || glass.enabled;
    let sigma = cfg.backdrop.effective_blur_sigma(cfg.blur_sigma);
    let tint_rgba = cfg.resolved_tint_rgba();
    let bar_fill = match cfg.backdrop {
        BackdropKind::Clear => rgba_to_rune(tint_rgba).alpha(cfg.tint_opacity * 0.25),
        BackdropKind::Native => {
            if p.dark {
                oklcha(0.18, 0.01, 260.0, 0.84)
            } else {
                oklcha(0.94, 0.01, 260.0, 0.86)
            }
        }
        BackdropKind::Solid => rgba_to_rune(tint_rgba).alpha(1.0),
        BackdropKind::Blur | BackdropKind::Acrylic => rgba_to_rune(tint_rgba),
        BackdropKind::LiquidGlass => rgba_to_rune(tint_rgba).alpha((cfg.tint_opacity * 0.45).clamp(0.12, 0.65)),
    };

    let active_wp = s.wallpaper.active_item();
    let wp_hue = active_wp.accent_hue;
    let wall_top = oklch(if p.dark { 0.24 } else { 0.82 }, 0.11, wp_hue);
    let wall_bot = oklch(if p.dark { 0.13 } else { 0.68 }, 0.13, (wp_hue + 55.0) % 360.0);

    // Build the active wallpaper surface (Shader, MP4 Video, Animated GIF, or Static Image)
    let transition = match s.wallpaper.transition_style {
        TransitionStyle::Dissolve => Transition::blur_replace(),
        TransitionStyle::ZoomMorph => Transition::scale(0.92),
        TransitionStyle::SlidePush => Transition::slide(),
        TransitionStyle::Instant => Transition::none(),
    };

    let wallpaper_surface = match &active_wp.source {
        WallpaperSource::Shader(shader_kind) => el()
            .key(active_wp.id.as_str())
            .w_full()
            .h_full()
            .gradient(wall_top, wall_bot)
            .transition(transition)
            .child(
                effect(mark_for_shader_wallpaper(*shader_kind))
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .inert(),
            ),
        WallpaperSource::VideoMp4(_) => {
            let mut v = el()
                .key(active_wp.id.as_str())
                .w_full()
                .h_full()
                .gradient(wall_top, wall_bot)
                .transition(transition);
            if let Some(ref player) = s.media.video_player {
                v = v.video(player, SurfaceFit::Fill);
            }
            v
        }
        WallpaperSource::AnimatedGif(_) => el()
            .key(active_wp.id.as_str())
            .w_full()
            .h_full()
            .gradient(wall_top, wall_bot)
            .transition(transition)
            .pixels_fit(&s.media.gif_pixels, SurfaceFit::Fill),
        WallpaperSource::StaticImage(_) => el()
            .key(active_wp.id.as_str())
            .w_full()
            .h_full()
            .gradient(wall_top, wall_bot)
            .transition(transition)
            .pixels_fit(&s.media.static_pixels, SurfaceFit::Fill),
    };

    // High-contrast desktop elements positioned behind the Start Menu and Taskbar so optical
    // Liquid Glass refraction (`Fx::lens`) bends their edges visibly.
    let desktop_scene = el()
        .key("desktop-wallpaper")
        .w_full()
        .h_full()
        .dissolve()
        .child(wallpaper_surface)
        .child(
            // Glowing orb behind left Start Menu / Taskbar edge
            el()
                .absolute(46.0, 128.0)
                .size(135.0, 88.0)
                .radius(44.0)
                .fill(oklch(0.74, 0.20, (wp_hue + 40.0) % 360.0).alpha(0.85)),
        )
        .child(
            // Vibrant desktop card behind center Start Menu & Taskbar
            col()
                .absolute(360.0, 84.0)
                .size(295.0, 126.0)
                .radius(14.0)
                .fill(oklch(0.64, 0.19, cfg.accent().oklch_hue).alpha(0.82))
                .border(p.hair, Color::WHITE.alpha(0.28))
                .padding(12.0)
                .gap(4.0)
                .child(
                    row()
                        .justify_between()
                        .center_y()
                        .child(
                            text(format!("Wallpaper · {}", active_wp.name))
                                .font(TextStyle::new(11.5, 650.0))
                                .color(Color::WHITE),
                        )
                        .child(
                            el()
                                .px(6.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(Color::BLACK.alpha(0.35))
                                .child(
                                    text(active_wp.source.badge())
                                        .font(TextStyle::new(9.0, 700.0))
                                        .color(Color::WHITE),
                                ),
                        ),
                )
                .child(
                    text(if is_liquid {
                        format!(
                            "Liquid Glass Lens · Frost {:.0}% · Bevel {:.0}pt · Disp {:.2}",
                            glass.frost * 100.0,
                            glass.bevel_pt,
                            glass.dispersion
                        )
                    } else {
                        format!("{} Backdrop · σ {:.0}pt", cfg.backdrop.label(), sigma)
                    })
                    .font(TextStyle::new(10.0, 450.0))
                    .color(Color::WHITE.alpha(0.9)),
                ),
        );

    let mut stage = el()
        .key("preview-stage")
        .w_full()
        .h(236.0)
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .border(p.hair, p.t.card_border)
        .shadow(4.0, 18.0, p.t.shadow_soft)
        .child(desktop_scene);

    let bar_h = 40.0;
    let margin = cfg.floating_margin;

    // Interactive Liquid Glass Start Menu Popup on Stage
    if glass.show_start_menu_on_stage {
        stage = stage.child(start_menu_stage_popup(s, p, is_liquid, sigma, bar_fill, bar_h + margin + 8.0));
    }

    // Hybrid Rune GPU Overlay Pill preview when enabled (`pin(left, top, right, bottom)`)
    if cfg.overlay_mode != OverlayBarMode::Off {
        stage = stage.child(overlay_stage_preview(s, p, is_liquid, sigma, bar_fill, bar_h, margin));
    }

    // Simulated Windows 11 Taskbar at the bottom of the stage
    stage.child(taskbar_stage_preview(s, p, is_liquid, sigma, bar_fill, bar_h, margin))
}

fn start_menu_stage_popup(
    s: &AppState,
    p: Paint,
    is_liquid: bool,
    sigma: f32,
    bar_fill: Color,
    bottom_offset: f32,
) -> El {
    let cfg = &s.taskbar.config;
    let menu_w = 276.0;
    let menu_h = 144.0;
    let menu_radius = cfg.corner_radius.clamp(12.0, 20.0);

    let mut menu_box = el()
        .key("preview-start-menu")
        .pin(Some(18.0), None, None, Some(bottom_offset))
        .size(menu_w, menu_h)
        .radius(menu_radius)
        .clip_rounded(menu_radius)
        .backdrop_blur(sigma.max(12.0))
        .fill(bar_fill.alpha(if is_liquid { 0.32 } else { 0.78 }))
        .border(
            if cfg.show_border { 1.0 } else { 0.0 },
            Color::WHITE.alpha(if is_liquid { 0.48 } else { 0.22 }),
        )
        .transition(Transition::scale(0.94));

    if is_liquid {
        menu_box = menu_box.child(
            effect(MARK_LIQUID_GLASS_START_MENU)
                .effect_backdrop(true)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(menu_radius)
                .inert(),
        );
    }

    let apps: [(&str, f32); 6] = [
        ("Studio", 210.0),
        ("Terminal", 160.0),
        ("Files", 75.0),
        ("Browser", 250.0),
        ("Shaders", 295.0),
        ("Settings", 340.0),
    ];
    let mut app_row = row().w_full().justify_between().px(4.0);
    for (name, hue) in apps {
        app_row = app_row.child(
            col()
                .center()
                .gap(3.0)
                .child(
                    el()
                        .size(26.0, 26.0)
                        .radius(7.0)
                        .fill(oklch(0.68, 0.17, hue))
                        .border(0.5, Color::WHITE.alpha(0.4)),
                )
                .child(
                    text(name)
                        .font(TextStyle::new(8.5, 550.0))
                        .color(Color::WHITE.alpha(0.92)),
                ),
        );
    }

    menu_box.child(
        col()
            .w_full()
            .h_full()
            .padding(12.0)
            .justify_between()
            .child(
                // Search Pill inside Start Menu
                row()
                    .w_full()
                    .h(26.0)
                    .px(10.0)
                    .radius(13.0)
                    .fill(Color::BLACK.alpha(0.28))
                    .border(0.5, Color::WHITE.alpha(0.22))
                    .center_y()
                    .justify_between()
                    .child(
                        text("Start Menu · Liquid Glass Search...")
                            .font(TextStyle::new(9.5, 500.0))
                            .color(Color::WHITE.alpha(0.85)),
                    )
                    .child(
                        text("Win")
                            .font(TextStyle::new(8.5, 650.0))
                            .color(p.accent),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(
                                text("Pinned Apps")
                                    .font(TextStyle::new(9.5, 650.0))
                                    .color(Color::WHITE),
                            )
                            .child(
                                text(if is_liquid {
                                    "Fx::lens Refraction Active"
                                } else {
                                    "DWM Blur Active"
                                })
                                .font(TextStyle::new(8.5, 550.0))
                                .color(p.accent),
                            ),
                    )
                    .child(app_row),
            )
            .child(
                row()
                    .w_full()
                    .pt(6.0)
                    .justify_between()
                    .center_y()
                    .child(
                        row()
                            .gap(6.0)
                            .center_y()
                            .child(el().size(16.0, 16.0).radius(8.0).fill(p.accent))
                            .child(
                                text("Abimanyu · Windows 11")
                                    .font(TextStyle::new(9.5, 600.0))
                                    .color(Color::WHITE),
                            ),
                    )
                    .child(
                        text("120Hz GPU")
                            .font(TextStyle::new(9.0, 550.0))
                            .color(Color::WHITE.alpha(0.8)),
                    ),
            ),
    )
}

fn overlay_stage_preview(
    s: &AppState,
    p: Paint,
    is_liquid: bool,
    sigma: f32,
    bar_fill: Color,
    bar_h: f32,
    margin: f32,
) -> El {
    let cfg = &s.taskbar.config;
    let (pin_l, pin_t, pin_r, pin_b, h_pt) = match cfg.overlay_mode {
        OverlayBarMode::TopPill => (Some(140.0), Some(8.0), Some(140.0), None, 26.0),
        OverlayBarMode::BottomDock => (
            Some(140.0),
            None,
            Some(140.0),
            Some(bar_h + margin + 6.0),
            25.0,
        ),
        OverlayBarMode::CompactHud => (None, Some(8.0), Some(10.0), None, 26.0),
        OverlayBarMode::Off => (None, None, None, None, 0.0),
    };

    let mut pill = el()
        .key("preview-overlay-pill")
        .pin(pin_l, pin_t, pin_r, pin_b)
        .h(h_pt)
        .radius(h_pt / 2.0)
        .clip_rounded(h_pt / 2.0)
        .backdrop_blur(sigma.max(10.0))
        .fill(bar_fill.alpha(if is_liquid { 0.35 } else { 0.78 }))
        .border(p.hair, p.accent.alpha(0.6));

    if cfg.overlay_mode == OverlayBarMode::CompactHud {
        pill = pill.w(215.0);
    }

    if is_liquid {
        pill = pill.child(
            effect(MARK_LIQUID_GLASS_OVERLAY)
                .effect_backdrop(true)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(h_pt / 2.0)
                .inert(),
        );
    }

    let content = if cfg.overlay_mode == OverlayBarMode::CompactHud {
        row()
            .w_full()
            .h_full()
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
            )
    } else {
        row()
            .w_full()
            .h_full()
            .px(12.0)
            .center_y()
            .justify_between()
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(el().size(6.0, 6.0).radius(3.0).fill(p.accent))
                    .child(
                        el().w(150.0).child(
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
                            .color(Color::WHITE.alpha(0.92)),
                    )
                    .child(live_mini_meter(&s.widgets.cpu_bar_rect, p.accent))
                    .child(
                        text("88:88:88")
                            .key("preview-live-clock")
                            .live_text(&s.widgets.clock_hms)
                            .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                            .color(Color::WHITE),
                    ),
            )
    };

    pill.child(content)
}

fn taskbar_stage_preview(
    s: &AppState,
    p: Paint,
    is_liquid: bool,
    sigma: f32,
    bar_fill: Color,
    bar_h: f32,
    margin: f32,
) -> El {
    let cfg = &s.taskbar.config;
    let border_color = if cfg.show_border {
        if is_liquid {
            Color::WHITE.alpha(0.55)
        } else {
            p.accent.alpha(0.68)
        }
    } else {
        Color::TRANSPARENT
    };

    let mut bar_container = el()
        .key("preview-taskbar")
        .pin(Some(margin), None, Some(margin), Some(margin))
        .h(bar_h)
        .radius(cfg.corner_radius)
        .clip_rounded(cfg.corner_radius)
        .backdrop_blur(sigma)
        .fill(bar_fill)
        .border(if cfg.show_border { 1.0 } else { 0.0 }, border_color)
        .motion(motion::SNAPPY);

    if is_liquid {
        bar_container = bar_container.child(
            effect(MARK_LIQUID_GLASS_TASKBAR)
                .effect_backdrop(true)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(cfg.corner_radius)
                .inert(),
        );
    }

    let start_open = cfg.glass.show_start_menu_on_stage;

    bar_container.child(
        row()
            .w_full()
            .h_full()
            .px(14.0)
            .center_y()
            .justify_between()
            .child(
                // Interactive Start Button on the simulated Taskbar
                row()
                    .key("preview-start-btn")
                    .role("button")
                    .label("Toggle Start Menu Preview")
                    .focusable(true)
                    .px(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .fill(if start_open {
                        p.accent.alpha(0.42)
                    } else {
                        Color::WHITE.alpha(0.14)
                    })
                    .hover(Color::WHITE.alpha(0.24))
                    .press_scale(0.96)
                    .gap(6.0)
                    .center_y()
                    .on_press(|s: &mut AppState| {
                        s.taskbar.config.glass.show_start_menu_on_stage =
                            !s.taskbar.config.glass.show_start_menu_on_stage;
                    })
                    .child(
                        el()
                            .size(14.0, 14.0)
                            .radius(4.0)
                            .fill(p.accent)
                            .center()
                            .child(
                                text("❖")
                                    .font(TextStyle::new(9.0, 700.0))
                                    .color(Color::WHITE)
                                    .a11y_hidden(),
                            ),
                    )
                    .child(
                        text(if start_open {
                            "Start · Open"
                        } else {
                            "Start"
                        })
                        .font(TextStyle::new(10.0, 650.0))
                        .color(Color::WHITE)
                        .a11y_hidden(),
                    ),
            )
            .child(
                // Centered Pinned App Icons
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
                        text(cfg.backdrop.label())
                            .font(TextStyle::new(10.0, 600.0))
                            .color(Color::WHITE.alpha(0.92)),
                    )
                    .child(
                        text("88:88")
                            .key("preview-clock-hm")
                            .live_text(&s.widgets.clock_hm)
                            .font(TextStyle::new(10.5, 650.0).features("'tnum' 1"))
                            .color(Color::WHITE),
                    ),
            ),
    )
}

// ============================================================================
// TAB 1: TASKBAR & DOCK
// ============================================================================

fn tab_taskbar_view(s: &AppState, p: Paint) -> El {
    let cfg = &s.taskbar.config;

    let mut preset_grid = col().key("preset-grid").w_full().gap(6.0);
    for chunk in PRESETS.chunks(3) {
        let mut preset_row = row().w_full().gap(8.0);
        for preset in chunk {
            let idx = PRESETS
                .iter()
                .position(|item| item.id == preset.id)
                .unwrap_or(0);
            let is_active = s.taskbar.active_preset_id == Some(preset.id);
            let border_col = if is_active { p.accent } else { p.t.card_border };
            let bg_col = if is_active {
                p.accent.alpha(if p.dark { 0.18 } else { 0.12 })
            } else {
                p.t.card
            };
            preset_row = preset_row.child(
                col()
                    .key(preset.id)
                    .role("button")
                    .label(preset.name)
                    .focusable(true)
                    .grow(1.0)
                    .padding(8.0)
                    .radius(radius::MD)
                    .fill(bg_col)
                    .border(if is_active { 1.5 } else { p.hair }, border_col)
                    .hover(p.t.hover)
                    .press(p.t.press)
                    .press_scale(0.98)
                    .gap(2.0)
                    .on_press(move |s: &mut AppState| {
                        s.taskbar.select_preset(idx);
                        s.trigger_apply_if_auto();
                    })
                    .child(
                        text(preset.name)
                            .font(TextStyle::new(11.0, 650.0))
                            .color(p.t.text)
                            .a11y_hidden(),
                    )
                    .child(
                        text(preset.tag)
                            .font(TextStyle::new(9.5, 450.0))
                            .color(p.t.text_secondary)
                            .truncate()
                            .a11y_hidden(),
                    ),
            );
        }
        preset_grid = preset_grid.child(preset_row);
    }

    col()
        .key("tab-taskbar-content")
        .w_full()
        .gap(10.0)
        .pb(12.0)
        .child(preset_grid)
        .child(section_card(
            p,
            "sec-backdrop",
            "Native Windows 11 Taskbar & Start Menu Composition (XAML Visual Tree)",
            [
                setting_row(
                    p,
                    "row-backdrop",
                    "Backdrop Mode",
                    Some(cfg.backdrop.subtitle()),
                    None,
                    backdrop_segmented(p, cfg.backdrop),
                ),
                setting_row(
                    p,
                    "row-xaml-hook",
                    "In-Process XAML Diagnostics Hook",
                    Some("Directly styles explorer.exe & StartMenuExperienceHost.exe (no overlay)"),
                    None,
                    xaml_hook_controls(p, cfg.glass.style_start_menu),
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
            "Surface & Rounded Dock Geometry (Win32 SetWindowRgn)",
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
                            s.taskbar.config.tint_opacity = v;
                            s.taskbar.mark_custom_edit();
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
                            s.taskbar.config.blur_sigma = (v * 32.0).round();
                            s.taskbar.mark_custom_edit();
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
                            s.taskbar.config.corner_radius = (v * 24.0).round();
                            s.taskbar.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-margin",
                    "Floating Dock Margin",
                    None,
                    None,
                    slider_control(
                        p,
                        "slider-margin",
                        "Floating Margin",
                        cfg.floating_margin / 16.0,
                        format!("{:.0} pt", cfg.floating_margin),
                        |s, v| {
                            s.taskbar.config.floating_margin = (v * 16.0).round();
                            s.taskbar.mark_custom_edit();
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
            ],
        ))
}

// ============================================================================
// TAB 2: START MENU & LIQUID GLASS LAB
// ============================================================================

fn tab_liquid_glass_view(s: &AppState, p: Paint) -> El {
    let glass = &s.taskbar.config.glass;

    let glass_presets: [(&str, &str, &str, fn() -> LiquidGlassConfig); 3] = [
        (
            "glass-vision",
            "visionOS Regular",
            "Frost 68% · Bevel 15pt · Disp 0.16",
            LiquidGlassConfig::preset_vision_regular,
        ),
        (
            "glass-prism",
            "Crystal Prism Lens",
            "Clear 12% · Bevel 22pt · Disp 0.34",
            LiquidGlassConfig::preset_crystal_lens,
        ),
        (
            "glass-deep",
            "Deep Frosted Obsidian",
            "Frost 94% · Bevel 10pt · Calm rim",
            LiquidGlassConfig::preset_deep_frost,
        ),
    ];

    let mut preset_cards = row().w_full().gap(8.0);
    for (id, name, desc, builder) in glass_presets {
        preset_cards = preset_cards.child(
            col()
                .key(id)
                .role("button")
                .label(name)
                .focusable(true)
                .grow(1.0)
                .padding(10.0)
                .radius(radius::MD)
                .fill(p.t.card)
                .border(p.hair, p.accent.alpha(0.45))
                .hover(p.t.hover)
                .press(p.t.press)
                .press_scale(0.98)
                .gap(2.0)
                .on_press(move |s: &mut AppState| {
                    s.taskbar.config.glass = builder();
                    s.taskbar.config.backdrop = BackdropKind::LiquidGlass;
                    s.trigger_apply_if_auto();
                })
                .child(
                    text(name)
                        .font(TextStyle::new(11.5, 650.0))
                        .color(p.t.text)
                        .a11y_hidden(),
                )
                .child(
                    text(desc)
                        .font(TextStyle::new(10.0, 450.0))
                        .color(p.t.text_secondary)
                        .a11y_hidden(),
                ),
        );
    }

    col()
        .key("tab-glass-content")
        .w_full()
        .gap(12.0)
        .pb(12.0)
        .child(preset_cards)
        .child(section_card(
            p,
            "sec-glass-targets",
            "Start Menu & Taskbar Liquid Glass Targets",
            [
                toggle_row(
                    p,
                    "toggle-glass-enabled",
                    "Optical Liquid Glass Shader (Fx::lens)",
                    Some("Superellipse bevel refraction + chromatic dispersion on Taskbar & Start Menu"),
                    glass.enabled,
                    |s| {
                        s.taskbar.config.glass.enabled = !s.taskbar.config.glass.enabled;
                        if s.taskbar.config.glass.enabled {
                            s.taskbar.config.backdrop = BackdropKind::LiquidGlass;
                        }
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-start-menu-hook",
                    "Style Windows 11 Start Menu & Search Flyout",
                    Some("Apply Liquid Glass DWM backdrop & fresnel border to StartMenuExperienceHost"),
                    glass.style_start_menu,
                    |s| {
                        s.taskbar.config.glass.style_start_menu =
                            !s.taskbar.config.glass.style_start_menu;
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-start-menu-stage",
                    "Show Interactive Start Menu on Stage",
                    Some("Preview refractive Start Menu launcher over the live wallpaper"),
                    glass.show_start_menu_on_stage,
                    |s| {
                        s.taskbar.config.glass.show_start_menu_on_stage =
                            !s.taskbar.config.glass.show_start_menu_on_stage;
                    },
                ),
            ],
        ))
        .child(section_card(
            p,
            "sec-glass-optics",
            "Thin-Surface Optical Lens Parameters (rune-fx)",
            [
                setting_row(
                    p,
                    "row-glass-frost",
                    "Glass Frost & Saturation Lift",
                    Some("Dual-filter pyramid blur + compressive sRGB lift"),
                    None,
                    slider_control(
                        p,
                        "slider-glass-frost",
                        "Glass Frost",
                        glass.frost,
                        format!("{:.0}%", glass.frost * 100.0),
                        |s, v| {
                            s.taskbar.config.glass.frost = v;
                            s.trigger_apply_if_auto();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-glass-bevel",
                    "Refraction Bevel Width",
                    Some("Superellipse rim bending light by Snell's law (n = 1.5)"),
                    None,
                    slider_control(
                        p,
                        "slider-glass-bevel",
                        "Refraction Bevel",
                        (glass.bevel_pt - 4.0) / 24.0,
                        format!("{:.0} pt", glass.bevel_pt),
                        |s, v| {
                            s.taskbar.config.glass.bevel_pt = (4.0 + v * 24.0).round();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-glass-depth",
                    "Optical Lens Depth",
                    Some("Displacement strength across the curved glass bevel"),
                    None,
                    slider_control(
                        p,
                        "slider-glass-depth",
                        "Lens Depth",
                        glass.depth_pt / 32.0,
                        format!("{:.0} pt", glass.depth_pt),
                        |s, v| {
                            s.taskbar.config.glass.depth_pt = (v * 32.0).round();
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-glass-dispersion",
                    "Chromatic RGB Dispersion",
                    Some("Spectral prism color separation along high-curvature edges"),
                    None,
                    slider_control(
                        p,
                        "slider-glass-dispersion",
                        "Chromatic Dispersion",
                        glass.dispersion / 0.45,
                        format!("{:.0}%", (glass.dispersion / 0.45) * 100.0),
                        |s, v| {
                            s.taskbar.config.glass.dispersion = v * 0.45;
                        },
                    ),
                ),
                setting_row(
                    p,
                    "row-glass-rim",
                    "Sky Fresnel & Specular Rim",
                    Some("Lit arc highlight + counter-line intensity"),
                    None,
                    slider_control(
                        p,
                        "slider-glass-rim",
                        "Specular Rim",
                        glass.rim_intensity / 3.0,
                        format!("{:.2}×", glass.rim_intensity),
                        |s, v| {
                            s.taskbar.config.glass.rim_intensity = v * 3.0;
                        },
                    ),
                ),
            ],
        ))
}

// ============================================================================
// TAB 3: LINUX-STYLE WALLPAPER SWITCHER (SHADERS / GIF / MP4 / IMAGES)
// ============================================================================

fn tab_wallpapers_view(s: &AppState, p: Paint) -> El {
    let mut grid = col().key("wallpaper-grid").w_full().gap(8.0);
    for pair in s.wallpaper.catalog.chunks(3) {
        let mut r = row().w_full().gap(8.0);
        for item in pair {
            let idx = s
                .wallpaper
                .catalog
                .iter()
                .position(|w| w.id == item.id)
                .unwrap_or(0);
            let is_active = s.wallpaper.active_index == idx;
            let border_col = if is_active { p.accent } else { p.t.card_border };
            let card_bg = if is_active {
                p.accent.alpha(if p.dark { 0.18 } else { 0.12 })
            } else {
                p.t.card
            };
            let swatch_top = oklch(0.58, 0.16, item.accent_hue);
            let swatch_bot = oklch(0.32, 0.14, (item.accent_hue + 50.0) % 360.0);

            r = r.child(
                col()
                    .key(item.id.as_str())
                    .role("button")
                    .label(item.name.as_str())
                    .focusable(true)
                    .grow(1.0)
                    .padding(10.0)
                    .radius(radius::MD)
                    .fill(card_bg)
                    .border(if is_active { 1.5 } else { p.hair }, border_col)
                    .hover(p.t.hover)
                    .press(p.t.press)
                    .press_scale(0.98)
                    .gap(6.0)
                    .on_press(move |s: &mut AppState| {
                        s.select_wallpaper_and_apply(idx);
                    })
                    .child(
                        row()
                            .w_full()
                            .h(34.0)
                            .radius(6.0)
                            .gradient(swatch_top, swatch_bot)
                            .px(8.0)
                            .center_y()
                            .justify_between()
                            .child(
                                el()
                                    .px(6.0)
                                    .py(2.0)
                                    .radius(4.0)
                                    .fill(Color::BLACK.alpha(0.45))
                                    .child(
                                        text(item.source.badge())
                                            .font(TextStyle::new(8.5, 700.0))
                                            .color(Color::WHITE)
                                            .a11y_hidden(),
                                    ),
                            )
                            .child(
                                text(if is_active { "ACTIVE" } else { "SWITCH" })
                                    .font(TextStyle::new(8.5, 700.0))
                                    .color(Color::WHITE.alpha(0.9))
                                    .a11y_hidden(),
                            ),
                    )
                    .child(
                        text(item.name.as_str())
                            .font(TextStyle::new(11.5, 650.0))
                            .color(p.t.text)
                            .truncate()
                            .a11y_hidden(),
                    )
                    .child(
                        text(item.subtitle.as_str())
                            .font(TextStyle::new(9.5, 450.0))
                            .color(p.t.text_secondary)
                            .truncate()
                            .a11y_hidden(),
                    ),
            );
        }
        grid = grid.child(r);
    }

    col()
        .key("tab-wallpapers-content")
        .w_full()
        .gap(12.0)
        .pb(12.0)
        .child(section_card(
            p,
            "sec-wallpaper-transitions",
            "Linux-Style Smooth Transition Engine (swww / hyprpaper)",
            [
                setting_row(
                    p,
                    "row-wp-transition",
                    "Transition Choreography",
                    Some("Interpolates shaders, GIFs & MP4 videos on the GPU"),
                    None,
                    transition_segmented(p, s.wallpaper.transition_style),
                ),
                setting_row(
                    p,
                    "row-wp-import",
                    "Import Live Wallpaper (.MP4 / .GIF / Image)",
                    Some("Or drag and drop any media file directly onto the stage"),
                    None,
                    el()
                        .key("btn-import-wallpaper")
                        .role("button")
                        .label("Browse Media (.MP4 / .GIF / Image)")
                        .focusable(true)
                        .px(14.0)
                        .h(28.0)
                        .radius(radius::MD)
                        .fill(p.accent)
                        .hover(p.accent.alpha(0.88))
                        .press(p.accent.alpha(0.76))
                        .press_scale(0.97)
                        .center()
                        .on_press(|s: &mut AppState| {
                            if let Some(path) = open_wallpaper_file_dialog() {
                                s.import_wallpaper_file(path);
                            }
                        })
                        .child(
                            text("Browse .MP4 / .GIF / Image...")
                                .font(TextStyle::new(11.0, 650.0))
                                .color(Color::WHITE)
                                .a11y_hidden(),
                        ),
                ),
            ],
        ))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text("Wallpaper Catalog (Click any card for smooth transition)")
                        .font(type_::SECTION)
                        .color(p.t.text_secondary)
                        .ml(space::S2),
                )
                .child(grid),
        )
}

// ============================================================================
// TAB 4: BACKGROUND DAEMON & SYSTEM SHELL
// ============================================================================

fn tab_daemon_view(s: &AppState, p: Paint) -> El {
    let cfg = &s.taskbar.config;
    let spec = cfg.to_win32_spec();
    let abgr = spec.tint.to_abgr_u32();
    let report_line = s
        .taskbar
        .last_report()
        .map(|r| r.summary.as_str())
        .unwrap_or("Ready");

    col()
        .key("tab-daemon-content")
        .w_full()
        .gap(12.0)
        .pb(12.0)
        .child(section_card(
            p,
            "sec-daemon-lifecycle",
            "Background Service & Windows 11 24H2 Shell Hooks",
            [
                toggle_row(
                    p,
                    "toggle-keep-bg",
                    "Keep Running in Background When Window Closes",
                    Some("Closing Studio hides to background; re-run run-studio.bat to reopen"),
                    s.keep_running_in_bg,
                    |s| s.keep_running_in_bg = !s.keep_running_in_bg,
                ),
                toggle_row(
                    p,
                    "toggle-enforcer",
                    "Continuous 150ms Windows 11 24H2 Enforcer",
                    Some("Prevents Explorer redraws from resetting Taskbar & Start Menu glass"),
                    s.continuous_enforcer,
                    |s| {
                        s.continuous_enforcer = !s.continuous_enforcer;
                        s.apply_all();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-border",
                    "Specular Top Border (DWMWA_BORDER_COLOR)",
                    Some("Highlights taskbar and Start Menu rim with accent color"),
                    cfg.show_border,
                    |s| {
                        s.taskbar.config.show_border = !s.taskbar.config.show_border;
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-secondary",
                    "Style Secondary Monitors (Shell_SecondaryTrayWnd)",
                    Some("Apply Liquid Glass & rounded geometry across all displays"),
                    cfg.secondary_monitors,
                    |s| {
                        s.taskbar.config.secondary_monitors = !s.taskbar.config.secondary_monitors;
                        s.trigger_apply_if_auto();
                    },
                ),
                toggle_row(
                    p,
                    "toggle-auto-apply",
                    "Live Auto-Apply Changes",
                    Some("Stream slider and preset adjustments directly to Windows shell"),
                    cfg.auto_apply,
                    |s| {
                        s.taskbar.config.auto_apply = !s.taskbar.config.auto_apply;
                        s.trigger_apply_if_auto();
                    },
                ),
            ],
        ))
        .child(
            col()
                .key("telemetry-card")
                .w_full()
                .padding(14.0)
                .radius(radius::LG)
                .fill(p.t.card)
                .border(p.hair, p.t.card_border)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text("Live Win32 / DWM & Hardware Telemetry")
                                .font(TextStyle::new(12.0, 650.0))
                                .color(p.t.text),
                        )
                        .child(
                            row()
                                .gap(8.0)
                                .child(
                                    el()
                                        .key("btn-hide-bg")
                                        .role("button")
                                        .label("Hide to Background")
                                        .focusable(true)
                                        .px(10.0)
                                        .h(26.0)
                                        .radius(radius::SM)
                                        .fill(p.t.bg)
                                        .border(p.hair, p.t.card_border)
                                        .hover(p.t.hover)
                                        .center()
                                        .on_press_tx(|_: &mut AppState, tx| tx.close_window())
                                        .child(
                                            text("Hide to Background")
                                                .font(TextStyle::new(10.5, 550.0))
                                                .color(p.t.text)
                                                .a11y_hidden(),
                                        ),
                                )
                                .child(
                                    el()
                                        .key("btn-quit-daemon")
                                        .role("button")
                                        .label("Quit Daemon")
                                        .focusable(true)
                                        .px(10.0)
                                        .h(26.0)
                                        .radius(radius::SM)
                                        .fill(oklch(0.55, 0.18, 25.0).alpha(0.2))
                                        .border(p.hair, oklch(0.65, 0.18, 25.0).alpha(0.5))
                                        .hover(oklch(0.55, 0.18, 25.0).alpha(0.35))
                                        .center()
                                        .on_press_tx(|s: &mut AppState, tx| {
                                            s.reset_all();
                                            tx.quit();
                                        })
                                        .child(
                                            text("Quit Daemon")
                                                .font(TextStyle::new(10.5, 600.0))
                                                .color(oklch(0.75, 0.16, 25.0))
                                                .a11y_hidden(),
                                        ),
                                ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(
                            text(format!(
                                "WCA: {:?} · Liquid Glass: {}",
                                spec.accent_state,
                                if spec.liquid_glass_mode { "ON" } else { "OFF" }
                            ))
                            .font(TextStyle::new(11.0, 500.0))
                            .color(p.t.text_secondary),
                        )
                        .child(
                            text(format!(
                                "ABGR: 0x{:08X} · Applies: {}",
                                abgr, s.taskbar.apply_count
                            ))
                            .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                            .color(p.t.text_secondary),
                        ),
                )
                .child(
                    text("CPU 99% · RAM 99.9/99 GB (99%)")
                        .key("telemetry-live-cpu-ram")
                        .live_text(&s.widgets.cpu_ram_detailed)
                        .font(TextStyle::new(11.0, 550.0).features("'tnum' 1"))
                        .color(p.accent),
                )
                .child(
                    text(report_line)
                        .key("telemetry-summary")
                        .font(TextStyle::new(10.5, 450.0))
                        .color(p.t.text)
                        .truncate(),
                ),
        )
}

// ============================================================================
// REUSABLE DESIGN-SYSTEM CONTROLS & OVERLAY BAR VIEW
// ============================================================================

pub fn overlay_bar_view(s: &OverlayState, _: &mut Cx<OverlayState>) -> El {
    let cfg = &s.config;
    let accent = oklch(0.72, 0.16, cfg.accent().oklch_hue);
    let sigma = cfg.backdrop.effective_blur_sigma(cfg.blur_sigma).max(10.0);
    let fill = rgba_to_rune(cfg.resolved_tint_rgba()).alpha(cfg.tint_opacity.clamp(0.48, 0.90));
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

pub fn live_mini_meter(bar_rect: &Live<[f32; 4]>, fill_color: Color) -> El {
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
                .size(21.0, 21.0)
                .radius(6.0)
                .fill(color)
                .border(0.5, Color::WHITE.alpha(0.4)),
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

fn section_card<const N: usize>(p: Paint, key: &str, title: &str, rows: [El; N]) -> El {
    let mut card = col()
        .key("card")
        .w_full()
        .padding(space::S1)
        .fill(p.t.card)
        .radius(radius::LG)
        .border(p.hair, p.t.card_border)
        .shadow(1.0, 2.0, p.t.shadow)
        .shadow(4.0, 14.0, p.t.shadow_soft);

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
        .gap(4.0)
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
                    .font(TextStyle::new(10.5, 450.0))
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
        .h(40.0)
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
    setting_row(
        p,
        key,
        label,
        subtitle,
        Some(flip),
        switch_control(p, on).a11y_hidden(),
    )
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
    let (w, h, pad) = (192.0, 26.0, 2.0);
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
                        .font(TextStyle::new(11.0, if selected { 600.0 } else { 450.0 }))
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
    let (w, h, pad) = (352.0, 28.0, 2.0);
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
                    s.taskbar.config.backdrop = kind;
                    s.taskbar.config.glass.enabled = kind == BackdropKind::LiquidGlass;
                    s.taskbar.mark_custom_edit();
                    s.trigger_apply_if_auto();
                })
                .child(
                    text(name)
                        .font(TextStyle::new(10.0, if selected { 650.0 } else { 450.0 }))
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

fn xaml_hook_controls(p: Paint, style_start_menu: bool) -> El {
    row()
        .key("xaml-hook-controls")
        .gap(8.0)
        .center_y()
        .child(
            el()
                .key("btn-toggle-start-target")
                .role("button")
                .label(if style_start_menu {
                    "Target: Taskbar + Start Menu"
                } else {
                    "Target: Taskbar Only"
                })
                .focusable(true)
                .px(10.0)
                .h(26.0)
                .radius(radius::SM)
                .fill(p.accent.alpha(if style_start_menu { 0.22 } else { 0.10 }))
                .border(p.hair, p.accent.alpha(0.6))
                .hover(p.t.hover)
                .press_scale(0.97)
                .center()
                .on_press(|s: &mut AppState| {
                    s.taskbar.config.glass.style_start_menu =
                        !s.taskbar.config.glass.style_start_menu;
                    s.trigger_apply_if_auto();
                })
                .child(
                    text(if style_start_menu {
                        "Target: Taskbar + Start Menu"
                    } else {
                        "Target: Taskbar Only"
                    })
                    .font(TextStyle::new(10.5, 600.0))
                    .color(p.t.text)
                    .a11y_hidden(),
                ),
        )
        .child(
            el()
                .key("btn-reinject-xaml")
                .role("button")
                .label("Re-inject XAML Hook")
                .focusable(true)
                .px(10.0)
                .h(26.0)
                .radius(radius::SM)
                .fill(p.t.control_track)
                .border(p.hair, p.t.card_border)
                .hover(p.t.hover)
                .press_scale(0.97)
                .center()
                .on_press(|s: &mut AppState| {
                    lappy_win32::force_reinject_xaml_hooks();
                    s.apply_all();
                })
                .child(
                    text("Re-inject XAML Hook")
                        .font(TextStyle::new(10.5, 600.0))
                        .color(p.accent)
                        .a11y_hidden(),
                ),
        )
}

fn transition_segmented(p: Paint, current: TransitionStyle) -> El {
    let (w, h, pad) = (284.0, 28.0, 2.0);
    let count = TransitionStyle::ALL.len() as f32;
    let seg = (w - 2.0 * pad) / count;
    let idx = TransitionStyle::ALL
        .iter()
        .position(|t| *t == current)
        .unwrap_or(0);
    let mut segs = row().key("segments");
    for (i, style) in TransitionStyle::ALL.into_iter().enumerate() {
        let selected = i == idx;
        let name = style.label();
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
                    s.wallpaper.transition_style = style;
                })
                .child(
                    text(name)
                        .font(TextStyle::new(10.5, if selected { 600.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("transition-segmented")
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
                    s.taskbar.config.accent_index = i;
                    s.taskbar.mark_custom_edit();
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
    let (w, h, k, bar) = (196.0, 22.0, 16.0, 4.0);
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
            el().w(48.0).child(
                text(readout)
                    .key("value")
                    .font(TextStyle::new(11.5, 550.0).features("'tnum' 1"))
                    .color(p.t.text_secondary)
                    .a11y_hidden(),
            ),
        )
}
