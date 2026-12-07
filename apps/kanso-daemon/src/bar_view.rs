//! Declarative `kanso-ui` taskbar view builder (pure Rust, unit-testable).

use kanso_core::RgbaColor;
use kanso_taskbar::{
    BarLayout, BarPosition, BarThemePalette, ReplacementTaskbarConfig, TaskbarEntry,
};
use kanso_ui::{Align, GlassAppearance, Insets, TextStyle, UiNode};
use kanso_win32::SystemMetricsSnapshot;

fn glass_for_config(cfg: &ReplacementTaskbarConfig, pal: BarThemePalette) -> GlassAppearance {
    let gp = cfg.resolved_glass_params();
    use kanso_taskbar::GlassStyle;

    // Calibrate true iOS 26 Liquid Glass: crystal-clear optical center, vivid backdrop color bleed,
    // sheer tint, curved Snell edge refraction, and subtle RGB prism dispersion.
    let (blur_sigma_pt, refraction, dispersion, vibrancy, tint_alpha, rim_alpha) =
        match cfg.glass_style {
            GlassStyle::LiquidGlass => (
                2.6,
                0.52,
                0.26,
                1.52,
                if pal.dark { 0.11 } else { 0.16 },
                if pal.dark { 0.72 } else { 0.92 },
            ),
            GlassStyle::CrystalPrism => (
                1.1,
                0.68,
                0.42,
                1.62,
                if pal.dark { 0.06 } else { 0.10 },
                if pal.dark { 0.88 } else { 1.0 },
            ),
            GlassStyle::FrozenGlass => (
                12.5,
                0.20,
                0.06,
                1.28,
                if pal.dark { 0.28 } else { 0.42 },
                if pal.dark { 0.52 } else { 0.78 },
            ),
            GlassStyle::SmokedGlass => (
                9.5,
                0.14,
                0.04,
                1.15,
                if pal.dark { 0.48 } else { 0.55 },
                if pal.dark { 0.36 } else { 0.62 },
            ),
        };

    GlassAppearance {
        blur_sigma_pt,
        bevel_pt: gp.bevel_pt.clamp(6.0, 16.0),
        refraction,
        dispersion,
        vibrancy,
        is_dark: pal.dark,
        tint: pal.glass_tint.with_alpha(tint_alpha),
        specular_rim: RgbaColor::rgb(255, 255, 255).with_alpha(rim_alpha),
        border: pal.border,
        border_width: 0.75,
        shadow_alpha: if pal.dark { 0.38 } else { 0.20 },
    }
}

fn divider(pal: BarThemePalette, h: f32) -> UiNode {
    UiNode::row()
        .size(1.0, h)
        .radius(0.5)
        .fill(pal.border.with_alpha(0.65))
}

fn build_left_cluster(pal: BarThemePalette, hovered_id: Option<&str>) -> UiNode {
    let btn_fill = |id: &str, default_bg: RgbaColor| {
        if hovered_id == Some(id) {
            pal.active_chip_bg
        } else {
            default_bg
        }
    };

    // 2×2 Start grid icon
    let sq = |a: f32| {
        UiNode::row()
            .size(6.0, 6.0)
            .radius(1.5)
            .fill(pal.text.with_alpha(a))
    };
    let start_glyph = UiNode::col()
        .gap(2.0)
        .align_items(Align::Center)
        .justify(Align::Center)
        .child(UiNode::row().gap(2.0).child(sq(0.95)).child(sq(0.72)))
        .child(UiNode::row().gap(2.0).child(sq(0.72)).child(sq(0.95)));

    let start_btn = UiNode::row()
        .hit_id("btn-win-start")
        .size(34.0, 34.0)
        .radius(10.0)
        .justify(Align::Center)
        .align_items(Align::Center)
        .fill(btn_fill("btn-win-start", RgbaColor::new(0, 0, 0, 0)))
        .child(start_glyph);

    let search_btn = UiNode::row()
        .hit_id("btn-win-search")
        .h(32.0)
        .pad(Insets::xy(10.0, 0.0))
        .gap(6.0)
        .radius(9.5)
        .align_items(Align::Center)
        .fill(btn_fill("btn-win-search", pal.chip_bg))
        .border(0.5, pal.border.with_alpha(0.6))
        .child(
            UiNode::row()
                .size(10.0, 10.0)
                .radius(5.0)
                .border(1.3, pal.text_muted),
        )
        .child(UiNode::label(
            "Search",
            TextStyle::new(11.0, 500, pal.text_muted),
        ));

    let taskview_btn = UiNode::row()
        .hit_id("btn-win-taskview")
        .size(32.0, 32.0)
        .radius(9.5)
        .justify(Align::Center)
        .align_items(Align::Center)
        .gap(2.0)
        .fill(btn_fill("btn-win-taskview", RgbaColor::new(0, 0, 0, 0)))
        .child(
            UiNode::row()
                .size(6.0, 10.0)
                .radius(1.5)
                .border(1.1, pal.text_muted),
        )
        .child(
            UiNode::row()
                .size(6.0, 10.0)
                .radius(1.5)
                .fill(pal.text_muted.with_alpha(0.75)),
        );

    UiNode::row()
        .gap(5.0)
        .align_items(Align::Center)
        .child(start_btn)
        .child(search_btn)
        .child(taskview_btn)
}

fn build_center_dock(
    entries: &[TaskbarEntry],
    hovered_id: Option<&str>,
    dragging_id: Option<&str>,
    pal: BarThemePalette,
    bar_h: f32,
    outer_radius: f32,
) -> UiNode {
    let mut dock = UiNode::row().gap(6.0).align_items(Align::Center);
    if entries.is_empty() {
        return dock.child(UiNode::label(
            "No open windows",
            TextStyle::new(11.0, 500, pal.text_muted),
        ));
    }

    let tile_sz = (bar_h - 10.0).clamp(36.0, 46.0);
    let icon_sz = (bar_h * 0.54).clamp(24.0, 30.0);
    let tile_radius = (outer_radius - 6.0).clamp(9.0, 13.0);

    for entry in entries.iter().take(15) {
        let hit = format!("entry:{}", entry.id);
        let is_running = !entry.windows.is_empty();
        let is_focused = entry.is_focused;
        let is_min = entry.is_minimized;
        let multi = entry.windows.len() > 1;
        let is_hovered = hovered_id == Some(hit.as_str());
        let is_dragging = dragging_id == Some(entry.id.as_str());

        let tile_bg = if is_dragging {
            pal.text.with_alpha(0.22)
        } else if is_focused {
            pal.active_chip_bg
        } else if is_hovered {
            pal.chip_bg
        } else {
            RgbaColor::new(0, 0, 0, 0)
        };

        let letter = entry
            .label
            .chars()
            .next()
            .unwrap_or('A')
            .to_uppercase()
            .to_string();

        let fallback_bg = if pal.dark {
            RgbaColor::rgb(52, 92, 148)
        } else {
            RgbaColor::rgb(37, 99, 235)
        };

        let icon_node = UiNode::icon(entry.icon_key.clone(), icon_sz)
            .radius(6.0)
            .with_fallback_badge(letter, fallback_bg);

        let indicator = if is_focused {
            let mut ind = UiNode::row().gap(2.0).child(
                UiNode::row()
                    .size(12.0, 2.5)
                    .radius(1.25)
                    .fill(pal.text.with_alpha(0.95)),
            );
            if multi {
                ind = ind.child(
                    UiNode::row()
                        .size(3.5, 2.5)
                        .radius(1.25)
                        .fill(pal.text.with_alpha(0.65)),
                );
            }
            ind
        } else if is_running && !is_min {
            let mut ind = UiNode::row().gap(2.0).child(
                UiNode::row()
                    .size(5.0, 2.5)
                    .radius(1.25)
                    .fill(pal.text.with_alpha(0.62)),
            );
            if multi {
                ind = ind.child(
                    UiNode::row()
                        .size(3.0, 2.5)
                        .radius(1.25)
                        .fill(pal.text.with_alpha(0.42)),
                );
            }
            ind
        } else if is_running {
            UiNode::row()
                .size(3.0, 2.5)
                .radius(1.25)
                .fill(pal.text_muted.with_alpha(0.5))
        } else {
            UiNode::row().size(3.0, 2.5)
        };

        let mut tile = UiNode::col()
            .hit_id(hit)
            .size(tile_sz, tile_sz)
            .radius(tile_radius)
            .justify(Align::Center)
            .align_items(Align::Center)
            .gap(3.0)
            .fill(tile_bg)
            .child(icon_node)
            .child(indicator);

        if is_focused || is_dragging {
            tile = tile.border(0.6, pal.border.with_alpha(0.75));
        }
        dock = dock.child(tile);
    }

    dock
}

fn build_right_cluster(
    telemetry: &SystemMetricsSnapshot,
    cfg: &ReplacementTaskbarConfig,
    pal: BarThemePalette,
    hovered_id: Option<&str>,
) -> UiNode {
    let btn_fill = |id: &str| {
        if hovered_id == Some(id) {
            pal.active_chip_bg
        } else {
            RgbaColor::new(0, 0, 0, 0)
        }
    };

    let mut right = UiNode::row().gap(6.0).align_items(Align::Center);

    if cfg.show_system_metrics {
        let cpu_ram = format!(
            "CPU {:>2.0}% · RAM {:>2}%",
            telemetry.cpu_usage_pct.clamp(0.0, 99.0),
            telemetry.memory_load_pct.min(99)
        );
        right = right
            .child(
                UiNode::row()
                    .h(30.0)
                    .pad(Insets::xy(6.0, 0.0))
                    .align_items(Align::Center)
                    .child(UiNode::label(
                        cpu_ram,
                        TextStyle::new(10.5, 500, pal.text_muted).tabular(),
                    )),
            )
            .child(divider(pal, 16.0));
    }

    let bat_label = match telemetry.battery_pct {
        Some(pct) if telemetry.battery_charging => format!("+{pct}%"),
        Some(pct) => format!("{pct}%"),
        None => "AC".to_owned(),
    };
    let quick_btn = UiNode::row()
        .hit_id("btn-quick-settings")
        .h(30.0)
        .pad(Insets::xy(7.0, 0.0))
        .radius(8.0)
        .align_items(Align::Center)
        .fill(btn_fill("btn-quick-settings"))
        .child(UiNode::label(
            bat_label,
            TextStyle::new(10.5, 600, pal.text).tabular(),
        ));

    let clock_btn = UiNode::col()
        .hit_id("btn-clock-notify")
        .h(34.0)
        .pad(Insets::xy(7.0, 0.0))
        .radius(8.0)
        .justify(Align::Center)
        .align_items(Align::Center)
        .fill(btn_fill("btn-clock-notify"))
        .child(UiNode::label(
            &telemetry.clock_hm,
            TextStyle::new(11.5, 650, pal.text).centered().tabular(),
        ))
        .child(UiNode::label(
            &telemetry.date_short,
            TextStyle::new(9.0, 500, pal.text_muted).centered(),
        ));

    let show_desktop = UiNode::row()
        .hit_id("btn-show-desktop")
        .size(5.0, 22.0)
        .radius(2.5)
        .fill(if hovered_id == Some("btn-show-desktop") {
            pal.text.with_alpha(0.9)
        } else {
            pal.border.with_alpha(0.85)
        });

    right
        .child(quick_btn)
        .child(divider(pal, 16.0))
        .child(clock_btn)
        .child(divider(pal, 16.0))
        .child(show_desktop)
}

/// Builds the complete declarative `UiNode` tree for the taskbar overlay canvas.
#[must_use]
pub fn build_taskbar_tree(
    cfg: &ReplacementTaskbarConfig,
    entries: &[TaskbarEntry],
    telemetry: &SystemMetricsSnapshot,
    hovered_id: Option<&str>,
    dragging_id: Option<&str>,
    bar_visible: bool,
    canvas_w_pt: f32,
    canvas_h_pt: f32,
) -> UiNode {
    if !bar_visible {
        // Hidden in auto-hide mode: emit empty transparent non-interactive tree (100% click-through).
        return UiNode::row().size(canvas_w_pt, canvas_h_pt);
    }

    let pal = cfg.theme.palette();
    let glass = glass_for_config(cfg, pal);
    let margin = cfg.effective_margin();
    let bar_h = cfg.bar_height.clamp(42.0, 64.0);
    let radius = cfg.effective_radius();

    let left_cluster = build_left_cluster(pal, hovered_id);
    let center_dock = build_center_dock(entries, hovered_id, dragging_id, pal, bar_h, radius);
    let right_cluster = build_right_cluster(telemetry, cfg, pal, hovered_id);

    let strip = match cfg.layout {
        BarLayout::SplitIslands => {
            let left_island = UiNode::row()
                .hit_id("island-left")
                .h(bar_h)
                .pad(Insets::xy(10.0, 0.0))
                .radius(radius)
                .glass(glass)
                .align_items(Align::Center)
                .child(left_cluster);

            let center_island = UiNode::row()
                .hit_id("island-center")
                .h(bar_h)
                .pad(Insets::xy(12.0, 0.0))
                .radius(radius)
                .glass(glass)
                .align_items(Align::Center)
                .child(center_dock);

            let right_island = UiNode::row()
                .hit_id("island-right")
                .h(bar_h)
                .pad(Insets::xy(10.0, 0.0))
                .radius(radius)
                .glass(glass)
                .align_items(Align::Center)
                .child(right_cluster);

            UiNode::row()
                .w(canvas_w_pt)
                .h(bar_h)
                .pad(Insets::xy(margin, 0.0))
                .justify(Align::SpaceBetween)
                .align_items(Align::Center)
                .child(left_island)
                .child(center_island)
                .child(right_island)
        }
        BarLayout::FloatingDock => {
            let dock = UiNode::row()
                .hit_id("island-dock")
                .h(bar_h)
                .pad(Insets::xy(14.0, 0.0))
                .gap(10.0)
                .radius(radius)
                .glass(glass)
                .align_items(Align::Center)
                .child(left_cluster)
                .child(divider(pal, 20.0))
                .child(center_dock)
                .child(divider(pal, 20.0))
                .child(right_cluster);

            UiNode::row()
                .w(canvas_w_pt)
                .h(bar_h)
                .justify(Align::Center)
                .align_items(Align::Center)
                .child(dock)
        }
        BarLayout::FullBar => UiNode::row()
            .hit_id("island-full")
            .w(canvas_w_pt)
            .h(bar_h)
            .pad(Insets::xy(14.0, 0.0))
            .radius(0.0)
            .glass(glass)
            .justify(Align::SpaceBetween)
            .align_items(Align::Center)
            .child(left_cluster)
            .child(center_dock)
            .child(right_cluster),
    };

    let root_pad = match cfg.position {
        BarPosition::Bottom => Insets {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: margin,
        },
        BarPosition::Top => Insets {
            left: 0.0,
            top: margin,
            right: 0.0,
            bottom: 0.0,
        },
    };
    let v_align = match cfg.position {
        BarPosition::Bottom => Align::End,
        BarPosition::Top => Align::Start,
    };

    UiNode::col()
        .size(canvas_w_pt, canvas_h_pt)
        .pad(root_pad)
        .justify(v_align)
        .align_items(Align::Stretch)
        .child(strip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanso_taskbar::sample_taskbar_entries;
    use kanso_ui::layout::compute_layout;

    #[test]
    fn taskbar_tree_renders_all_layouts_and_click_through_when_hidden() {
        let entries = sample_taskbar_entries();
        let telemetry = SystemMetricsSnapshot {
            cpu_usage_pct: 14.0,
            memory_load_pct: 52,
            memory_used_gb: 8.3,
            memory_total_gb: 16.0,
            clock_hm: "10:45".to_owned(),
            date_short: "Mon, Dec 7".to_owned(),
            battery_pct: Some(88),
            battery_charging: false,
        };

        let mut cfg = ReplacementTaskbarConfig::default();
        for layout in [BarLayout::SplitIslands, BarLayout::FloatingDock, BarLayout::FullBar] {
            cfg.layout = layout;
            let tree = build_taskbar_tree(&cfg, &entries, &telemetry, None, None, true, 1707.0, 62.0);
            let res = compute_layout(&tree, 1707.0, 62.0);
            assert!(res.hit_regions.iter().any(|h| h.id == "btn-win-start"));
            assert!(res.hit_regions.iter().any(|h| h.id == "btn-clock-notify"));
            assert!(res.hit_regions.iter().any(|h| h.id == "entry:sample-zen"));
        }

        // Hidden bar must have zero interactive rects (100% click-through).
        let hidden_tree =
            build_taskbar_tree(&cfg, &entries, &telemetry, None, None, false, 1707.0, 62.0);
        let hidden_res = compute_layout(&hidden_tree, 1707.0, 62.0);
        assert!(hidden_res.interactive_rects.is_empty());
        assert!(hidden_res.commands.is_empty());
    }
}
