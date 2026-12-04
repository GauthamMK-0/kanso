//! Seelen-UI-inspired **Liquid Glass** & **Frozen Glass** Replacement Taskbar view (`bar_overlay_view`)
//! and reusable preview strip (`render_static_preview_strip`).

use std::collections::HashMap;

use lappy_core::RgbaColor;
use lappy_taskbar::{
    BarLayout, BarPosition, BarThemePalette, GlassStyle, ReplacementTaskbarConfig,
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
                .fill(rgba_to_color(pal.surface).alpha(0.35))
                .border(0.85, rgba_to_color(pal.border))
                .shadow(3.0, 12.0, Color::BLACK.alpha(0.38))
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

    let left_cluster = build_left_cluster_overlay(pal, accent);
    let center_dock =
        build_center_dock_overlay(&s.entries, &s.icons, s.dragging.as_ref(), pal, accent, bar_h);
    let right_cluster = build_right_cluster_overlay(&s.telemetry, cfg, pal, accent);

    match cfg.layout {
        BarLayout::SplitIslands => {
            let left_island = island_shell("island-left", glass_wash, border, radius, bar_h)
                .hit()
                .px(9.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(left_cluster);

            let center_island = island_shell("island-center", glass_wash, border, radius, bar_h)
                .hit()
                .px(10.0)
                .on_secondary_press(|st: &mut BarOverlayState, press, tx| {
                    open_bar_context_menu(st, press, tx);
                })
                .child(center_dock);

            let right_island = island_shell("island-right", glass_wash, border, radius, bar_h)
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
            let dock = island_shell("floating-dock-pill", glass_wash, border, radius, bar_h)
                .hit()
                .px(11.0)
                .gap(9.0)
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
                .px(14.0)
                .fill(glass_wash)
                .border(0.75, border)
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

fn island_shell(key: &str, surface: Color, border: Color, radius: f32, bar_h: f32) -> El {
    row()
        .key(key)
        .h(bar_h)
        .radius(radius)
        .clip_rounded(radius)
        .fill(surface)
        .border(0.85, border)
        .shadow(4.0, 16.0, Color::BLACK.alpha(0.36))
        .center_y()
        .motion(motion::SNAPPY)
        .child(
            effect(MARK_GLASS_ISLAND)
                .effect_backdrop(true)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .inert(),
        )
}

fn divider(pal: BarThemePalette) -> El {
    el().w(1.0)
        .h(22.0)
        .radius(0.5)
        .fill(rgba_to_color(pal.border).alpha(0.65))
}

fn start_grid_glyph(accent: Color, text_col: Color) -> El {
    let sq = |c: Color| el().size(6.5, 6.5).radius(1.6).fill(c);
    col()
        .gap(2.0)
        .child(row().gap(2.0).child(sq(accent)).child(sq(text_col.alpha(0.92))))
        .child(row().gap(2.0).child(sq(text_col.alpha(0.92))).child(sq(accent)))
}

fn search_glass_glyph(muted: Color) -> El {
    row()
        .center_y()
        .gap(6.0)
        .child(
            el().size(11.0, 11.0)
                .radius(5.5)
                .border(1.4, muted.alpha(0.9))
                .fill(Color::TRANSPARENT),
        )
        .child(
            text("Search")
                .font(TextStyle::new(11.0, 540.0))
                .color(muted),
        )
}

fn build_left_cluster_overlay(pal: BarThemePalette, accent: Color) -> El {
    let chip = rgba_to_color(pal.chip_bg);
    let hover = accent.alpha(0.28);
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
                .size(35.0, 35.0)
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
                .h(33.0)
                .px(11.0)
                .radius(9.5)
                .fill(chip)
                .hover(hover)
                .press_scale(0.95)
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
                .size(33.0, 33.0)
                .radius(9.5)
                .hover(hover)
                .press_scale(0.92)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_task_view())
                .child(
                    row()
                        .gap(2.0)
                        .center_y()
                        .child(el().size(6.0, 10.0).radius(1.5).border(1.2, muted))
                        .child(el().size(6.0, 10.0).radius(1.5).fill(accent.alpha(0.75)))
                        .a11y_hidden(),
                ),
        )
}

fn build_center_dock_overlay(
    entries: &[TaskbarEntry],
    icons: &HashMap<String, Pixels>,
    dragging: Option<&DragIconState>,
    pal: BarThemePalette,
    accent: Color,
    bar_h: f32,
) -> El {
    let dock_gap = 4.5_f32;
    let mut row_dock = row().key("center-app-dock").gap(dock_gap).center_y();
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

    let tile_sz = (bar_h - 8.0).clamp(34.0, 46.0);
    let icon_sz = (bar_h * 0.54).clamp(22.0, 30.0);
    let slot_stride = tile_sz + dock_gap;
    let visible_len = entries.len().min(15);

    for (idx, entry) in entries.iter().take(15).enumerate() {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let is_min = entry.is_minimized;
        let multi = entry.windows.len() > 1;
        let is_dragging_this = dragging.is_some_and(|d| d.entry_id == entry.id && d.moved);

        let tile_bg = if is_dragging_this {
            accent.alpha(0.30)
        } else if is_focused {
            active_bg
        } else if is_running {
            chip
        } else {
            Color::TRANSPARENT
        };
        let tile_border = if is_dragging_this {
            accent
        } else if is_focused {
            accent.alpha(0.78)
        } else if is_running {
            rgba_to_color(pal.border).alpha(0.45)
        } else {
            Color::TRANSPARENT
        };

        let icon_node = if let Some(pixels) = icons.get(&entry.icon_key) {
            el()
                .size(icon_sz, icon_sz)
                .radius(6.5)
                .clip_rounded(6.5)
                .shadow(1.5, 4.0, Color::BLACK.alpha(0.32))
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
                .size(icon_sz, icon_sz)
                .radius(7.0)
                .fill(oklch(0.62, 0.17, entry.accent_hue))
                .border(0.6, Color::WHITE.alpha(0.35))
                .shadow(1.5, 4.0, Color::BLACK.alpha(0.28))
                .center()
                .child(
                    text(letter)
                        .font(TextStyle::new(12.0, 700.0))
                        .color(Color::WHITE)
                        .a11y_hidden(),
                )
        };

        let indicator = if is_focused {
            if multi {
                row()
                    .gap(2.0)
                    .child(el().size(13.0, 3.0).radius(1.5).fill(accent))
                    .child(el().size(4.0, 3.0).radius(1.5).fill(accent.alpha(0.75)))
            } else {
                row().child(el().size(16.0, 3.0).radius(1.5).fill(accent))
            }
        } else if is_running && !is_min {
            if multi {
                row()
                    .gap(2.0)
                    .child(el().size(6.0, 3.0).radius(1.5).fill(txt.alpha(0.82)))
                    .child(el().size(3.5, 3.0).radius(1.5).fill(txt.alpha(0.55)))
            } else {
                row().child(el().size(7.0, 3.0).radius(1.5).fill(txt.alpha(0.82)))
            }
        } else if is_running {
            row().child(el().size(4.0, 3.0).radius(1.5).fill(muted.alpha(0.65)))
        } else {
            row().child(el().size(4.0, 3.0).fill(Color::TRANSPARENT))
        };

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
                .radius(11.0)
                .fill(tile_bg)
                .border(
                    if is_dragging_this {
                        1.3
                    } else if is_focused || is_running {
                        0.85
                    } else {
                        0.0
                    },
                    tile_border,
                )
                .hover(accent.alpha(0.24))
                .press_scale(0.90)
                .scale(if is_dragging_this { 1.07 } else { 1.0 })
                .motion(motion::SNAPPY)
                .center()
                .gap(2.5)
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
    accent: Color,
) -> El {
    let chip = rgba_to_color(pal.chip_bg);
    let hover = accent.alpha(0.26);
    let txt = rgba_to_color(pal.text);
    let muted = rgba_to_color(pal.text_muted);

    let mut row_right = row().key("right-cluster").gap(6.0).center_y();

    if cfg.show_system_metrics {
        row_right = row_right.child(
            row()
                .key("btn-telemetry")
                .h(31.0)
                .px(10.0)
                .radius(8.5)
                .fill(chip)
                .center_y()
                .child(
                    text("CPU 99% · RAM 99%")
                        .live_text(&telemetry.cpu_ram_short)
                        .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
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
                .h(31.0)
                .px(9.0)
                .radius(8.5)
                .fill(chip)
                .hover(hover)
                .press_scale(0.95)
                .center_y()
                .on_press(|_: &mut BarOverlayState| actions::open_quick_settings())
                .child(
                    text("⚡100%")
                        .live_text(&telemetry.battery_text)
                        .font(TextStyle::new(10.5, 600.0).features("'tnum' 1"))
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
                .h(35.0)
                .px(10.0)
                .radius(8.5)
                .fill(if pal.dark { Color::TRANSPARENT } else { chip })
                .hover(hover)
                .press_scale(0.95)
                .center()
                .on_press(|_: &mut BarOverlayState| actions::open_notifications())
                .child(
                    text("88:88")
                        .live_text(&telemetry.clock_hm)
                        .font(TextStyle::new(11.5, 670.0).features("'tnum' 1"))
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
        .child(
            el()
                .key("btn-open-settings")
                .role("button")
                .label("Taskbar Settings")
                .focusable(true)
                .size(31.0, 31.0)
                .radius(8.5)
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
                        .font(TextStyle::new(14.0, 600.0))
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
                .fill(rgba_to_color(pal.border).alpha(0.75))
                .hover(accent)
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

    let left_cluster = row()
        .gap(5.0)
        .center_y()
        .child(
            el().size(33.0, 33.0)
                .radius(9.5)
                .fill(chip)
                .center()
                .child(start_grid_glyph(accent, txt)),
        )
        .child(
            row()
                .h(31.0)
                .px(10.0)
                .radius(8.5)
                .fill(chip)
                .center_y()
                .child(search_glass_glyph(muted)),
        );

    let mut dock = row().gap(4.5).center_y();
    for entry in entries.iter().take(5) {
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let multi = entry.windows.len() > 1;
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
        let indicator = if is_focused {
            if multi {
                row()
                    .gap(2.0)
                    .child(el().size(12.0, 3.0).radius(1.5).fill(accent))
                    .child(el().size(4.0, 3.0).radius(1.5).fill(accent.alpha(0.75)))
            } else {
                row().child(el().size(15.0, 3.0).radius(1.5).fill(accent))
            }
        } else if is_running {
            row().child(el().size(6.0, 3.0).radius(1.5).fill(txt.alpha(0.78)))
        } else {
            row().child(el().size(4.0, 3.0).fill(Color::TRANSPARENT))
        };
        dock = dock.child(
            col()
                .size(37.0, 37.0)
                .radius(10.0)
                .fill(bg)
                .border(if is_focused { 0.85 } else { 0.0 }, accent.alpha(0.75))
                .center()
                .gap(2.0)
                .child(
                    el().size(22.0, 22.0)
                        .radius(6.0)
                        .fill(oklch(0.62, 0.17, entry.accent_hue))
                        .border(0.6, Color::WHITE.alpha(0.4))
                        .shadow(1.5, 4.0, Color::BLACK.alpha(0.28))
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

    let mut right_cluster = row().gap(5.0).center_y();
    if cfg.show_system_metrics {
        right_cluster = right_cluster.child(
            row()
                .h(29.0)
                .px(8.5)
                .radius(8.0)
                .fill(chip)
                .center_y()
                .child(
                    text("CPU 8% · RAM 54%")
                        .live_text(&telemetry.cpu_ram_short)
                        .font(TextStyle::new(10.0, 560.0).features("'tnum' 1"))
                        .color(muted),
                ),
        );
    }
    right_cluster = right_cluster.child(
        col()
            .h(29.0)
            .px(8.5)
            .radius(8.0)
            .fill(if pal.dark { Color::TRANSPARENT } else { chip })
            .center()
            .child(
                text("14:48")
                    .live_text(&telemetry.clock_hm)
                    .font(TextStyle::new(11.0, 670.0).features("'tnum' 1"))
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
                    island_shell("pv-center", glass_wash, border, radius, bar_h)
                        .px(9.0)
                        .child(dock),
                ),
            )
            .child(
                row()
                    .pin(Some(margin), Some(0.0), None, Some(0.0))
                    .center_y()
                    .child(
                        island_shell("pv-left", glass_wash, border, radius, bar_h)
                            .px(8.0)
                            .child(left_cluster),
                    ),
            )
            .child(
                row()
                    .pin(None, Some(0.0), Some(margin), Some(0.0))
                    .center_y()
                    .child(
                        island_shell("pv-right", glass_wash, border, radius, bar_h)
                            .px(8.0)
                            .child(right_cluster),
                    ),
            ),
        BarLayout::FloatingDock => row().key("preview-bar-strip").w_full().h(bar_h).center().child(
            island_shell("pv-dock", glass_wash, border, radius, bar_h)
                .px(10.0)
                .gap(8.0)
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
            .px(12.0)
            .fill(glass_wash)
            .border(0.75, border)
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
