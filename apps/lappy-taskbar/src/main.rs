//! **LappyTools Replacement Taskbar** — Seelen-UI-inspired Windows 11 Taskbar Replacement
//!
//! - Live desktop replacement: `.\run-studio.bat` or `cargo run -p lappy-taskbar-app`
//! - Open Settings window immediately: `--settings`
//! - Restore native Windows taskbar immediately: `--restore`
//! - Headless snapshots: `--snap taskbar-islands.png --scene islands --scale 2`

pub mod bar_ui;
pub mod settings_ui;
pub mod state;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lappy_taskbar::{
    BarLayout, BarTheme, ReplacementTaskbarConfig, TaskbarEntry, merge_taskbar_entries,
};
use lappy_win32::{
    SystemTelemetrySampler, discover_pinned_shortcuts, enumerate_taskbar_windows,
    extract_file_icon_rgba, extract_window_icon_rgba, init_com_apartment, shell,
};
use rune::{
    Align, App, AppHandle, AppSpec, DisplayTarget, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, Pixels, ScreenEdge, Tray, TrayEvent, TrayIcon,
    TrayItem, TraySpec,
};

use crate::bar_ui::bar_overlay_view;
use crate::settings_ui::settings_view;
use crate::state::{BarOverlayState, LiveTelemetry, SettingsState};

fn make_tray_icon_pixels() -> TrayIcon {
    // Crisp 16x16 cyan-accent LappyTools tray icon
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let in_box = (2..=13).contains(&x) && (2..=13).contains(&y);
            let in_grid = ((4..=7).contains(&x) || (9..=12).contains(&x))
                && ((4..=7).contains(&y) || (9..=12).contains(&y));
            if in_grid {
                rgba.extend_from_slice(&[245, 250, 255, 255]);
            } else if in_box {
                rgba.extend_from_slice(&[14, 165, 233, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    TrayIcon::rgba(16, 16, rgba)
}

fn entry_signature(entries: &[TaskbarEntry]) -> Vec<(String, String, bool, bool, usize)> {
    entries
        .iter()
        .map(|e| {
            (
                e.id.clone(),
                e.tooltip.clone(),
                e.is_focused,
                e.is_minimized,
                e.windows.len(),
            )
        })
        .collect()
}

fn spawn_desktop_poller(
    bar_handle: OverlayHandle<BarOverlayState>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    telemetry: LiveTelemetry,
) {
    std::thread::spawn(move || {
        init_com_apartment();

        let self_pid = std::process::id();
        let mut sampler = SystemTelemetrySampler::new();
        let mut pinned = discover_pinned_shortcuts();
        let mut icon_cache: HashMap<String, Pixels> = HashMap::new();
        let mut last_sig = Vec::new();
        let mut last_icon_count = 0usize;
        let mut tick: u32 = 0;

        loop {
            let cfg = shared_config
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();

            if cfg.hide_native_taskbar {
                shell::keep_native_taskbar_hidden(cfg.include_secondary_monitors);
            }

            // Refresh pinned .lnk shortcuts every 10 seconds (40 ticks * 250ms)
            if tick.is_multiple_of(40) {
                pinned = discover_pinned_shortcuts();
            }

            let windows = enumerate_taskbar_windows(self_pid);
            let entries = merge_taskbar_entries(&pinned, &windows, cfg.show_pinned_apps);

            // Lazily extract and cache 32x32 RGBA app icons cleanly
            let mut newly_extracted = false;
            for entry in &entries {
                if icon_cache.contains_key(&entry.icon_key) || entry.icon_key.is_empty() {
                    continue;
                }
                let rgba_opt = if let Some(win) = entry.windows.first() {
                    extract_window_icon_rgba(win.hwnd, &win.exe_path)
                } else if let Some(ref lnk) = entry.launch_path {
                    extract_file_icon_rgba(lnk)
                } else {
                    extract_file_icon_rgba(&entry.icon_key)
                };

                if let Some(rgba) = rgba_opt {
                    let px = Pixels::new();
                    px.set(32, 32, rgba);
                    icon_cache.insert(entry.icon_key.clone(), px);
                    newly_extracted = true;
                }
            }

            let sig = entry_signature(&entries);
            if sig != last_sig || newly_extracted || icon_cache.len() != last_icon_count {
                last_sig = sig;
                last_icon_count = icon_cache.len();
                let next_entries = entries;
                let next_icons = icon_cache.clone();
                bar_handle.update(move |st, _| {
                    st.entries = next_entries;
                    st.icons = next_icons;
                });
            }

            // Sample CPU, RAM, Battery & Clock every 1 second
            if tick.is_multiple_of(4) {
                let snap = sampler.sample_live();
                telemetry.publish(&snap);
            }

            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

fn spawn_tray_controller(
    app_handle: AppHandle<SettingsState>,
    bar_handle: OverlayHandle<BarOverlayState>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
) -> Option<Tray> {
    let spec = TraySpec::new(
        "com.lappytools.taskbar",
        "LappyTools Taskbar",
        make_tray_icon_pixels(),
    )
    .tooltip("LappyTools Replacement Taskbar (Right-click for options)")
    .menu(vec![
        TrayItem::action("settings", "Open Taskbar Settings"),
        TrayItem::action("toggle-native", "Toggle Native Windows Taskbar"),
        TrayItem::Separator,
        TrayItem::action("restore-quit", "Restore Windows Taskbar & Quit"),
    ]);

    Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => {
            app_handle.open();
            app_handle.focus();
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "settings" => {
                app_handle.open();
                app_handle.focus();
            }
            "toggle-native" => {
                if let Ok(mut guard) = shared_config.lock() {
                    guard.hide_native_taskbar = !guard.hide_native_taskbar;
                    let updated = guard.clone();
                    drop(guard);
                    if updated.hide_native_taskbar {
                        shell::hide_native_taskbar(updated.include_secondary_monitors);
                    } else {
                        shell::restore_native_taskbar_now();
                    }
                    let cfg_bar = updated.clone();
                    bar_handle.update(move |st, _| st.config = cfg_bar);
                    app_handle.update(move |st, _| st.config = updated);
                }
            }
            "restore-quit" => {
                shell::restore_native_taskbar_now();
                app_handle.quit();
            }
            _ => {}
        },
        _ => {}
    })
    .ok()
}

fn main() {
    if std::env::args().any(|a| a == "--restore") {
        shell::restore_native_taskbar_now();
        println!("Restored native Windows taskbar and screen work area.");
        return;
    }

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
    let open_settings_now = std::env::args().any(|a| a == "--settings");

    if !is_headless && !rune::single_instance("com.lappytools.taskbar") {
        return;
    }

    if !is_headless {
        shell::install_emergency_restore_hooks();
    }

    let monitor = shell::primary_monitor_geometry();
    let initial_config = ReplacementTaskbarConfig::default();
    let shared_config = Arc::new(Mutex::new(initial_config.clone()));
    let shared_telemetry = LiveTelemetry::default();

    let spec = AppSpec::<SettingsState> {
        min_size: Some((700.0, 500.0)),
        scenes: &[
            ("islands", |s| {
                s.is_headless = true;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::ObsidianGlass;
            }),
            ("dock", |s| {
                s.is_headless = true;
                s.config.layout = BarLayout::FloatingDock;
                s.config.theme = BarTheme::MidnightFrost;
            }),
            ("full-bar", |s| {
                s.is_headless = true;
                s.config.layout = BarLayout::FullBar;
                s.config.theme = BarTheme::EmeraldCarbon;
            }),
            ("light", |s| {
                s.is_headless = true;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::DaylightGlass;
            }),
        ],
        ..AppSpec::new(
            "LappyTools Taskbar Settings",
            (780.0, 680.0),
            SettingsState::default,
            settings_view,
        )
    };

    let mut app = App::new(spec)
        .keep_running()
        .on_quit(|_, _| {
            shell::restore_native_taskbar_now();
        });

    if !is_headless && !open_settings_now {
        app = app.windowless();
    }

    let overlay_spec = OverlaySpec {
        name: "LappyTools Replacement Taskbar",
        size: (monitor.width_pt, initial_config.canvas_height_pt()),
        edge: ScreenEdge::Bottom,
        margin: 0.0,
        align: Align::Center,
        inset: 0.0,
        interactive: true,
        view: bar_overlay_view,
    }
    .options(OverlayOptions {
        placement: Some(OverlayPlacement::Edge {
            edge: ScreenEdge::Bottom,
            margin: 0.0,
            align: Align::Center,
            inset: 0.0,
        }),
        display: DisplayTarget::Primary,
        level: OverlayLevel::AboveStatus,
        input: OverlayInput::Regions,
        ..OverlayOptions::default()
    });

    let app_handle = app.handle();
    let bar_state = BarOverlayState {
        config: initial_config.clone(),
        telemetry: shared_telemetry.clone(),
        app_handle: Some(app_handle.clone()),
        shared_config: shared_config.clone(),
        monitor_width_pt: monitor.width_pt,
        ..BarOverlayState::default()
    };
    let bar_handle = app.overlay(overlay_spec, bar_state);

    let _tray_guard = if !is_headless {
        spawn_tray_controller(app_handle, bar_handle.clone(), shared_config.clone())
    } else {
        None
    };

    let bar_for_init = bar_handle.clone();
    let cfg_for_init = shared_config.clone();
    let telem_for_init = shared_telemetry.clone();
    let monitor_w = monitor.width_pt;

    app.init(move || {
        let mut settings = SettingsState {
            config: initial_config,
            telemetry: telem_for_init.clone(),
            bar_handle: Some(bar_for_init.clone()),
            shared_config: cfg_for_init.clone(),
            monitor_width_pt: monitor_w,
            is_headless,
            ..SettingsState::default()
        };

        if !is_headless {
            settings.apply_config();
            spawn_desktop_poller(bar_for_init, cfg_for_init, telem_for_init);
        }
        settings
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use lappy_taskbar::BarPosition;
    use lappy_win32::SystemMetricsSnapshot;
    use rune::{Env, Runtime};

    #[test]
    fn settings_controls_update_layout_theme_edge_and_native_hide() {
        let mut rt = Runtime::new(
            SettingsState::default(),
            settings_view,
            (780.0, 680.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.config.layout, BarLayout::SplitIslands);

        let (dx, dy) = rt.find("floating-dock").expect("floating-dock segment");
        rt.pointer_down(dx, dy);
        rt.pointer_up(dx, dy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.layout, BarLayout::FloatingDock);

        let (lx, ly) = rt.find("Daylight").expect("Daylight theme segment");
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.theme, BarTheme::DaylightGlass);

        let (tx, ty) = rt.find("Top").expect("Top edge segment");
        rt.pointer_down(tx, ty);
        rt.pointer_up(tx, ty);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.position, BarPosition::Top);

        let (nx, ny) = rt
            .find("toggle-hide-native")
            .expect("toggle-hide-native switch");
        rt.pointer_down(nx, ny);
        rt.pointer_up(nx, ny);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.hide_native_taskbar);
    }

    #[test]
    fn bar_overlay_renders_islands_with_live_telemetry_and_hover() {
        let state = BarOverlayState::default();
        let snap = SystemMetricsSnapshot {
            cpu_usage_pct: 27.0,
            memory_load_pct: 61,
            memory_used_gb: 9.8,
            memory_total_gb: 16.0,
            clock_hm: "15:05".to_owned(),
            date_short: "Wed, Dec 2".to_owned(),
            battery_pct: Some(74),
            battery_charging: false,
        };
        state.telemetry.publish(&snap);

        let mut rt = Runtime::new(
            state,
            bar_overlay_view,
            (1920.0, 94.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);

        assert!(rt.find("btn-win-start").is_some());
        assert!(rt.find("btn-win-search").is_some());
        assert!(rt.find("btn-open-settings").is_some());
        assert!(rt.find("sample-zen").is_some());
        assert_eq!(&*rt.state.telemetry.clock_hm.get(), "15:05");
        assert_eq!(&*rt.state.telemetry.battery_text.get(), "74%");
    }
}
