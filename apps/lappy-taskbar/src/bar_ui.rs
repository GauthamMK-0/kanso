//! Seelen-UI-inspired Replacement Taskbar view (`bar_overlay_view`) and reusable
//! shared renderer (`render_taskbar_strip`) used in both the live desktop overlay
//! and the Settings window preview.

use std::collections::HashMap;

use lappy_core::RgbaColor;
use lappy_taskbar::{
    BarLayout, BarPosition, BarThemePalette, ReplacementTaskbarConfig, TOOLTIP_HEADROOM_PT,
    TaskbarEntry,
};
use lappy_win32::{actions, shell};
use rune::tok::motion;
use rune::{Color, Cx, El, Pixels, PopupItem, PopupMenu, PointerPress, SurfaceFit, TextStyle, Tx, col, el, oklch, row, text};

use crate::state::{BarOverlayState, LiveTelemetry, apply_bar_config_from_overlay};

fn rgba_to_color(c: RgbaColor) -> Color {
    let [r, g, b, a] = c.to_f32_array();
    Color { r, g, b, a }
}

/// Renders the interactive live desktop replacement taskbar overlay (`OverlayInput::Regions`).
pub fn bar_overlay_view(s: &BarOverlayState, _cx: &mut Cx<BarOverlayState>) -> El {
    let cfg = &s.config;
    let pal = cfg.theme.palette();
    let accent = oklch(0.72, 0.16, pal.accent_hue);
    let margin = cfg.effective_margin();
    let bar_h = cfg.bar_height.clamp(42.0, 64.0);

    let tooltip_row = tooltip_strip(
        s.hovered_entry_id
            .as_deref()
            .and_then(|id| s.entries.iter().find(|e| e.id == id)),
        pal,
    );

    let strip = render_overlay_strip(s, pal, accent, bar_h, margin);

    let bar_row = el()
        .key("bar-row")
        .w_full()
        .h(bar_h + margin)
        .child(strip);

    let root = col().key("taskbar-overlay-root").w_full().h_full();
    match cfg.position {
        BarPosition::Bottom => root.child(tooltip_row).child(bar_row),
        BarPosition::Top => root.child(bar_row).child(tooltip_row),
    }
}

fn tooltip_strip(hovered: Option<&TaskbarEntry>, pal: BarThemePalette) -> El {
    let mut band = row()
        .key("tooltip-band")
        .w_full()
        .h(TOOLTIP_HEADROOM_PT)
        .center();

    if let Some(entry) = hovered {
        band = band.child(
            el()
                .key("hover-tooltip-pill")
                .px(12.0)
                .py(5.0)
                .max_w(380.0)
                .radius(9.0)
                .fill(rgba_to_color(pal.surface))
                .border(0.75, rgba_to_color(pal.border))
                .shadow(2.0, 8.0, Color::BLACK.alpha(0.35))
                .child(
                    text(&entry.tooltip)
                        .font(TextStyle::new(11.0, 550.0))
                        .color(rgba_to_color(pal.text))
                        .truncate(),
                ),
        );
    }
    band
}

fn render_overlay_strip(
    s: &BarOverlayState,
    pal: BarThemePalette,
    accent: Color,
    bar_h: f32,
    margin: f32,
) -> El {
    let cfg = &s.config;
    let surface = rgba_to_color(pal.surface);
    let border = rgba_to_color(pal.border);
    let radius = cfg.effective_radius();

    let pad_top = if cfg.position == BarPosition::Top { margin } else { 0.0 };
    let pad_bot = if cfg.position == BarPosition::Bottom { margin } else { 0.0 };

    let left_cluster = build_left_cluster_overlay(pal, accent);
    let center_dock = build_center_dock_overlay(&s.entries, &s.icons, pal, accent);
    let right_cluster = build_right_cluster_overlay(&s.telemetry, cfg, pal, accent);

    match cfg.layout {
        BarLayout::SplitIslands => {
            let left_island = island_shell("island-left", surface, border, radius, bar_h)
                .hit()
                .px(8.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(left_cluster);

            let center_island = island_shell("island-center", surface, border, radius, bar_h)
                .hit()
                .px(10.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(center_dock);

            let right_island = island_shell("island-right", surface, border, radius, bar_h)
                .hit()
                .px(10.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(right_cluster);

            el()
                .key("split-islands-container")
                .w_full()
                .h_full()
                .pt(pad_top)
                .pb(pad_bot)
                // Center dock first so it stays strictly centered on the display
                .child(
                    row()
                        .key("center-slot")
                        .w_full()
                        .h(bar_h)
                        .center()
                        .child(center_island),
                )
                .child(
                    row()
                        .key("left-slot")
                        .pin(Some(margin), Some(pad_top), None, Some(pad_bot))
                        .center_y()
                        .child(left_island),
                )
                .child(
                    row()
                        .key("right-slot")
                        .pin(None, Some(pad_top), Some(margin), Some(pad_bot))
                        .center_y()
                        .child(right_island),
                )
        }
        BarLayout::FloatingDock => {
            let dock = island_shell("floating-dock-pill", surface, border, radius, bar_h)
                .hit()
                .px(10.0)
                .gap(8.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(left_cluster)
                .child(divider(pal))
                .child(center_dock)
                .child(divider(pal))
                .child(right_cluster);

            row()
                .key("floating-dock-container")
                .w_full()
                .h_full()
                .pt(pad_top)
                .pb(pad_bot)
                .center()
                .child(dock)
        }
        BarLayout::FullBar => {
            el()
                .key("full-bar-surface")
                .hit()
                .w_full()
                .h(bar_h)
                .px(12.0)
                .fill(surface)
                .border(0.75, border)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(
                    row()
                        .key("full-center-slot")
                        .w_full()
                        .h_full()
                        .center()
                        .child(center_dock),
                )
                .child(
                    row()
                        .key("full-left-slot")
                        .pin(Some(0.0), Some(0.0), None, Some(0.0))
                        .center_y()
                        .child(left_cluster),
                )
                .child(
                    row()
                        .key("full-right-slot")
                        .pin(None, Some(0.0), Some(0.0), Some(0.0))
                        .center_y()
                        .child(right_cluster),
                )
        }
    }
}

fn island_shell(key: &str, surface: Color, border: Color, radius: f32, bar_h: f32) -> El {
    row()
        .key(key)
        .h(bar_h)
        .radius(radius)
        .clip_rounded(radius)
        .fill(surface)
        .border(0.85, border)
        .shadow(3.0, 12.0, Color::BLACK.alpha(0.32))
        .center_y()
        .motion(motion::SNAPPY)
}

fn divider(pal: BarThemePalette) -> El {
    el().w(1.0)
        .h(20.0)
        .radius(0.5)
        .fill(rgba_to_color(pal.border))
}

/// Clean geometric 4-pane Windows Start emblem built with Rune primitives (no emoji font gaps).
fn start_grid_glyph(accent: Color, text_col: Color) -> El {
    let sq = |c: Color| el().size(6.0, 6.0).radius(1.5).fill(c);
    col()
        .gap(2.0)
        .child(row().gap(2.0).child(sq(accent)).child(sq(text_col.alpha(0.9))))
        .child(row().gap(2.0).child(sq(text_col.alpha(0.9))).child(sq(accent)))
}

fn build_left_cluster_overlay(pal: BarThemePalette, accent: Color) -> El {
    let chip = rgba_to_color(pal.chip_bg);
    let hover = accent.alpha(0.24);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    row()
        .key("left-cluster")
        .gap(4.0)
        .center_y()
        .child(
            el()
                .key("btn-win-start")
                .role("button")
                .label("Start Menu")
                .focusable(true)
                .size(34.0, 34.0)
                .radius(10.0)
                .fill(chip)
                .hover(hover)
                .press_scale(0.92)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_start_menu())
                .child(start_grid_glyph(accent, txt)),
        )
        .child(
            row()
                .key("btn-win-search")
                .role("button")
                .label("Search")
                .focusable(true)
                .h(32.0)
                .px(10.0)
                .radius(9.0)
                .fill(chip)
                .hover(hover)
                .press_scale(0.95)
                .center_y()
                .gap(5.0)
                .on_press(|_: &mut BarOverlayState| actions::open_search())
                .child(
                    text("Search")
                        .font(TextStyle::new(11.0, 520.0))
                        .color(muted)
                        .a11y_hidden(),
                ),
        )
        .child(
            el()
                .key("btn-win-taskview")
                .role("button")
                .label("Task View")
                .focusable(true)
                .size(32.0, 32.0)
                .radius(9.0)
                .hover(hover)
                .press_scale(0.92)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_task_view())
                .child(
                    text("⊞")
                        .font(TextStyle::new(13.0, 500.0))
                        .color(muted)
                        .a11y_hidden(),
                ),
        )
}

fn build_center_dock_overlay(
    entries: &[TaskbarEntry],
    icons: &HashMap<String, Pixels>,
    pal: BarThemePalette,
    accent: Color,
) -> El {
    let mut row_dock = row().key("center-app-dock").gap(4.0).center_y();
    let chip = rgba_to_color(pal.chip_bg);
    let active_bg = rgba_to_color(pal.active_chip_bg);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    if entries.is_empty() {
        return row_dock.child(
            text("No open windows")
                .font(TextStyle::new(11.0, 500.0))
                .color(muted),
        );
    }

    // Cap to 14 entries cleanly so the center dock stays sleek
    for entry in entries.iter().take(14) {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let is_min = entry.is_minimized;

        let tile_bg = if is_focused {
            active_bg
        } else if is_running {
            chip
        } else {
            Color::TRANSPARENT
        };
        let tile_border = if is_focused {
            accent.alpha(0.65)
        } else {
            Color::TRANSPARENT
        };

        let icon_node = if let Some(pixels) = icons.get(&entry.icon_key) {
            el()
                .size(22.0, 22.0)
                .radius(5.0)
                .clip_rounded(5.0)
                .pixels_fit(pixels, SurfaceFit::Fit)
        } else {
            let letter = entry
                .label
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .to_string();
            el()
                .size(22.0, 22.0)
                .radius(6.0)
                .fill(oklch(0.60, 0.16, entry.accent_hue))
                .center()
                .child(
                    text(letter)
                        .font(TextStyle::new(11.0, 700.0))
                        .color(Color::WHITE)
                        .a11y_hidden(),
                )
        };

        let dot = if is_focused {
            el().size(16.0, 3.0).radius(1.5).fill(accent)
        } else if is_running && !is_min {
            el().size(6.0, 3.0).radius(1.5).fill(txt.alpha(0.75))
        } else if is_running {
            el().size(4.0, 3.0).radius(1.5).fill(muted.alpha(0.6))
        } else {
            el().size(4.0, 3.0).fill(Color::TRANSPARENT)
        };

        let hover_id = entry.id.clone();
        let press_hwnd = entry.windows.first().map(|w| w.hwnd);
        let press_launch = entry.launch_path.clone();
        let ctx_entry = entry.clone();

        row_dock = row_dock.child(
            col()
                .key(entry.id.as_str())
                .role("button")
                .label(entry.label.as_str())
                .focusable(true)
                .size(38.0, 38.0)
                .radius(10.0)
                .fill(tile_bg)
                .border(if is_focused { 0.85 } else { 0.0 }, tile_border)
                .hover(accent.alpha(0.22))
                .press_scale(0.90)
                .motion(motion::SNAPPY)
                .center()
                .gap(2.0)
                .on_hover_change(move |st: &mut BarOverlayState, inside, _tx| {
                    if inside {
                        st.hovered_entry_id = Some(hover_id.clone());
                    } else if st.hovered_entry_id.as_deref() == Some(hover_id.as_str()) {
                        st.hovered_entry_id = None;
                    }
                })
                .on_press(move |_: &mut BarOverlayState| {
                    if let Some(hwnd) = press_hwnd {
                        actions::focus_or_toggle_window(hwnd);
                    } else if let Some(ref path) = press_launch {
                        actions::launch_shortcut(path);
                    }
                })
                .on_secondary_press(move |_: &mut BarOverlayState, press, tx| {
                    open_entry_context_menu(&ctx_entry, press, tx);
                })
                .child(icon_node)
                .child(dot),
        );
    }

    row_dock
}

fn build_right_cluster_overlay(
    telemetry: &LiveTelemetry,
    cfg: &ReplacementTaskbarConfig,
    pal: BarThemePalette,
    accent: Color,
) -> El {
    let chip = rgba_to_color(pal.chip_bg);
    let hover = accent.alpha(0.24);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    let mut row_right = row().key("right-cluster").gap(6.0).center_y();

    if cfg.show_system_metrics {
        row_right = row_right.child(
            row()
                .key("btn-telemetry")
                .h(30.0)
                .px(9.0)
                .radius(8.0)
                .fill(chip)
                .center_y()
                .child(
                    text("CPU 99% · RAM 99%")
                        .live_text(&telemetry.cpu_ram_short)
                        .font(TextStyle::new(10.5, 550.0).features("'tnum' 1"))
                        .color(muted),
                ),
        );
    }

    row_right = row_right
        .child(
            row()
                .key("btn-quick-settings")
                .role("button")
                .label("Quick Settings")
                .focusable(true)
                .h(30.0)
                .px(8.0)
                .radius(8.0)
                .fill(chip)
                .hover(hover)
                .press_scale(0.95)
                .center_y()
                .gap(5.0)
                .on_press(|_: &mut BarOverlayState| actions::open_quick_settings())
                .child(
                    text("⚡100%")
                        .live_text(&telemetry.battery_text)
                        .font(TextStyle::new(10.5, 580.0).features("'tnum' 1"))
                        .color(txt)
                        .a11y_hidden(),
                ),
        )
        .child(
            col()
                .key("btn-clock-notify")
                .role("button")
                .label("Clock & Notifications")
                .focusable(true)
                .h(34.0)
                .px(9.0)
                .radius(8.0)
                .hover(hover)
                .press_scale(0.95)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_notifications())
                .child(
                    text("88:88")
                        .live_text(&telemetry.clock_hm)
                        .font(TextStyle::new(11.5, 650.0).features("'tnum' 1"))
                        .color(txt)
                        .a11y_hidden(),
                )
                .child(
                    text("Wed, Dec 2")
                        .live_text(&telemetry.date_short)
                        .font(TextStyle::new(9.0, 450.0))
                        .color(muted)
                        .a11y_hidden(),
                ),
        )
        .child(
            el()
                .key("btn-open-settings")
                .role("button")
                .label("Taskbar Settings")
                .focusable(true)
                .size(30.0, 30.0)
                .radius(8.0)
                .fill(chip)
                .hover(hover)
                .press_scale(0.92)
                .center()
                .on_press(|st: &mut BarOverlayState| {
                    if let Some(ref handle) = st.app_handle {
                        handle.open();
                        handle.focus();
                    }
                })
                .child(
                    text("⚙")
                        .font(TextStyle::new(13.0, 600.0))
                        .color(accent)
                        .a11y_hidden(),
                ),
        )
        .child(
            el()
                .key("btn-show-desktop")
                .role("button")
                .label("Show Desktop")
                .focusable(true)
                .size(6.0, 26.0)
                .radius(3.0)
                .fill(rgba_to_color(pal.border))
                .hover(accent)
                .on_press(|_: &mut BarOverlayState| actions::show_desktop()),
        );

    row_right
}

fn open_entry_context_menu(entry: &TaskbarEntry, press: PointerPress, tx: &mut Tx) {
    let mut menu = PopupMenu::new();
    let hwnd = entry.windows.first().map(|w| w.hwnd);
    let launch_path = entry.launch_path.clone();

    if hwnd.is_some() {
        menu = menu
            .item(PopupItem::new("focus", format!("Focus / Toggle {}", entry.label)))
            .item(PopupItem::new("minimize", "Minimize"));
        if launch_path.is_some() {
            menu = menu.item(PopupItem::new("launch", "Open New Window"));
        }
        menu = menu
            .separator()
            .item(PopupItem::new("close", "Close Window"));
    } else if launch_path.is_some() {
        menu = menu.item(PopupItem::new("launch", format!("Open {}", entry.label)));
    }

    tx.popup_menu(menu, press, move |_: &mut BarOverlayState, picked, _| {
        match picked {
            Some("focus") => {
                if let Some(h) = hwnd {
                    actions::focus_or_toggle_window(h);
                }
            }
            Some("minimize") => {
                if let Some(h) = hwnd {
                    actions::minimize_window(h);
                }
            }
            Some("close") => {
                if let Some(h) = hwnd {
                    actions::close_window(h);
                }
            }
            Some("launch") => {
                if let Some(ref p) = launch_path {
                    actions::launch_shortcut(p);
                }
            }
            _ => {}
        }
    });
}

fn open_bar_context_menu(st: &mut BarOverlayState, press: PointerPress, tx: &mut Tx) {
    let layout = st.config.layout;
    let hide_label = if st.config.hide_native_taskbar {
        "Show Native Windows Taskbar"
    } else {
        "Hide Native Windows Taskbar"
    };

    let layout_menu = PopupMenu::picker(
        [
            ("layout-islands", "Split Islands"),
            ("layout-dock", "Floating Dock"),
            ("layout-full", "Full Bar"),
        ],
        match layout {
            BarLayout::SplitIslands => "layout-islands",
            BarLayout::FloatingDock => "layout-dock",
            BarLayout::FullBar => "layout-full",
        },
    );

    let menu = PopupMenu::new()
        .item(PopupItem::new("settings", "Open LappyTools Taskbar Settings..."))
        .submenu("Taskbar Layout", layout_menu)
        .item(PopupItem::new("toggle-native", hide_label))
        .separator()
        .item(PopupItem::new("restore-quit", "Restore Windows Taskbar & Quit"));

    tx.popup_menu(menu, press, |st: &mut BarOverlayState, picked, tx| {
        match picked {
            Some("settings") => {
                if let Some(ref handle) = st.app_handle {
                    handle.open();
                    handle.focus();
                }
            }
            Some("layout-islands") => {
                st.config.layout = BarLayout::SplitIslands;
                apply_bar_config_from_overlay(st.config.clone(), &st.shared_config, &st.app_handle);
            }
            Some("layout-dock") => {
                st.config.layout = BarLayout::FloatingDock;
                apply_bar_config_from_overlay(st.config.clone(), &st.shared_config, &st.app_handle);
            }
            Some("layout-full") => {
                st.config.layout = BarLayout::FullBar;
                apply_bar_config_from_overlay(st.config.clone(), &st.shared_config, &st.app_handle);
            }
            Some("toggle-native") => {
                st.config.hide_native_taskbar = !st.config.hide_native_taskbar;
                apply_bar_config_from_overlay(st.config.clone(), &st.shared_config, &st.app_handle);
            }
            Some("restore-quit") => {
                shell::restore_native_taskbar_now();
                if let Some(ref handle) = st.app_handle {
                    handle.quit();
                } else {
                    tx.quit();
                }
            }
            _ => {}
        }
    });
}

/// Non-interactive preview of the active taskbar strip used inside `settings_ui` & `--snap`.
pub fn render_static_preview_strip(
    cfg: &ReplacementTaskbarConfig,
    entries: &[TaskbarEntry],
    telemetry: &LiveTelemetry,
) -> El {
    let pal = cfg.theme.palette();
    let accent = oklch(0.72, 0.16, pal.accent_hue);
    let surface = rgba_to_color(pal.surface);
    let border = rgba_to_color(pal.border);
    let radius = cfg.effective_radius();
    let bar_h = cfg.bar_height.clamp(42.0, 64.0);
    let margin = cfg.effective_margin();

    let chip = rgba_to_color(pal.chip_bg);
    let active_bg = rgba_to_color(pal.active_chip_bg);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    let left_cluster = row()
        .gap(4.0)
        .center_y()
        .child(
            el().size(32.0, 32.0)
                .radius(9.0)
                .fill(chip)
                .center()
                .child(start_grid_glyph(accent, txt)),
        )
        .child(
            row()
                .h(30.0)
                .px(9.0)
                .radius(8.0)
                .fill(chip)
                .center_y()
                .child(text("Search").font(TextStyle::new(10.5, 520.0)).color(muted)),
        );

    let mut dock = row().gap(4.0).center_y();
    for entry in entries.iter().take(5) {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let bg = if is_focused {
            active_bg
        } else if is_running {
            chip
        } else {
            Color::TRANSPARENT
        };
        let letter = entry
            .label
            .chars()
            .next()
            .unwrap_or('A')
            .to_uppercase()
            .to_string();
        let dot = if is_focused {
            el().size(14.0, 3.0).radius(1.5).fill(accent)
        } else if is_running {
            el().size(5.0, 3.0).radius(1.5).fill(txt.alpha(0.7))
        } else {
            el().size(4.0, 3.0).fill(Color::TRANSPARENT)
        };
        dock = dock.child(
            col()
                .size(34.0, 34.0)
                .radius(9.0)
                .fill(bg)
                .border(if is_focused { 0.8 } else { 0.0 }, accent.alpha(0.65))
                .center()
                .gap(2.0)
                .child(
                    el().size(20.0, 20.0)
                        .radius(5.0)
                        .fill(oklch(0.60, 0.16, entry.accent_hue))
                        .center()
                        .child(
                            text(letter)
                                .font(TextStyle::new(10.0, 700.0))
                                .color(Color::WHITE),
                        ),
                )
                .child(dot),
        );
    }

    let mut right_cluster = row().gap(5.0).center_y();
    if cfg.show_system_metrics {
        right_cluster = right_cluster.child(
            row()
                .h(28.0)
                .px(8.0)
                .radius(7.0)
                .fill(chip)
                .center_y()
                .child(
                    text("CPU 8% · RAM 54%")
                        .live_text(&telemetry.cpu_ram_short)
                        .font(TextStyle::new(10.0, 550.0).features("'tnum' 1"))
                        .color(muted),
                ),
        );
    }
    right_cluster = right_cluster.child(
        col()
            .px(7.0)
            .center()
            .child(
                text("14:48")
                    .live_text(&telemetry.clock_hm)
                    .font(TextStyle::new(11.0, 650.0).features("'tnum' 1"))
                    .color(txt),
            )
            .child(
                text("Wed, Dec 2")
                    .live_text(&telemetry.date_short)
                    .font(TextStyle::new(8.5, 450.0))
                    .color(muted),
            ),
    );

    match cfg.layout {
        BarLayout::SplitIslands => el()
            .key("preview-bar-strip")
            .w_full()
            .h(bar_h)
            .px(margin)
            .child(row().w_full().h_full().center().child(
                island_shell("pv-center", surface, border, radius, bar_h).px(8.0).child(dock),
            ))
            .child(
                row()
                    .pin(Some(margin), Some(0.0), None, Some(0.0))
                    .center_y()
                    .child(island_shell("pv-left", surface, border, radius, bar_h).px(7.0).child(left_cluster)),
            )
            .child(
                row()
                    .pin(None, Some(0.0), Some(margin), Some(0.0))
                    .center_y()
                    .child(island_shell("pv-right", surface, border, radius, bar_h).px(7.0).child(right_cluster)),
            ),
        BarLayout::FloatingDock => row().key("preview-bar-strip").w_full().h(bar_h).center().child(
            island_shell("pv-dock", surface, border, radius, bar_h)
                .px(9.0)
                .gap(7.0)
                .child(left_cluster)
                .child(divider(pal))
                .child(dock)
                .child(divider(pal))
                .child(right_cluster),
        ),
        BarLayout::FullBar => el()
            .key("preview-bar-strip")
            .w_full()
            .h(bar_h)
            .px(10.0)
            .fill(surface)
            .border(0.75, border)
            .child(row().w_full().h_full().center().child(dock))
            .child(
                row()
                    .pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .center_y()
                    .child(left_cluster),
            )
            .child(
                row()
                    .pin(None, Some(0.0), Some(0.0), Some(0.0))
                    .center_y()
                    .child(right_cluster),
            ),
    }
}
