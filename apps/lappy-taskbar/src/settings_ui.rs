//! Clean, focused Settings window for the LappyTools Seelen-style Replacement Taskbar
//! featuring live `rune-fx` Liquid Glass & Frozen Glass previews.

use lappy_taskbar::{BarLayout, BarPosition, BarTheme, GlassStyle};
use lappy_win32::shell;
use rune::tok::{self, Theme, motion, radius, space};
use rune::{Color, Cx, Drag, El, Phase, ScrollSpec, TextStyle, col, el, oklch, row, text};

use crate::bar_ui::render_static_preview_strip;
use crate::state::SettingsState;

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
            accent: oklch(0.72, 0.16, hue),
            dark,
            hair: 1.0 / cx.env().scale.max(1.0),
        }
    }
}

pub fn settings_view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    let p = Paint::from_state(s, cx);
    let cfg = &s.config;
    let hue = cfg.theme.palette().accent_hue;

    // Vibrant ambient orbs behind the preview strip so Liquid Glass bevel refraction
    // and Frozen Glass Kawase blur are immediately visible.
    let stage_wallpaper = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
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
                .pin(Some(240.0), Some(28.0), None, None)
                .fill(oklch(0.72, 0.20, (hue + 145.0) % 360.0).alpha(0.48)),
        )
        .child(
            el().size(210.0, 120.0)
                .radius(60.0)
                .pin(None, Some(-6.0), Some(30.0), None)
                .fill(oklch(0.66, 0.21, (hue + 45.0) % 360.0).alpha(0.55)),
        )
        .inert();

    let preview_stage = el()
        .key("preview-stage")
        .w_full()
        .h(108.0)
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
                    row()
                        .w_full()
                        .px(4.0)
                        .justify_between()
                        .child(
                            text(format!(
                                "{} · Frost {:.0}% · Refraction {:.0}%",
                                cfg.glass_style.label(),
                                cfg.glass_frost * 100.0,
                                cfg.glass_refraction * 100.0
                            ))
                            .font(TextStyle::new(10.5, 620.0))
                            .color(Color::WHITE.alpha(0.88)),
                        )
                        .child(
                            text(cfg.layout.label())
                                .font(TextStyle::new(10.5, 650.0))
                                .color(p.accent),
                        )
                })
                .child(if cfg.position == BarPosition::Bottom {
                    render_static_preview_strip(cfg, &s.preview_entries, &s.telemetry)
                } else {
                    row()
                        .w_full()
                        .px(4.0)
                        .justify_between()
                        .child(
                            text(format!(
                                "Top Docked · {} · Frost {:.0}%",
                                cfg.glass_style.label(),
                                cfg.glass_frost * 100.0,
                            ))
                            .font(TextStyle::new(10.5, 620.0))
                            .color(Color::WHITE.alpha(0.88)),
                        )
                        .child(
                            text(cfg.layout.label())
                                .font(TextStyle::new(10.5, 650.0))
                                .color(p.accent),
                        )
                }),
        );

    let layout_section = section_card(
        p,
        "sec-appearance",
        "Taskbar Layout, Theme & Edge",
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
        "Liquid Glass & Frozen Glass Material (rune-fx)",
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
                None,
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
                None,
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

    let geometry_section = section_card(
        p,
        "sec-geometry",
        "Dimensions",
        [
            setting_row(
                p,
                "row-height",
                "Bar Height",
                None,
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
                None,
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
                None,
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

    let shell_section = section_card(
        p,
        "sec-shell",
        "Windows 11 Shell Integration (Zero Registry Edits)",
        [
            toggle_row(
                p,
                "toggle-hide-native",
                "Hide Native Windows Taskbar (In-Memory)",
                Some("Hides Shell_TrayWnd while running; automatically restored on exit"),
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
                "toggle-pinned",
                "Show Pinned Windows Taskbar Apps",
                Some("Merges your pinned apps with live open desktop windows"),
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
            toggle_row(
                p,
                "toggle-win-shortcuts",
                "Win + 1..0 Taskbar Shortcuts",
                Some("Focus, cycle, or Shift-launch taskbar slots 1 to 10"),
                cfg.enable_win_number_shortcuts,
                |s| {
                    s.config.enable_win_number_shortcuts = !s.config.enable_win_number_shortcuts;
                    s.apply_config();
                },
            ),
            toggle_row(
                p,
                "toggle-auto-hide",
                "Auto-Hide Floating Taskbar",
                Some("Hides off-screen until your pointer approaches the screen edge"),
                cfg.auto_hide,
                |s| {
                    s.config.auto_hide = !s.config.auto_hide;
                    s.apply_config();
                },
            ),
            toggle_row(
                p,
                "toggle-hide-screenshots",
                "Hide Taskbar in Screenshots",
                Some("Excludes bar from screen captures (off = stays visible in screenshots)"),
                cfg.hide_in_screenshots,
                |s| {
                    s.config.hide_in_screenshots = !s.config.hide_in_screenshots;
                    s.apply_config();
                },
            ),
        ],
    );

    let footer = row()
        .key("settings-footer")
        .w_full()
        .justify_between()
        .center_y()
        .child(
            text(&s.status_line)
                .key("status-line")
                .font(TextStyle::new(10.5, 500.0))
                .color(p.t.text_secondary)
                .truncate(),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    el()
                        .key("btn-hide-settings")
                        .role("button")
                        .label("Keep Taskbar Running & Close Settings")
                        .focusable(true)
                        .px(12.0)
                        .h(30.0)
                        .radius(radius::SM)
                        .fill(p.t.card)
                        .border(p.hair, p.t.card_border)
                        .hover(p.t.hover)
                        .center()
                        .on_press_tx(|_: &mut SettingsState, tx| tx.close_window())
                        .child(
                            text("Close Settings")
                                .font(TextStyle::new(11.0, 550.0))
                                .color(p.t.text)
                                .a11y_hidden(),
                        ),
                )
                .child(
                    el()
                        .key("btn-restore-quit")
                        .role("button")
                        .label("Restore Windows Taskbar & Quit")
                        .focusable(true)
                        .px(12.0)
                        .h(30.0)
                        .radius(radius::SM)
                        .fill(oklch(0.54, 0.18, 25.0).alpha(0.22))
                        .border(p.hair, oklch(0.65, 0.18, 25.0).alpha(0.65))
                        .hover(oklch(0.54, 0.18, 25.0).alpha(0.38))
                        .center()
                        .on_press_tx(|_: &mut SettingsState, tx| {
                            shell::restore_native_taskbar_now();
                            tx.quit();
                        })
                        .child(
                            text("Restore Taskbar & Quit")
                                .font(TextStyle::new(11.0, 620.0))
                                .color(if p.dark {
                                    oklch(0.80, 0.14, 25.0)
                                } else {
                                    oklch(0.48, 0.20, 25.0)
                                })
                                .a11y_hidden(),
                        ),
                ),
        );

    col()
        .key("settings-window")
        .w_full()
        .h_full()
        .fill(p.t.bg)
        .padding(14.0)
        .gap(10.0)
        .child(preview_stage)
        .child(
            col()
                .key("settings-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .gap(9.0)
                .child(layout_section)
                .child(glass_section)
                .child(geometry_section)
                .child(shell_section),
        )
        .child(footer)
}

fn section_card<const N: usize>(p: Paint, key: &str, title: &str, rows: [El; N]) -> El {
    let mut inner = col()
        .w_full()
        .radius(radius::LG)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border);

    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            inner = inner.child(el().w_full().h(p.hair).fill(p.t.separator));
        }
        inner = inner.child(item);
    }

    col()
        .key(key)
        .w_full()
        .gap(4.0)
        .child(
            text(title)
                .font(TextStyle::new(11.0, 650.0))
                .color(p.t.text_secondary),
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
    let label_col = if let Some(sub) = subtitle {
        col()
            .gap(1.0)
            .child(
                text(label)
                    .font(TextStyle::new(11.5, 550.0))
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
                .font(TextStyle::new(11.5, 550.0))
                .color(p.t.text)
                .a11y_hidden(),
        )
    };

    let mut r = row()
        .key(key)
        .w_full()
        .h(31.0)
        .px(space::S3)
        .center_y()
        .justify_between()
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
    let idx = BarLayout::ALL.iter().position(|x| *x == current).unwrap_or(0);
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
                .hover(if selected { Color::TRANSPARENT } else { p.t.hover })
                .on_press(move |s: &mut SettingsState| {
                    s.config.layout = item;
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.5, if selected { 650.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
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
    let idx = GlassStyle::ALL.iter().position(|x| *x == current).unwrap_or(0);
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
                .hover(if selected { Color::TRANSPARENT } else { p.t.hover })
                .on_press(move |s: &mut SettingsState| {
                    s.config.select_glass_style(item);
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.0, if selected { 650.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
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
    let idx = BarTheme::ALL.iter().position(|x| *x == current).unwrap_or(0);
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
                .hover(if selected { Color::TRANSPARENT } else { p.t.hover })
                .on_press_tx(move |s: &mut SettingsState, tx| {
                    s.config.theme = item;
                    tx.color_motion(motion::CALM);
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.0, if selected { 650.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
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
    let idx = BarPosition::ALL.iter().position(|x| *x == current).unwrap_or(0);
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
                .hover(if selected { Color::TRANSPARENT } else { p.t.hover })
                .on_press(move |s: &mut SettingsState| {
                    s.config.position = item;
                    s.apply_config();
                })
                .child(
                    text(item.label())
                        .font(TextStyle::new(10.5, if selected { 650.0 } else { 450.0 }))
                        .color(if selected { p.t.text } else { p.t.text_secondary })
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
