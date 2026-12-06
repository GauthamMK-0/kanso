//! Clean, two-pane **LappyTools Studio** window for the Replacement Taskbar,
//! inspired by macOS System Settings, Linear, Raycast, and Fluent 2 with live `rune-fx` previews.

use lappy_taskbar::{BarLayout, BarPosition, BarTheme, GlassStyle};
use lappy_win32::{hotkeys, shell};
use rune::tok::{self, Theme, motion, radius};
use rune::{Color, Cx, Drag, El, Phase, ScrollSpec, TextStyle, col, el, oklch, row, text};

use crate::bar_ui::render_static_preview_strip;
use crate::state::{SettingsState, SettingsTab};

#[derive(Clone, Copy)]
struct Paint {
    t: Theme,
    accent: Color,
    dark: bool,
    hair: f32,
}

impl Paint {
    fn from_state(s: &SettingsState, cx: &mut Cx<SettingsState>) -> Self {
        let dark = s.config.theme != BarTheme::DaylightGlass;
        let hue = s.config.theme.palette().accent_hue;
        Self {
            t: tok::theme(dark),
            accent: oklch(if dark { 0.74 } else { 0.56 }, 0.16, hue),
            dark,
            hair: 1.0 / cx.env().scale.max(1.0),
        }
    }

    fn sidebar_bg(self) -> Color {
        if self.dark {
            oklch(0.145, 0.006, 255.0)
        } else {
            oklch(0.955, 0.004, 240.0)
        }
    }

    fn nav_active_bg(self) -> Color {
        if self.dark {
            Color::WHITE.alpha(0.085)
        } else {
            Color::BLACK.alpha(0.065)
        }
    }

    fn pill_bg(self) -> Color {
        if self.dark {
            Color::WHITE.alpha(0.055)
        } else {
            Color::BLACK.alpha(0.045)
        }
    }

    fn keycap_bg(self) -> Color {
        if self.dark {
            oklch(0.24, 0.008, 255.0)
        } else {
            Color::WHITE
        }
    }

    fn keycap_border(self) -> Color {
        if self.dark {
            Color::WHITE.alpha(0.16)
        } else {
            Color::BLACK.alpha(0.14)
        }
    }

    fn status_ok(self) -> Color {
        if self.dark {
            oklch(0.75, 0.16, 152.0)
        } else {
            oklch(0.52, 0.16, 152.0)
        }
    }

    fn danger_bg(self) -> Color {
        oklch(0.56, 0.18, 25.0).alpha(if self.dark { 0.16 } else { 0.10 })
    }

    fn danger_hover(self) -> Color {
        oklch(0.56, 0.18, 25.0).alpha(if self.dark { 0.28 } else { 0.18 })
    }

    fn danger_border(self) -> Color {
        oklch(0.64, 0.17, 25.0).alpha(if self.dark { 0.45 } else { 0.35 })
    }

    fn danger_text(self) -> Color {
        if self.dark {
            oklch(0.82, 0.13, 25.0)
        } else {
            oklch(0.48, 0.19, 25.0)
        }
    }
}

/// Renders the two-pane LappyTools Studio window (`940 × 640 pt`).
pub fn settings_view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    let p = Paint::from_state(s, cx);

    row()
        .key("settings-window")
        .w_full()
        .h_full()
        .fill(p.t.bg)
        .child(build_sidebar(s, p))
        .child(el().w(p.hair).h_full().fill(p.t.separator))
        .child(build_detail_pane(s, p))
}

fn build_sidebar(s: &SettingsState, p: Paint) -> El {
    let brand_header = row()
        .key("studio-brand")
        .w_full()
        .px(16.0)
        .py(15.0)
        .gap(10.0)
        .center_y()
        .child(brand_mark(p))
        .child(
            col()
                .gap(1.0)
                .child(
                    text("LappyTools")
                        .font(TextStyle::new(13.5, 680.0))
                        .color(p.t.text),
                )
                .child(
                    text("Studio · v0.3")
                        .font(TextStyle::new(9.5, 500.0))
                        .color(p.t.text_secondary),
                ),
        );

    let taskbar_group = nav_group(p, "TASKBAR", &SettingsTab::TASKBAR_GROUP, s.active_tab);
    let workspace_group = nav_group(p, "WORKSPACE", &SettingsTab::WORKSPACE_GROUP, s.active_tab);

    let future_hint = col()
        .w_full()
        .px(14.0)
        .py(8.0)
        .gap(6.0)
        .child(el().w_full().h(p.hair).fill(p.t.separator))
        .child(
            col()
                .px(2.0)
                .gap(1.5)
                .child(
                    text("Extensible Studio Shell")
                        .font(TextStyle::new(10.0, 560.0))
                        .color(p.t.text_secondary),
                )
                .child(
                    text("Taskbar active · Modular workspace")
                        .font(TextStyle::new(9.0, 450.0))
                        .color(p.t.text_secondary.alpha(0.75))
                        .truncate(),
                ),
        );

    let sidebar_footer = col()
        .key("sidebar-footer")
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(radius::MD)
                .fill(p.pill_bg())
                .border(p.hair, p.t.card_border)
                .justify_between()
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(6.0, 6.0).radius(3.0).fill(p.status_ok()))
                        .child(
                            text("Zero Registry")
                                .font(TextStyle::new(10.0, 580.0))
                                .color(p.t.text),
                        ),
                )
                .child(
                    text("In-Memory")
                        .font(TextStyle::new(9.5, 500.0))
                        .color(p.t.text_secondary),
                ),
        )
        .child(
            el().key("btn-restore-quit")
                .role("button")
                .label("Restore Windows Taskbar & Quit")
                .focusable(true)
                .w_full()
                .h(32.0)
                .radius(radius::MD)
                .fill(p.danger_bg())
                .border(p.hair, p.danger_border())
                .hover(p.danger_hover())
                .motion(motion::SNAPPY)
                .center()
                .on_press_tx(|_: &mut SettingsState, tx| {
                    hotkeys::stop_win_number_hook();
                    shell::restore_native_taskbar_now();
                    tx.quit();
                })
                .child(
                    text("Restore Taskbar & Quit")
                        .font(TextStyle::new(11.0, 620.0))
                        .color(p.danger_text())
                        .a11y_hidden(),
                ),
        );

    col()
        .key("studio-sidebar")
        .w(216.0)
        .h_full()
        .fill(p.sidebar_bg())
        .child(brand_header)
        .child(
            el().w_full()
                .px(14.0)
                .child(el().w_full().h(p.hair).fill(p.t.separator)),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(10.0)
                .py(14.0)
                .gap(16.0)
                .child(taskbar_group)
                .child(workspace_group),
        )
        .child(future_hint)
        .child(sidebar_footer)
}

fn brand_mark(p: Paint) -> El {
    let pane = if p.dark {
        Color::WHITE.alpha(0.92)
    } else {
        Color::WHITE.alpha(0.96)
    };
    el().size(28.0, 28.0)
        .radius(8.0)
        .gradient(
            p.accent,
            oklch(if p.dark { 0.52 } else { 0.44 }, 0.17, 240.0),
        )
        .border(p.hair, Color::WHITE.alpha(0.32))
        .center()
        .child(
            col()
                .gap(2.5)
                .child(
                    row()
                        .gap(2.5)
                        .child(el().size(5.5, 5.5).radius(1.5).fill(pane))
                        .child(el().size(5.5, 5.5).radius(1.5).fill(pane.alpha(0.72))),
                )
                .child(
                    row()
                        .gap(2.5)
                        .child(el().size(5.5, 5.5).radius(1.5).fill(pane.alpha(0.72)))
                        .child(el().size(5.5, 5.5).radius(1.5).fill(pane)),
                ),
        )
}

fn nav_group(p: Paint, title: &str, tabs: &[SettingsTab], active: SettingsTab) -> El {
    let mut group = col().w_full().gap(4.0).child(
        el().px(10.0).py(2.0).child(
            text(title)
                .font(TextStyle::new(9.5, 650.0))
                .color(p.t.text_secondary.alpha(0.78)),
        ),
    );

    for &tab in tabs {
        group = group.child(nav_item(p, tab, tab == active));
    }
    group
}

fn nav_item(p: Paint, tab: SettingsTab, selected: bool) -> El {
    let icon_color = if selected {
        p.t.text
    } else {
        p.t.text_secondary
    };

    row()
        .key(tab.id())
        .role("tab")
        .label(tab.label())
        .checked(selected)
        .focusable(true)
        .w_full()
        .h(33.0)
        .px(10.0)
        .radius(radius::MD)
        .fill(if selected {
            p.nav_active_bg()
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected {
            p.nav_active_bg()
        } else {
            p.t.hover
        })
        .motion(motion::SNAPPY)
        .center_y()
        .gap(9.0)
        .on_press(move |s: &mut SettingsState| {
            s.active_tab = tab;
        })
        .child(
            el().size(3.0, 14.0).radius(1.5).fill(if selected {
                p.accent
            } else {
                Color::TRANSPARENT
            }),
        )
        .child(nav_glyph(tab, icon_color).a11y_hidden())
        .child(
            text(tab.label())
                .font(TextStyle::new(11.5, if selected { 620.0 } else { 490.0 }))
                .color(if selected {
                    p.t.text
                } else {
                    p.t.text_secondary
                })
                .a11y_hidden(),
        )
}

fn nav_glyph(tab: SettingsTab, c: Color) -> El {
    match tab {
        SettingsTab::Appearance => el()
            .size(15.0, 15.0)
            .center()
            .child(
                el().size(10.0, 7.5)
                    .radius(2.2)
                    .border(1.2, c.alpha(0.65))
                    .absolute(1.5, 2.0),
            )
            .child(
                el().size(10.0, 7.5)
                    .radius(2.2)
                    .fill(c.alpha(0.24))
                    .border(1.2, c)
                    .absolute(3.5, 5.5),
            ),
        SettingsTab::Dimensions => el()
            .size(15.0, 15.0)
            .center()
            .child(
                col()
                    .gap(2.5)
                    .center()
                    .child(el().size(12.0, 5.5).radius(2.0).border(1.2, c))
                    .child(el().size(10.0, 1.5).radius(0.75).fill(c.alpha(0.75))),
            ),
        SettingsTab::ShellPrivacy => el().size(15.0, 15.0).center().child(
            el().size(11.5, 11.5)
                .radius(3.2)
                .border(1.2, c)
                .center()
                .child(el().size(4.5, 4.5).radius(2.25).fill(c.alpha(0.85))),
        ),
        SettingsTab::Shortcuts => el().size(15.0, 15.0).center().child(
            el().size(12.0, 10.0)
                .radius(2.8)
                .border(1.2, c)
                .center()
                .child(
                    row()
                        .gap(1.5)
                        .child(el().size(2.2, 2.2).radius(1.1).fill(c))
                        .child(el().size(4.0, 2.2).radius(1.1).fill(c.alpha(0.78))),
                ),
        ),
        SettingsTab::Diagnostics => el().size(15.0, 15.0).center().child(
            row()
                .gap(2.0)
                .center_y()
                .child(el().size(2.5, 6.0).radius(1.2).fill(c.alpha(0.72)))
                .child(el().size(2.5, 11.0).radius(1.2).fill(c))
                .child(el().size(2.5, 8.0).radius(1.2).fill(c.alpha(0.82))),
        ),
    }
}

fn build_detail_pane(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;
    let tab = s.active_tab;

    let page_header = row()
        .key("page-header")
        .w_full()
        .px(24.0)
        .py(15.0)
        .justify_between()
        .center_y()
        .child(
            col()
                .gap(2.0)
                .child(
                    text(tab.label())
                        .font(TextStyle::new(18.0, 680.0))
                        .color(p.t.text),
                )
                .child(
                    text(tab.subtitle())
                        .font(TextStyle::new(10.5, 450.0))
                        .color(p.t.text_secondary),
                ),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .h(26.0)
                        .px(10.0)
                        .radius(13.0)
                        .fill(p.pill_bg())
                        .border(p.hair, p.accent.alpha(0.32))
                        .center_y()
                        .gap(6.0)
                        .child(el().size(5.5, 5.5).radius(2.75).fill(p.accent))
                        .child(
                            text(format!(
                                "{} · {}",
                                cfg.layout.label(),
                                cfg.glass_style.label()
                            ))
                            .font(TextStyle::new(10.0, 580.0))
                            .color(p.t.text),
                        ),
                )
                .child(
                    el().key("btn-hide-settings")
                        .role("button")
                        .label("Keep Taskbar Running & Close Settings")
                        .focusable(true)
                        .px(12.0)
                        .h(28.0)
                        .radius(radius::MD)
                        .fill(p.t.card)
                        .border(p.hair, p.t.card_border)
                        .hover(p.t.hover)
                        .motion(motion::SNAPPY)
                        .center()
                        .on_press_tx(|_: &mut SettingsState, tx| tx.close_window())
                        .child(
                            text("Close Settings")
                                .font(TextStyle::new(10.5, 560.0))
                                .color(p.t.text)
                                .a11y_hidden(),
                        ),
                ),
        );

    let page_body = match tab {
        SettingsTab::Appearance => build_appearance_page(s, p),
        SettingsTab::Dimensions => build_dimensions_page(s, p),
        SettingsTab::ShellPrivacy => build_shell_page(s, p),
        SettingsTab::Shortcuts => build_shortcuts_page(s, p),
        SettingsTab::Diagnostics => build_diagnostics_page(s, p),
    };

    let footer = col()
        .key("settings-footer")
        .w_full()
        .child(el().w_full().h(p.hair).fill(p.t.separator))
        .child(
            row()
                .w_full()
                .h(30.0)
                .px(24.0)
                .justify_between()
                .center_y()
                .child(
                    text(&s.status_line)
                        .key("status-line")
                        .font(TextStyle::new(10.0, 500.0))
                        .color(p.t.text_secondary)
                        .truncate(),
                )
                .child(
                    text("In-Memory · Zero Registry Writes")
                        .font(TextStyle::new(10.0, 500.0))
                        .color(p.t.text_secondary.alpha(0.8)),
                ),
        );

    col()
        .key("detail-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(page_header)
        .child(
            el().w_full()
                .px(24.0)
                .child(el().w_full().h(p.hair).fill(p.t.separator)),
        )
        .child(
            col()
                .key("settings-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .px(24.0)
                .py(14.0)
                .gap(14.0)
                .child(page_body),
        )
        .child(footer)
}

fn build_preview_stage(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;
    let hue = cfg.theme.palette().accent_hue;
    let light_preview = cfg.theme == BarTheme::DaylightGlass;

    let stage_wallpaper = if light_preview {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .gradient(
                oklch(0.91, 0.04, hue),
                oklch(0.84, 0.05, (hue + 55.0) % 360.0),
            )
            .child(
                el().size(210.0, 120.0)
                    .radius(60.0)
                    .pin(Some(22.0), Some(-16.0), None, None)
                    .fill(oklch(0.83, 0.14, (hue + 320.0) % 360.0).alpha(0.55)),
            )
            .child(
                el().size(250.0, 115.0)
                    .radius(58.0)
                    .pin(Some(220.0), Some(24.0), None, None)
                    .fill(oklch(0.85, 0.13, (hue + 145.0) % 360.0).alpha(0.52)),
            )
            .child(
                el().size(210.0, 120.0)
                    .radius(60.0)
                    .pin(None, Some(-10.0), Some(28.0), None)
                    .fill(oklch(0.84, 0.14, (hue + 40.0) % 360.0).alpha(0.58)),
            )
            .inert()
    } else {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .gradient(
                oklch(0.28, 0.11, hue),
                oklch(0.16, 0.09, (hue + 65.0) % 360.0),
            )
            .child(
                el().size(200.0, 120.0)
                    .radius(60.0)
                    .pin(Some(24.0), Some(-12.0), None, None)
                    .fill(oklch(0.68, 0.22, (hue + 320.0) % 360.0).alpha(0.52)),
            )
            .child(
                el().size(240.0, 110.0)
                    .radius(55.0)
                    .pin(Some(230.0), Some(28.0), None, None)
                    .fill(oklch(0.72, 0.20, (hue + 145.0) % 360.0).alpha(0.48)),
            )
            .child(
                el().size(210.0, 120.0)
                    .radius(60.0)
                    .pin(None, Some(-6.0), Some(30.0), None)
                    .fill(oklch(0.66, 0.21, (hue + 45.0) % 360.0).alpha(0.55)),
            )
            .inert()
    };

    let readout_fg = if light_preview {
        oklch(0.26, 0.03, 240.0).alpha(0.88)
    } else {
        Color::WHITE.alpha(0.88)
    };
    let badge_fg = if light_preview {
        oklch(0.45, 0.17, hue)
    } else {
        p.accent
    };

    let meta_row = |prefix: &str| {
        row()
            .w_full()
            .px(4.0)
            .justify_between()
            .child(
                text(format!(
                    "{}{} · Frost {:.0}% · Refraction {:.0}%",
                    prefix,
                    cfg.glass_style.label(),
                    cfg.glass_frost * 100.0,
                    cfg.glass_refraction * 100.0
                ))
                .font(TextStyle::new(10.0, 620.0))
                .color(readout_fg),
            )
            .child(
                text(cfg.layout.label())
                    .font(TextStyle::new(10.0, 650.0))
                    .color(badge_fg),
            )
    };

    el().key("preview-stage")
        .w_full()
        .h(112.0)
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .border(p.hair, p.t.card_border)
        .child(stage_wallpaper)
        .child(
            col()
                .w_full()
                .h_full()
                .justify_between()
                .padding(10.0)
                .child(if cfg.position == BarPosition::Top {
                    render_static_preview_strip(cfg, &s.preview_entries, &s.telemetry)
                } else {
                    meta_row("Bottom Docked · ")
                })
                .child(if cfg.position == BarPosition::Bottom {
                    render_static_preview_strip(cfg, &s.preview_entries, &s.telemetry)
                } else {
                    meta_row("Top Docked · ")
                }),
        )
}

fn build_appearance_page(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;

    let layout_section = section_card(
        p,
        "sec-appearance",
        "LAYOUT & THEME",
        [
            setting_row(
                p,
                "row-layout",
                "Layout Mode",
                Some("Split Islands, Floating Dock, or edge-to-edge Full Bar"),
                None,
                layout_segmented(p, cfg.layout),
            ),
            setting_row(
                p,
                "row-theme",
                "Visual Theme",
                Some("Glass tint & foreground palette"),
                None,
                theme_segmented(p, cfg.theme),
            ),
            setting_row(
                p,
                "row-position",
                "Screen Edge",
                Some("Anchor replacement taskbar to Bottom or Top"),
                None,
                position_segmented(p, cfg.position),
            ),
        ],
    );

    let glass_section = section_card(
        p,
        "sec-glass",
        "LIQUID & FROZEN GLASS (RUNE-FX)",
        [
            setting_row(
                p,
                "row-glass-style",
                "Glass Preset",
                Some("Optical bevel refraction & Kawase frosted diffusion"),
                None,
                glass_segmented(p, cfg.glass_style),
            ),
            setting_row(
                p,
                "row-glass-frost",
                "Frozen Glass Frost",
                Some("Surface diffusion & translucent haze intensity"),
                None,
                slider_control(
                    p,
                    "slider-frost",
                    "Glass Frost",
                    cfg.glass_frost,
                    format!("{:.0}%", cfg.glass_frost * 100.0),
                    |s, v| {
                        s.config.glass_frost = v.clamp(0.0, 1.0);
                        s.apply_config();
                    },
                ),
            ),
            setting_row(
                p,
                "row-glass-refraction",
                "Liquid Bevel & Fresnel Rim",
                Some("Curved edge lens magnification & rim highlight"),
                None,
                slider_control(
                    p,
                    "slider-refraction",
                    "Glass Refraction",
                    cfg.glass_refraction,
                    format!("{:.0}%", cfg.glass_refraction * 100.0),
                    |s, v| {
                        s.config.glass_refraction = v.clamp(0.0, 1.0);
                        s.apply_config();
                    },
                ),
            ),
        ],
    );

    col()
        .w_full()
        .gap(14.0)
        .child(build_preview_stage(s, p))
        .child(layout_section)
        .child(glass_section)
}

fn build_dimensions_page(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;

    let geometry_section = section_card(
        p,
        "sec-geometry",
        "TASKBAR GEOMETRY",
        [
            setting_row(
                p,
                "row-height",
                "Bar Height",
                Some("Vertical footprint of the floating or edge-docked bar"),
                None,
                slider_control(
                    p,
                    "slider-height",
                    "Bar Height",
                    (cfg.bar_height - 44.0) / 16.0,
                    format!("{:.0} pt", cfg.bar_height),
                    |s, v| {
                        s.config.bar_height = (44.0 + v * 16.0).round();
                        s.apply_config();
                    },
                ),
            ),
            setting_row(
                p,
                "row-radius",
                "Corner Radius",
                Some("Outer curvature; dock tiles stay concentric at radius - 6 pt"),
                None,
                slider_control(
                    p,
                    "slider-radius",
                    "Corner Radius",
                    (cfg.corner_radius - 8.0) / 16.0,
                    format!("{:.0} pt", cfg.corner_radius),
                    |s, v| {
                        s.config.corner_radius = (8.0 + v * 16.0).round();
                        s.apply_config();
                    },
                ),
            ),
            setting_row(
                p,
                "row-margin",
                "Floating Margin",
                Some("Breathing space between taskbar islands and screen edges"),
                None,
                slider_control(
                    p,
                    "slider-margin",
                    "Floating Margin",
                    cfg.margin / 16.0,
                    format!("{:.0} pt", cfg.margin),
                    |s, v| {
                        s.config.margin = (v * 16.0).round();
                        s.apply_config();
                    },
                ),
            ),
        ],
    );

    let arrangement_section = section_card(
        p,
        "sec-arrangement",
        "ICON ARRANGEMENT",
        [setting_row(
            p,
            "row-icon-order",
            "Custom Icon Order",
            Some("Drag taskbar icons horizontally; saved locally in %LOCALAPPDATA%"),
            None,
            action_button(
                p,
                "btn-reset-order",
                "Reset Order",
                "Reset custom taskbar icon order",
                |s| s.reset_custom_icon_order(),
            ),
        )],
    );

    col()
        .w_full()
        .gap(14.0)
        .child(build_preview_stage(s, p))
        .child(geometry_section)
        .child(arrangement_section)
}

fn build_shell_page(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;

    let integration_section = section_card(
        p,
        "sec-shell",
        "WINDOWS 11 SHELL INTEGRATION",
        [
            toggle_row(
                p,
                "toggle-hide-native",
                "Hide Native Windows Taskbar (In-Memory)",
                Some("Hides Shell_TrayWnd while running; restored automatically on quit"),
                cfg.hide_native_taskbar,
                |s| {
                    s.config.hide_native_taskbar = !s.config.hide_native_taskbar;
                    s.apply_config();
                },
            ),
            toggle_row(
                p,
                "toggle-work-area",
                "Reserve Screen Work Area (SPI_SETWORKAREA)",
                Some("Prevents maximized windows from covering the replacement taskbar"),
                cfg.reserve_work_area,
                |s| {
                    s.config.reserve_work_area = !s.config.reserve_work_area;
                    s.apply_config();
                },
            ),
            toggle_row(
                p,
                "toggle-auto-hide",
                "Auto-Hide Floating Taskbar",
                Some("Slides off-screen until pointer hits screen edge or Start opens"),
                cfg.auto_hide,
                |s| {
                    s.config.auto_hide = !s.config.auto_hide;
                    s.apply_config();
                },
            ),
        ],
    );

    let content_section = section_card(
        p,
        "sec-content",
        "TASKBAR CONTENT & TELEMETRY",
        [
            toggle_row(
                p,
                "toggle-pinned",
                "Show Pinned Windows Taskbar Apps",
                Some("Merges your pinned apps cleanly with live open desktop windows"),
                cfg.show_pinned_apps,
                |s| {
                    s.config.show_pinned_apps = !s.config.show_pinned_apps;
                    s.apply_config();
                },
            ),
            toggle_row(
                p,
                "toggle-metrics",
                "Show CPU / RAM Telemetry Pill",
                Some("Displays live CPU & memory load next to battery and clock"),
                cfg.show_system_metrics,
                |s| {
                    s.config.show_system_metrics = !s.config.show_system_metrics;
                    s.apply_config();
                },
            ),
        ],
    );

    let privacy_section = section_card(
        p,
        "sec-privacy",
        "SCREEN CAPTURE & PRIVACY",
        [toggle_row(
            p,
            "toggle-hide-screenshots",
            "Hide Taskbar in Screenshots",
            Some("Uses WDA_EXCLUDEFROMCAPTURE so bar vanishes from screenshots & streams"),
            cfg.hide_in_screenshots,
            |s| {
                s.config.hide_in_screenshots = !s.config.hide_in_screenshots;
                s.apply_config();
            },
        )],
    );

    col()
        .w_full()
        .gap(14.0)
        .child(integration_section)
        .child(content_section)
        .child(privacy_section)
}

fn build_shortcuts_page(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;

    let hook_section = section_card(
        p,
        "sec-hotkeys",
        "GLOBAL KEYBOARD HOOK",
        [toggle_row(
            p,
            "toggle-win-shortcuts",
            "Win + 1..0 Taskbar Shortcuts",
            Some("Intercepts Win+1..0 via WH_KEYBOARD_LL; unhooked automatically on quit"),
            cfg.enable_win_number_shortcuts,
            |s| {
                s.config.enable_win_number_shortcuts = !s.config.enable_win_number_shortcuts;
                s.apply_config();
            },
        )],
    );

    let reference_section = section_card(
        p,
        "sec-shortcut-ref",
        "KEYBOARD & GESTURE REFERENCE",
        [
            setting_row(
                p,
                "ref-slot-focus",
                "Focus, Cycle, or Launch Slot 1..10",
                Some("Cycles multi-window groups, toggles minimize on single windows"),
                None,
                keycap_combo(p, &["Win", "1 .. 0"]),
            ),
            setting_row(
                p,
                "ref-slot-new",
                "Launch New App Instance",
                Some("Opens a fresh window for the slot's shortcut or executable"),
                None,
                keycap_combo(p, &["Win", "Shift", "1 .. 0"]),
            ),
            setting_row(
                p,
                "ref-drag-reorder",
                "Reorder Taskbar Icons",
                Some("Drag any icon horizontally >= 6 pt or right-click for Move Left/Right"),
                None,
                readout_pill(p, "Drag Any Tile"),
            ),
            setting_row(
                p,
                "ref-context-menu",
                "Quick Bar & Privacy Actions",
                Some("Toggle Auto-Hide, Screenshot Privacy, Layout, or Settings anytime"),
                None,
                readout_pill(p, "Right-Click Bar"),
            ),
        ],
    );

    col()
        .w_full()
        .gap(14.0)
        .child(hook_section)
        .child(reference_section)
}

fn build_diagnostics_page(s: &SettingsState, p: Paint) -> El {
    let cfg = &s.config;
    let capture_label = if cfg.hide_in_screenshots {
        "Excluded (WDA_EXCLUDEFROMCAPTURE)"
    } else {
        "Visible in Screenshots (WDA_NONE)"
    };
    let monitor_text = format!(
        "{:.0} pt wide · {:.0}% DPI",
        s.monitor_width_pt,
        s.monitor_scale * 100.0
    );

    let audit_section = section_card(
        p,
        "sec-diagnostics",
        "SAFETY & RUNTIME AUDIT",
        [
            setting_row(
                p,
                "diag-registry",
                "Windows Registry Mutations",
                Some("All taskbar hiding & work-area changes stay strictly in memory"),
                None,
                status_badge(p, "0 Writes · In-Memory", true),
            ),
            setting_row(
                p,
                "diag-monitor",
                "Primary Display Geometry",
                Some("Per-Monitor V2 DPI aware desktop dimensions"),
                None,
                readout_pill(p, &monitor_text),
            ),
            setting_row(
                p,
                "diag-capture",
                "Screen Capture Protection",
                Some("Controls backdrop streaming feedback guard & screenshot hiding"),
                None,
                readout_pill(p, capture_label),
            ),
            setting_row(
                p,
                "diag-order-file",
                "Custom Icon Order Persistence",
                Some("Plain UTF-8 list in local user AppData"),
                None,
                readout_pill(p, "%LOCALAPPDATA%\\LappyTools\\taskbar_order.txt"),
            ),
        ],
    );

    let recovery_section = section_card(
        p,
        "sec-recovery",
        "RECOVERY & MAINTENANCE",
        [
            setting_row(
                p,
                "row-reset-defaults",
                "Reset Appearance & Behavior to Defaults",
                Some("Restores Liquid Glass, Split Islands, and recommended safety toggles"),
                None,
                action_button(
                    p,
                    "btn-reset-defaults",
                    "Reset to Defaults",
                    "Reset all taskbar settings to curated defaults",
                    |s| s.reset_config_to_defaults(),
                ),
            ),
            setting_row(
                p,
                "row-restore-now",
                "Restore Native Windows Taskbar Now",
                Some("Reveals Shell_TrayWnd and resets work area while keeping Studio open"),
                None,
                action_button(
                    p,
                    "btn-restore-now",
                    "Show Native Taskbar",
                    "Restore native Windows taskbar without quitting Studio",
                    |s| {
                        s.config.hide_native_taskbar = false;
                        if !s.is_headless {
                            shell::restore_native_taskbar_now();
                        }
                        s.apply_config();
                    },
                ),
            ),
        ],
    );

    col()
        .w_full()
        .gap(14.0)
        .child(audit_section)
        .child(recovery_section)
}

fn section_card(
    p: Paint,
    key: &str,
    title: &str,
    rows: impl IntoIterator<Item = El>,
) -> El {
    let mut inner = col()
        .w_full()
        .radius(radius::LG)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border);

    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            inner = inner.child(
                el().w_full()
                    .px(14.0)
                    .child(el().w_full().h(p.hair).fill(p.t.separator)),
            );
        }
        inner = inner.child(item);
    }

    col()
        .key(key)
        .w_full()
        .gap(5.0)
        .child(
            el().px(4.0).child(
                text(title)
                    .font(TextStyle::new(10.0, 650.0))
                    .color(p.t.text_secondary),
            ),
        )
        .child(inner)
}

fn setting_row(
    p: Paint,
    key: &str,
    label: &str,
    subtitle: Option<&str>,
    on_press: Option<fn(&mut SettingsState)>,
    control: El,
) -> El {
    let row_h = if subtitle.is_some() { 44.0 } else { 38.0 };
    let label_col = if let Some(sub) = subtitle {
        col()
            .gap(1.5)
            .child(
                text(label)
                    .font(TextStyle::new(11.5, 560.0))
                    .color(p.t.text)
                    .a11y_hidden(),
            )
            .child(
                text(sub)
                    .font(TextStyle::new(9.5, 450.0))
                    .color(p.t.text_secondary)
                    .a11y_hidden(),
            )
    } else {
        col().child(
            text(label)
                .font(TextStyle::new(11.5, 560.0))
                .color(p.t.text)
                .a11y_hidden(),
        )
    };

    let mut r = row()
        .key(key)
        .w_full()
        .h(row_h)
        .px(14.0)
        .center_y()
        .justify_between()
        .gap(12.0)
        .label(label)
        .child(label_col)
        .child(control);

    if let Some(f) = on_press {
        r = r
            .hover(p.t.hover)
            .press(p.t.press)
            .focusable(true)
            .on_press(f);
    }
    r
}

fn toggle_row(
    p: Paint,
    key: &str,
    label: &str,
    subtitle: Option<&str>,
    on: bool,
    flip: fn(&mut SettingsState),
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

fn action_button(
    p: Paint,
    key: &str,
    text_label: &str,
    a11y_label: &str,
    on_press: fn(&mut SettingsState),
) -> El {
    el().key(key)
        .role("button")
        .label(a11y_label)
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .radius(radius::MD)
        .fill(p.pill_bg())
        .border(p.hair, p.t.card_border)
        .hover(p.t.hover)
        .press(p.t.press)
        .motion(motion::SNAPPY)
        .center()
        .on_press(on_press)
        .child(
            text(text_label)
                .font(TextStyle::new(10.5, 580.0))
                .color(p.t.text)
                .a11y_hidden(),
        )
}

fn keycap_combo(p: Paint, keys: &[&str]) -> El {
    let mut r = row().gap(5.0).center_y();
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            r = r.child(
                text("+")
                    .font(TextStyle::new(10.0, 500.0))
                    .color(p.t.text_secondary),
            );
        }
        r = r.child(
            el().h(24.0)
                .px(8.0)
                .radius(6.0)
                .fill(p.keycap_bg())
                .border(p.hair, p.keycap_border())
                .center()
                .child(
                    text(*k)
                        .font(TextStyle::new(10.0, 620.0).features("'tnum' 1"))
                        .color(p.t.text),
                ),
        );
    }
    r
}

fn status_badge(p: Paint, label: &str, ok: bool) -> El {
    let dot = if ok { p.status_ok() } else { p.danger_text() };
    row()
        .h(24.0)
        .px(9.0)
        .radius(12.0)
        .fill(dot.alpha(0.14))
        .border(p.hair, dot.alpha(0.35))
        .center_y()
        .gap(5.5)
        .child(el().size(5.5, 5.5).radius(2.75).fill(dot))
        .child(
            text(label)
                .font(TextStyle::new(10.0, 600.0))
                .color(if ok { p.status_ok() } else { p.danger_text() }),
        )
}

fn readout_pill(p: Paint, label: &str) -> El {
    el().h(24.0)
        .px(9.0)
        .radius(6.0)
        .fill(p.pill_bg())
        .border(p.hair, p.t.card_border)
        .center()
        .child(
            text(label)
                .font(TextStyle::new(10.0, 540.0).features("'tnum' 1"))
                .color(p.t.text_secondary),
        )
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
                .shadow(1.0, 3.0, p.t.knob_shadow),
        )
}

fn layout_segmented(p: Paint, current: BarLayout) -> El {
    let (w, h, pad) = (288.0, 27.0, 2.0);
    let seg = (w - 2.0 * pad) / 3.0;
    let idx = BarLayout::ALL
        .iter()
        .position(|x| *x == current)
        .unwrap_or(0);
    let mut segs = row();
    for (i, item) in BarLayout::ALL.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(item.id())
                .role("segment")
                .label(item.label())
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
                .on_press(move |s: &mut SettingsState| {
                    s.config.layout = item;
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.5, if selected { 650.0 } else { 450.0 }))
                        .color(if selected {
                            p.t.text
                        } else {
                            p.t.text_secondary
                        })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("layout-segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn glass_segmented(p: Paint, current: GlassStyle) -> El {
    let (w, h, pad) = (324.0, 27.0, 2.0);
    let seg = (w - 2.0 * pad) / 4.0;
    let idx = GlassStyle::ALL
        .iter()
        .position(|x| *x == current)
        .unwrap_or(0);
    let mut segs = row();
    for (i, item) in GlassStyle::ALL.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(item.id())
                .role("segment")
                .label(item.label())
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
                .on_press(move |s: &mut SettingsState| {
                    s.config.select_glass_style(item);
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.0, if selected { 650.0 } else { 450.0 }))
                        .color(if selected {
                            p.t.text
                        } else {
                            p.t.text_secondary
                        })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("glass-segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn theme_segmented(p: Paint, current: BarTheme) -> El {
    let (w, h, pad) = (292.0, 27.0, 2.0);
    let seg = (w - 2.0 * pad) / 4.0;
    let idx = BarTheme::ALL
        .iter()
        .position(|x| *x == current)
        .unwrap_or(0);
    let mut segs = row();
    for (i, item) in BarTheme::ALL.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(item.label())
                .role("segment")
                .label(item.label())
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
                .on_press_tx(move |s: &mut SettingsState, tx| {
                    s.config.theme = item;
                    tx.color_motion(motion::CALM);
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.0, if selected { 650.0 } else { 450.0 }))
                        .color(if selected {
                            p.t.text
                        } else {
                            p.t.text_secondary
                        })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("theme-segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn position_segmented(p: Paint, current: BarPosition) -> El {
    let (w, h, pad) = (160.0, 27.0, 2.0);
    let seg = (w - 2.0 * pad) / 2.0;
    let idx = BarPosition::ALL
        .iter()
        .position(|x| *x == current)
        .unwrap_or(0);
    let mut segs = row();
    for (i, item) in BarPosition::ALL.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(item.label())
                .role("segment")
                .label(item.label())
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
                .on_press(move |s: &mut SettingsState| {
                    s.config.position = item;
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.5, if selected { 650.0 } else { 450.0 }))
                        .color(if selected {
                            p.t.text
                        } else {
                            p.t.text_secondary
                        })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("position-segmented")
        .size(w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(p.t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(radius::SM)
                .fill(p.t.indicator)
                .shadow(1.0, 3.0, p.t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn slider_control(
    p: Paint,
    key: &str,
    label: &str,
    fraction: f32,
    readout: String,
    apply: fn(&mut SettingsState, f32),
) -> El {
    let v = fraction.clamp(0.0, 1.0);
    let (track_w, h, knob, bar) = (156.0, 22.0, 16.0, 4.0);
    let travel = track_w - knob;
    let to_value = move |x: f32| ((x - knob / 2.0) / travel).clamp(0.0, 1.0);
    let fill_w = (v * track_w).max(0.0);
    let knob_x = v * travel;

    let track = el()
        .key(key)
        .role("slider")
        .label(label)
        .focusable(true)
        .range_value(f64::from(v), 0.0, 1.0)
        .range_step(0.05)
        .a11y_value(readout.clone())
        .on_step(move |s: &mut SettingsState, steps, _| {
            let next = (v + steps as f32 * 0.05).clamp(0.0, 1.0);
            apply(s, next);
        })
        .size(track_w, h)
        .motion(motion::SNAPPY)
        .on_drag(move |s: &mut SettingsState, d: &mut Drag, tx| match d.phase {
            Phase::Down => {
                d.data = v;
                let k = knob / 2.0 + v * travel;
                if (d.x - k).abs() > knob / 2.0 + 2.0 {
                    apply(s, to_value(d.x));
                }
            }
            Phase::Move => {
                let k = knob / 2.0 + d.data * travel;
                let grab = if (d.start_x - k).abs() <= knob / 2.0 + 2.0 {
                    d.start_x - k
                } else {
                    0.0
                };
                apply(s, to_value(d.x - grab));
                tx.instant();
            }
            Phase::Up => {
                if d.cancelled() {
                    apply(s, d.data);
                }
            }
        })
        .child(
            el().size(track_w, bar)
                .absolute(0.0, (h - bar) / 2.0)
                .radius(2.0)
                .fill(p.t.control_track)
                .child(el().size(fill_w, bar).radius(2.0).fill(p.accent)),
        )
        .child(
            el().size(knob, knob)
                .absolute(knob_x, (h - knob) / 2.0)
                .radius(knob / 2.0)
                .fill(p.t.knob)
                .shadow(1.0, 3.0, p.t.knob_shadow),
        );

    row()
        .gap(10.0)
        .center_y()
        .child(track)
        .child(
            el().w(44.0).justify_end().child(
                text(readout)
                    .font(TextStyle::new(10.5, 550.0).features("'tnum' 1"))
                    .color(p.t.text_secondary),
            ),
        )
}
