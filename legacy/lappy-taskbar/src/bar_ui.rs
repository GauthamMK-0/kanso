//! Seelen-UI-inspired **Liquid Glass** & **Frozen Glass** Replacement Taskbar view (`bar_overlay_view`)
//! and reusable preview strip (`render_static_preview_strip`).

use std::collections::HashMap;

use lappy_core::RgbaColor;
use lappy_taskbar::{
    BarLayout, BarPosition, BarTheme, BarThemePalette, GlassStyle, ReplacementTaskbarConfig,
    TOOLTIP_HEADROOM_PT, TaskbarEntry, reorder_entry, resolve_entry_activation, save_custom_order,
    shortcut_label_for_index,
};
use lappy_win32::{actions, hotkeys, shell};
use rune::tok::motion;
use rune::{
    Color, Cx, El, Phase, Pixels, PopupItem, PopupMenu, PointerPress, SurfaceFit, TextStyle, Tx,
    col, effect, el, oklch, row, text,
};

use crate::compositor::{MARK_GLASS_ISLAND, MARK_GLASS_TOOLTIP};
use crate::state::{
    BarOverlayState, DragIconState, LiveTelemetry, apply_bar_config_from_overlay,
    execute_resolved_action,
};

fn rgba_to_color(c: RgbaColor) -> Color {
    let [r, g, b, a] = c.to_f32_array();
    Color { r, g, b, a }
}

/// Renders the interactive live desktop replacement taskbar overlay (`OverlayInput::Regions`).
pub fn bar_overlay_view(s: &BarOverlayState, _cx: &mut Cx<BarOverlayState>) -> El {
    let cfg = &s.config;
    let pal = cfg.theme.palette();
    let accent = oklch(0.74, 0.17, pal.accent_hue);
    let margin = cfg.effective_margin();
    let bar_h = cfg.bar_height.clamp(42.0, 64.0);
    let bar_visible = !cfg.auto_hide || s.auto_hide_revealed;

    let tooltip_row = tooltip_strip(
        if bar_visible {
            s.hovered_entry_id
                .as_deref()
                .and_then(|id| s.entries.iter().enumerate().find(|(_, e)| e.id == id))
        } else {
            None
        },
        cfg.enable_win_number_shortcuts,
        pal,
    );

    let strip = render_overlay_strip(s, pal, accent, bar_h, margin);
    let slide_dist = bar_h + margin + 64.0;
    let slide_y = if bar_visible {
        0.0
    } else if cfg.position == BarPosition::Bottom {
        slide_dist
    } else {
        -slide_dist
    };

    let mut bar_row = el()
        .key("bar-row")
        .w_full()
        .h(bar_h + margin)
        .offset(0.0, slide_y)
        .motion(motion::SNAPPY)
        .child(strip);

    if !bar_visible {
        bar_row = bar_row.inert();
    }

    let root = col().key("taskbar-overlay-root").w_full().h_full();
    match cfg.position {
        BarPosition::Bottom => root.child(tooltip_row).child(bar_row),
        BarPosition::Top => root.child(bar_row).child(tooltip_row),
    }
}

fn tooltip_strip(
    hovered: Option<(usize, &TaskbarEntry)>,
    show_shortcut: bool,
    pal: BarThemePalette,
) -> El {
    let mut band = row()
        .key("tooltip-band")
        .w_full()
        .h(TOOLTIP_HEADROOM_PT)
        .center();

    if let Some((idx, entry)) = hovered {
        let mut pill_content = row().gap(7.0).center_y();
        if show_shortcut && let Some(badge) = shortcut_label_for_index(idx) {
            pill_content = pill_content.child(
                el()
                    .px(5.5)
                    .py(1.5)
                    .radius(5.0)
                    .fill(rgba_to_color(pal.active_chip_bg))
                    .border(0.6, rgba_to_color(pal.border).alpha(0.75))
                    .child(
                        text(badge)
                            .font(TextStyle::new(9.5, 680.0))
                            .color(rgba_to_color(pal.text)),
                    ),
            );
        }
        pill_content = pill_content.child(
            text(&entry.tooltip)
                .font(TextStyle::new(11.0, 560.0))
                .color(rgba_to_color(pal.text))
                .max_w(340.0)
                .truncate(),
        );

        band = band.child(
            el()
                .key("hover-tooltip-pill")
                .px(12.0)
                .py(5.5)
                .max_w(430.0)
                .radius(10.0)
                .clip_rounded(10.0)
                .fill(Color::TRANSPARENT)
                .border(0.5, rgba_to_color(pal.border).alpha(0.85))
                .shadow(6.0, 18.0, Color::BLACK.alpha(0.35))
                .child(
                    effect(MARK_GLASS_TOOLTIP)
                        .effect_backdrop(true)
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(10.0)
                        .inert(),
                )
                .child(pill_content),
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
    let glass_wash = rgba_to_color(pal.surface);
    let border = rgba_to_color(pal.border);
    let radius = cfg.effective_radius();

    let pad_top = if cfg.position == BarPosition::Top { margin } else { 0.0 };
    let pad_bot = if cfg.position == BarPosition::Bottom { margin } else { 0.0 };

    let left_cluster = build_left_cluster_overlay(pal);
    let center_dock = build_center_dock_overlay(
        &s.entries,
        &s.icons,
        s.dragging.as_ref(),
        s.hovered_entry_id.as_deref(),
        cfg.theme,
        pal,
        accent,
        bar_h,
        radius,
    );
    let right_cluster = build_right_cluster_overlay(&s.telemetry, cfg, pal);

    match cfg.layout {
        BarLayout::SplitIslands => {
            let left_island = island_shell("island-left", pal, border, radius, bar_h)
                .hit()
                .px(12.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(left_cluster);

            let center_island = island_shell("island-center", pal, border, radius, bar_h)
                .hit()
                .px(13.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(center_dock);

            let right_island = island_shell("island-right", pal, border, radius, bar_h)
                .hit()
                .px(12.0)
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
            let dock = island_shell("floating-dock-pill", pal, border, radius, bar_h)
                .hit()
                .px(14.0)
                .gap(10.0)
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
                .px(16.0)
                .fill(glass_wash.alpha(0.35))
                .border(0.5, border)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(
                    effect(MARK_GLASS_ISLAND)
                        .effect_backdrop(true)
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .inert(),
                )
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

fn island_shell(key: &str, pal: BarThemePalette, border: Color, radius: f32, bar_h: f32) -> El {
    let mut shell = row()
        .key(key)
        .h(bar_h)
        .radius(radius)
        .clip_rounded(radius)
        .fill(Color::TRANSPARENT)
        .border(0.5, border)
        .shadow(8.0, 26.0, Color::BLACK.alpha(0.42))
        .center_y()
        .motion(motion::SNAPPY)
        .child(
            effect(MARK_GLASS_ISLAND)
                .effect_backdrop(true)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .inert(),
        );
    if !pal.dark {
        shell = shell.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .fill(rgba_to_color(pal.surface).alpha(0.58))
                .inert(),
        );
    }
    shell
}

fn divider(pal: BarThemePalette) -> El {
    el().w(0.75)
        .h(20.0)
        .radius(0.5)
        .fill(rgba_to_color(pal.border).alpha(0.75))
}

fn divider_sm(pal: BarThemePalette) -> El {
    el().w(0.75)
        .h(16.0)
        .radius(0.5)
        .fill(rgba_to_color(pal.border).alpha(0.55))
}

fn start_grid_glyph(text_col: Color) -> El {
    let sq = |alpha: f32| el().size(6.5, 6.5).radius(1.6).fill(text_col.alpha(alpha));
    col()
        .gap(2.0)
        .child(row().gap(2.0).child(sq(0.95)).child(sq(0.72)))
        .child(row().gap(2.0).child(sq(0.72)).child(sq(0.95)))
}

fn search_glass_glyph(muted: Color) -> El {
    row()
        .center_y()
        .gap(6.0)
        .child(
            el().size(10.5, 10.5)
                .radius(5.25)
                .border(1.3, muted.alpha(0.9))
                .fill(Color::TRANSPARENT),
        )
        .child(
            text("Search")
                .font(TextStyle::new(11.0, 520.0))
                .color(muted),
        )
}

fn build_left_cluster_overlay(pal: BarThemePalette) -> El {
    let chip = rgba_to_color(pal.chip_bg);
    let border = rgba_to_color(pal.border);
    let hover = rgba_to_color(pal.active_chip_bg);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    row()
        .key("left-cluster")
        .gap(5.0)
        .center_y()
        .child(
            el()
                .key("btn-win-start")
                .role("button")
                .label("Start Menu")
                .focusable(true)
                .size(34.0, 34.0)
                .radius(10.0)
                .fill(Color::TRANSPARENT)
                .hover(hover)
                .press_scale(0.92)
                .motion(motion::SNAPPY)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_start_menu())
                .child(start_grid_glyph(txt)),
        )
        .child(
            row()
                .key("btn-win-search")
                .role("button")
                .label("Search")
                .focusable(true)
                .h(32.0)
                .px(11.0)
                .radius(9.5)
                .fill(chip)
                .border(0.5, border.alpha(0.6))
                .hover(hover)
                .press_scale(0.96)
                .motion(motion::SNAPPY)
                .center_y()
                .on_press(|_: &mut BarOverlayState| actions::open_search())
                .child(search_glass_glyph(muted).a11y_hidden()),
        )
        .child(
            el()
                .key("btn-win-taskview")
                .role("button")
                .label("Task View")
                .focusable(true)
                .size(32.0, 32.0)
                .radius(9.5)
                .fill(Color::TRANSPARENT)
                .hover(hover)
                .press_scale(0.92)
                .motion(motion::SNAPPY)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_task_view())
                .child(
                    row()
                        .gap(2.0)
                        .center_y()
                        .child(el().size(6.0, 10.0).radius(1.5).border(1.15, muted))
                        .child(el().size(6.0, 10.0).radius(1.5).fill(muted.alpha(0.75)))
                        .a11y_hidden(),
                ),
        )
}

fn render_icon_indicator(
    is_focused: bool,
    is_running: bool,
    is_min: bool,
    multi: bool,
    focus_col: Color,
    txt: Color,
    muted: Color,
) -> El {
    if is_focused {
        if multi {
            row()
                .gap(2.0)
                .child(el().size(12.0, 2.5).radius(1.25).fill(focus_col))
                .child(el().size(3.5, 2.5).radius(1.25).fill(focus_col.alpha(0.72)))
        } else {
            row().child(el().size(12.0, 2.5).radius(1.25).fill(focus_col))
        }
    } else if is_running && !is_min {
        if multi {
            row()
                .gap(2.0)
                .child(el().size(4.5, 2.5).radius(1.25).fill(txt.alpha(0.62)))
                .child(el().size(3.0, 2.5).radius(1.25).fill(txt.alpha(0.42)))
        } else {
            row().child(el().size(4.5, 2.5).radius(1.25).fill(txt.alpha(0.62)))
        }
    } else if is_running {
        row().child(el().size(3.0, 2.5).radius(1.25).fill(muted.alpha(0.45)))
    } else {
        row().child(el().size(3.0, 2.5).fill(Color::TRANSPARENT))
    }
}

fn focus_indicator_color(theme: BarTheme, txt: Color, accent: Color) -> Color {
    match theme {
        BarTheme::ObsidianGlass | BarTheme::DaylightGlass => txt.alpha(0.95),
        BarTheme::MidnightFrost | BarTheme::EmeraldCarbon => accent.alpha(0.95),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_center_dock_overlay(
    entries: &[TaskbarEntry],
    icons: &HashMap<String, Pixels>,
    dragging: Option<&DragIconState>,
    hovered_id: Option<&str>,
    theme: BarTheme,
    pal: BarThemePalette,
    accent: Color,
    bar_h: f32,
    outer_radius: f32,
) -> El {
    let dock_gap = 6.0_f32;
    let mut row_dock = row().key("center-app-dock").gap(dock_gap).center_y();
    let active_bg = rgba_to_color(pal.active_chip_bg);
    let hover_bg = rgba_to_color(pal.chip_bg);
    let border = rgba_to_color(pal.border);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);
    let focus_ind = focus_indicator_color(theme, txt, accent);

    if entries.is_empty() {
        return row_dock.child(
            text("No open windows")
                .font(TextStyle::new(11.0, 500.0))
                .color(muted),
        );
    }

    let tile_sz = (bar_h - 10.0).clamp(36.0, 46.0);
    let icon_sz = (bar_h * 0.54).clamp(24.0, 30.0);
    let tile_radius = (outer_radius - 6.0).clamp(9.0, 13.0);
    let slot_stride = tile_sz + dock_gap;
    let visible_len = entries.len().min(15);

    for (idx, entry) in entries.iter().take(15).enumerate() {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let is_min = entry.is_minimized;
        let multi = entry.windows.len() > 1;
        let is_dragging_this = dragging.is_some_and(|d| d.entry_id == entry.id && d.moved);
        let is_hovered = hovered_id == Some(entry.id.as_str());

        let drag_fill = if pal.dark {
            Color::WHITE.alpha(0.18)
        } else {
            Color::BLACK.alpha(0.10)
        };
        let tile_bg = if is_dragging_this {
            drag_fill
        } else if is_focused {
            active_bg
        } else {
            Color::TRANSPARENT
        };
        let tile_border = if is_dragging_this {
            border.alpha(0.9)
        } else if is_focused {
            border.alpha(0.65)
        } else {
            Color::TRANSPARENT
        };

        let icon_node = if let Some(pixels) = icons.get(&entry.icon_key) {
            el().size(icon_sz, icon_sz).pixels_fit(pixels, SurfaceFit::Fit)
        } else {
            let letter = entry
                .label
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .to_string();
            el()
                .size(icon_sz, icon_sz)
                .radius(7.0)
                .fill(oklch(0.62, 0.17, entry.accent_hue))
                .border(0.5, Color::WHITE.alpha(0.32))
                .center()
                .child(
                    text(letter)
                        .font(TextStyle::new(12.0, 700.0))
                        .color(Color::WHITE)
                        .a11y_hidden(),
                )
        };

        let indicator =
            render_icon_indicator(is_focused, is_running, is_min, multi, focus_ind, txt, muted);

        let hover_id = entry.id.clone();
        let drag_id = entry.id.clone();
        let ctx_entry = entry.clone();

        row_dock = row_dock.child(
            col()
                .key(entry.id.as_str())
                .role("button")
                .label(entry.label.as_str())
                .focusable(true)
                .size(tile_sz, tile_sz)
                .radius(tile_radius)
                .fill(tile_bg)
                .border(
                    if is_dragging_this {
                        0.75
                    } else if is_focused {
                        0.5
                    } else {
                        0.0
                    },
                    tile_border,
                )
                .hover(hover_bg)
                .press_scale(0.92)
                .scale(if is_dragging_this {
                    1.10
                } else if is_hovered {
                    1.09
                } else {
                    1.0
                })
                .offset(0.0, if is_hovered && !is_dragging_this { -1.5 } else { 0.0 })
                .motion(motion::SNAPPY)
                .center()
                .gap(3.0)
                .on_hover_change(move |st: &mut BarOverlayState, inside, _tx| {
                    if inside {
                        st.hovered_entry_id = Some(hover_id.clone());
                    } else if st.hovered_entry_id.as_deref() == Some(hover_id.as_str()) {
                        st.hovered_entry_id = None;
                    }
                })
                .on_drag(move |st: &mut BarOverlayState, d, tx| match d.phase {
                    Phase::Down => {
                        if let Some(orig_idx) = st.entries.iter().position(|e| e.id == drag_id) {
                            st.acquire_hold_open();
                            st.dragging = Some(DragIconState {
                                entry_id: drag_id.clone(),
                                original_idx: orig_idx,
                                current_idx: orig_idx,
                                total_dx: 0.0,
                                moved: false,
                            });
                        }
                    }
                    Phase::Move => {
                        let max_idx = st.entries.len().min(15).saturating_sub(1);
                        let mut changed = false;
                        if let Some(ref mut drag) = st.dragging {
                            if drag.entry_id != drag_id {
                                return;
                            }
                            drag.total_dx = d.dx;
                            if d.dx.abs() >= 6.0 {
                                drag.moved = true;
                                st.hovered_entry_id = None;
                            }
                            if drag.moved {
                                let delta_slots = (d.dx / slot_stride).round() as isize;
                                let target_idx = (drag.original_idx as isize + delta_slots)
                                    .clamp(0, max_idx as isize)
                                    as usize;
                                if target_idx != drag.current_idx {
                                    let old_idx = drag.current_idx;
                                    if let Ok(mut order) = st.shared_order.lock()
                                        && reorder_entry(&mut st.entries, &mut order, old_idx, target_idx)
                                    {
                                        drag.current_idx = target_idx;
                                        changed = true;
                                    }
                                }
                            }
                        }
                        if changed {
                            st.sync_shared_entries();
                            tx.animated();
                        }
                    }
                    Phase::Up => {
                        let Some(drag) = st.dragging.take() else {
                            return;
                        };
                        st.release_hold_open();
                        if d.cancelled() {
                            if drag.moved && drag.current_idx != drag.original_idx {
                                if let Ok(mut order) = st.shared_order.lock() {
                                    let _ = reorder_entry(
                                        &mut st.entries,
                                        &mut order,
                                        drag.current_idx,
                                        drag.original_idx,
                                    );
                                    save_custom_order(&order);
                                }
                                st.sync_shared_entries();
                                tx.animated();
                            }
                            return;
                        }
                        if drag.moved {
                            if st.persist_order
                                && let Ok(order) = st.shared_order.lock()
                            {
                                save_custom_order(&order);
                            }
                            st.sync_shared_entries();
                            tx.animated();
                        } else if let Some(entry) =
                            st.entries.iter().find(|e| e.id == drag.entry_id)
                        {
                            execute_resolved_action(resolve_entry_activation(entry, false));
                        }
                    }
                })
                .on_secondary_press(move |st: &mut BarOverlayState, press, tx| {
                    open_entry_context_menu(st, &ctx_entry, idx, visible_len, press, tx);
                })
                .child(icon_node)
                .child(indicator),
        );
    }

    row_dock
}

fn build_right_cluster_overlay(
    telemetry: &LiveTelemetry,
    cfg: &ReplacementTaskbarConfig,
    pal: BarThemePalette,
) -> El {
    let hover = rgba_to_color(pal.active_chip_bg);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    let mut row_right = row().key("right-cluster").gap(6.0).center_y();

    if cfg.show_system_metrics {
        row_right = row_right
            .child(
                row()
                    .key("btn-telemetry")
                    .h(30.0)
                    .px(8.0)
                    .radius(8.0)
                    .fill(Color::TRANSPARENT)
                    .center_y()
                    .child(
                        text("CPU 99% · RAM 99%")
                            .live_text(&telemetry.cpu_ram_short)
                            .font(TextStyle::new(10.5, 540.0).features("'tnum' 1"))
                            .color(muted),
                    ),
            )
            .child(divider_sm(pal));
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
                .fill(Color::TRANSPARENT)
                .hover(hover)
                .press_scale(0.95)
                .motion(motion::SNAPPY)
                .center_y()
                .on_press(|_: &mut BarOverlayState| actions::open_quick_settings())
                .child(
                    text("⚡100%")
                        .live_text(&telemetry.battery_text)
                        .font(TextStyle::new(10.5, 590.0).features("'tnum' 1"))
                        .color(txt)
                        .a11y_hidden(),
                ),
        )
        .child(divider_sm(pal))
        .child(
            col()
                .key("btn-clock-notify")
                .role("button")
                .label("Clock & Notifications")
                .focusable(true)
                .h(34.0)
                .px(8.0)
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .hover(hover)
                .press_scale(0.95)
                .motion(motion::SNAPPY)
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
                        .font(TextStyle::new(9.0, 480.0))
                        .color(muted)
                        .a11y_hidden(),
                ),
        )
        .child(divider_sm(pal))
        .child(
            el()
                .key("btn-open-settings")
                .role("button")
                .label("Taskbar Settings")
                .focusable(true)
                .size(30.0, 30.0)
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .hover(hover)
                .press_scale(0.92)
                .motion(motion::SNAPPY)
                .center()
                .on_press(|st: &mut BarOverlayState| {
                    if let Some(ref handle) = st.app_handle {
                        handle.open();
                        handle.focus();
                    }
                })
                .child(
                    text("⚙")
                        .font(TextStyle::new(13.5, 600.0))
                        .color(txt.alpha(0.82))
                        .a11y_hidden(),
                ),
        )
        .child(
            el()
                .key("btn-show-desktop")
                .role("button")
                .label("Show Desktop")
                .focusable(true)
                .size(4.5, 22.0)
                .radius(2.25)
                .fill(rgba_to_color(pal.border).alpha(0.85))
                .hover(hover)
                .on_press(|_: &mut BarOverlayState| actions::show_desktop()),
        );

    row_right
}

fn sync_overlay_menu_config(st: &BarOverlayState) {
    apply_bar_config_from_overlay(
        st.config.clone(),
        &st.shared_config,
        &st.hotkeys_enabled,
        &st.shared_revealed,
        &st.app_handle,
    );
}

fn open_entry_context_menu(
    st: &BarOverlayState,
    entry: &TaskbarEntry,
    idx: usize,
    total: usize,
    press: PointerPress,
    tx: &mut Tx,
) {
    let mut menu = PopupMenu::new();
    let hwnd = entry.windows.first().map(|w| w.hwnd);
    let launch_path = entry.launch_path.clone();
    let entry_id = entry.id.clone();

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

    if total > 1 {
        menu = menu.separator();
        if idx > 0 {
            menu = menu.item(PopupItem::new("move-left", "Move Left"));
        }
        if idx + 1 < total {
            menu = menu.item(PopupItem::new("move-right", "Move Right"));
        }
    }

    st.acquire_hold_open();
    tx.popup_menu(menu, press, move |st: &mut BarOverlayState, picked, tx| {
        st.release_hold_open();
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
            Some("move-left") => {
                if let Some(pos) = st.entries.iter().position(|e| e.id == entry_id)
                    && pos > 0
                {
                    if let Ok(mut order) = st.shared_order.lock()
                        && reorder_entry(&mut st.entries, &mut order, pos, pos - 1)
                    {
                        save_custom_order(&order);
                    }
                    st.sync_shared_entries();
                    tx.animated();
                }
            }
            Some("move-right") => {
                if let Some(pos) = st.entries.iter().position(|e| e.id == entry_id)
                    && pos + 1 < st.entries.len()
                {
                    if let Ok(mut order) = st.shared_order.lock()
                        && reorder_entry(&mut st.entries, &mut order, pos, pos + 1)
                    {
                        save_custom_order(&order);
                    }
                    st.sync_shared_entries();
                    tx.animated();
                }
            }
            _ => {}
        }
    });
}

fn open_bar_context_menu(st: &mut BarOverlayState, press: PointerPress, tx: &mut Tx) {
    let layout = st.config.layout;
    let glass = st.config.glass_style;
    let hide_label = if st.config.hide_native_taskbar {
        "Show Native Windows Taskbar"
    } else {
        "Hide Native Windows Taskbar"
    };
    let auto_hide_label = if st.config.auto_hide {
        "Disable Auto-Hide Taskbar"
    } else {
        "Enable Auto-Hide Taskbar"
    };
    let screenshot_label = if st.config.hide_in_screenshots {
        "Show Taskbar in Screenshots"
    } else {
        "Hide Taskbar in Screenshots"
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

    let glass_menu = PopupMenu::picker(
        [
            ("glass-liquid", "Liquid Glass (Refractive)"),
            ("glass-frozen", "Frozen Glass (Frosted)"),
            ("glass-prism", "Crystal Prism (Clear)"),
            ("glass-smoked", "Smoked Glass"),
        ],
        glass.id(),
    );

    let menu = PopupMenu::new()
        .item(PopupItem::new("settings", "Open LappyTools Taskbar Settings..."))
        .submenu("Taskbar Layout", layout_menu)
        .submenu("Glass Material", glass_menu)
        .item(PopupItem::new("toggle-auto-hide", auto_hide_label))
        .item(PopupItem::new("toggle-screenshots", screenshot_label))
        .item(PopupItem::new("toggle-native", hide_label))
        .item(PopupItem::new("reset-order", "Reset Icon Order"))
        .separator()
        .item(PopupItem::new("restore-quit", "Restore Windows Taskbar & Quit"));

    st.acquire_hold_open();
    tx.popup_menu(menu, press, |st: &mut BarOverlayState, picked, tx| {
        st.release_hold_open();
        match picked {
            Some("settings") => {
                if let Some(ref handle) = st.app_handle {
                    handle.open();
                    handle.focus();
                }
            }
            Some("layout-islands") => {
                st.config.layout = BarLayout::SplitIslands;
                sync_overlay_menu_config(st);
            }
            Some("layout-dock") => {
                st.config.layout = BarLayout::FloatingDock;
                sync_overlay_menu_config(st);
            }
            Some("layout-full") => {
                st.config.layout = BarLayout::FullBar;
                sync_overlay_menu_config(st);
            }
            Some("glass-liquid") => {
                st.config.select_glass_style(GlassStyle::LiquidGlass);
                sync_overlay_menu_config(st);
            }
            Some("glass-frozen") => {
                st.config.select_glass_style(GlassStyle::FrozenGlass);
                sync_overlay_menu_config(st);
            }
            Some("glass-prism") => {
                st.config.select_glass_style(GlassStyle::CrystalPrism);
                sync_overlay_menu_config(st);
            }
            Some("glass-smoked") => {
                st.config.select_glass_style(GlassStyle::SmokedGlass);
                sync_overlay_menu_config(st);
            }
            Some("toggle-auto-hide") => {
                st.config.auto_hide = !st.config.auto_hide;
                if !st.config.auto_hide {
                    st.auto_hide_revealed = true;
                }
                sync_overlay_menu_config(st);
            }
            Some("toggle-screenshots") => {
                st.config.hide_in_screenshots = !st.config.hide_in_screenshots;
                sync_overlay_menu_config(st);
            }
            Some("toggle-native") => {
                st.config.hide_native_taskbar = !st.config.hide_native_taskbar;
                sync_overlay_menu_config(st);
            }
            Some("reset-order") => {
                if let Ok(mut order) = st.shared_order.lock() {
                    order.clear();
                }
                save_custom_order(&[]);
                st.hovered_entry_id = None;
            }
            Some("restore-quit") => {
                hotkeys::stop_win_number_hook();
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

/// Interactive preview strip used inside `settings_ui` & `--snap` with real `Fx::lens` Liquid / Frozen Glass.
pub fn render_static_preview_strip(
    cfg: &ReplacementTaskbarConfig,
    entries: &[TaskbarEntry],
    telemetry: &LiveTelemetry,
) -> El {
    let pal = cfg.theme.palette();
    let accent = oklch(0.74, 0.17, pal.accent_hue);
    let glass_wash = rgba_to_color(pal.surface);
    let border = rgba_to_color(pal.border);
    let radius = cfg.effective_radius();
    let bar_h = cfg.bar_height.clamp(42.0, 64.0);
    let margin = cfg.effective_margin();

    let chip = rgba_to_color(pal.chip_bg);
    let active_bg = rgba_to_color(pal.active_chip_bg);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    let focus_ind = focus_indicator_color(cfg.theme, txt, accent);
    let tile_radius = (radius - 6.0).clamp(8.5, 12.0);

    let left_cluster = row()
        .gap(5.0)
        .center_y()
        .child(el().size(31.0, 31.0).radius(9.0).center().child(start_grid_glyph(txt)))
        .child(
            row()
                .h(29.0)
                .px(10.0)
                .radius(8.5)
                .fill(chip)
                .border(0.5, border.alpha(0.6))
                .center_y()
                .child(search_glass_glyph(muted)),
        );

    let mut dock = row().gap(5.5).center_y();
    for entry in entries.iter().take(5) {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let multi = entry.windows.len() > 1;
        let bg = if is_focused {
            active_bg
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
        let indicator = render_icon_indicator(
            is_focused,
            is_running,
            entry.is_minimized,
            multi,
            focus_ind,
            txt,
            muted,
        );
        dock = dock.child(
            col()
                .size(37.0, 37.0)
                .radius(tile_radius)
                .fill(bg)
                .border(
                    if is_focused { 0.5 } else { 0.0 },
                    if is_focused {
                        border.alpha(0.65)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .center()
                .gap(2.5)
                .child(
                    el().size(22.0, 22.0)
                        .radius(6.5)
                        .fill(oklch(0.62, 0.17, entry.accent_hue))
                        .border(0.5, Color::WHITE.alpha(0.32))
                        .center()
                        .child(
                            text(letter)
                                .font(TextStyle::new(11.0, 700.0))
                                .color(Color::WHITE),
                        ),
                )
                .child(indicator),
        );
    }

    let mut right_cluster = row().gap(5.5).center_y();
    if cfg.show_system_metrics {
        right_cluster = right_cluster
            .child(
                row()
                    .h(28.0)
                    .px(7.0)
                    .radius(7.5)
                    .fill(Color::TRANSPARENT)
                    .center_y()
                    .child(
                        text("CPU 8% · RAM 54%")
                            .live_text(&telemetry.cpu_ram_short)
                            .font(TextStyle::new(10.0, 540.0).features("'tnum' 1"))
                            .color(muted),
                    ),
            )
            .child(divider_sm(pal));
    }
    right_cluster = right_cluster.child(
        col()
            .h(28.0)
            .px(7.0)
            .radius(7.5)
            .fill(Color::TRANSPARENT)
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
                    .font(TextStyle::new(8.5, 480.0))
                    .color(muted),
            ),
    );

    match cfg.layout {
        BarLayout::SplitIslands => el()
            .key("preview-bar-strip")
            .w_full()
            .h(bar_h)
            .px(margin)
            .child(
                row().w_full().h_full().center().child(
                    island_shell("pv-center", pal, border, radius, bar_h)
                        .px(12.0)
                        .child(dock),
                ),
            )
            .child(
                row()
                    .pin(Some(margin), Some(0.0), None, Some(0.0))
                    .center_y()
                    .child(
                        island_shell("pv-left", pal, border, radius, bar_h)
                            .px(11.0)
                            .child(left_cluster),
                    ),
            )
            .child(
                row()
                    .pin(None, Some(0.0), Some(margin), Some(0.0))
                    .center_y()
                    .child(
                        island_shell("pv-right", pal, border, radius, bar_h)
                            .px(11.0)
                            .child(right_cluster),
                    ),
            ),
        BarLayout::FloatingDock => row().key("preview-bar-strip").w_full().h(bar_h).center().child(
            island_shell("pv-dock", pal, border, radius, bar_h)
                .px(13.0)
                .gap(9.0)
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
            .px(14.0)
            .fill(glass_wash.alpha(0.35))
            .border(0.5, border)
            .child(
                effect(MARK_GLASS_ISLAND)
                    .effect_backdrop(true)
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .inert(),
            )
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
