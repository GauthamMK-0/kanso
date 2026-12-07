//! **LappyTools Replacement Taskbar** — Seelen-UI-inspired Windows 11 Taskbar Replacement
//! with high-res `64×64` icons and `rune-fx` Liquid Glass & Frozen Glass GPU shaders.
//!
//! - Live desktop replacement: `.\run-studio.bat` or `cargo run -p lappy-taskbar-app`
//! - Open Settings window immediately: `--settings`
//! - Restore native Windows taskbar immediately: `--restore`
//! - Headless snapshots: `--snap taskbar-liquid.png --scene liquid --scale 2`

pub mod bar_ui;
pub mod compositor;
pub mod settings_ui;
pub mod state;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lappy_taskbar::{
    AutoHideController, AutoHideTransition, BackdropPacer, BarLayout, BarPosition, BarTheme,
    GlassStyle, ReplacementTaskbarConfig, TaskbarEntry, apply_custom_order, load_custom_order,
    merge_taskbar_entries, resolve_entry_activation,
};
use lappy_win32::{
    DesktopStripCapturer, ICON_EXPORT_SIZE, MonitorGeometry, SystemTelemetrySampler,
    discover_pinned_shortcuts, enumerate_taskbar_windows, extract_file_icon_rgba,
    extract_window_icon_rgba, hotkeys, init_com_apartment, shell,
};
use rune::{
    Align, App, AppHandle, AppSpec, DisplayTarget, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, Pixels, ScreenEdge, Tray, TrayEvent, TrayIcon,
    TrayItem, TraySpec,
};

use crate::bar_ui::bar_overlay_view;
use crate::compositor::{BarGlassCompositor, SettingsGlassCompositor, SharedBackdrop};
use crate::settings_ui::settings_view;
use crate::state::{
    BarOverlayState, LiveTelemetry, SettingsState, SettingsTab, execute_resolved_action,
    sync_shell_visibility_and_work_area,
};

fn make_tray_icon_pixels() -> TrayIcon {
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
    shared_order: Arc<Mutex<Vec<String>>>,
    shared_entries: Arc<Mutex<Vec<TaskbarEntry>>>,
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

            if tick.is_multiple_of(40) {
                pinned = discover_pinned_shortcuts();
            }

            let windows = enumerate_taskbar_windows(self_pid);
            let mut entries = merge_taskbar_entries(&pinned, &windows, cfg.show_pinned_apps);
            if let Ok(order) = shared_order.lock() {
                apply_custom_order(&mut entries, &order);
            }

            // Lazily extract and cache crisp 64×64 RGBA icons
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
                    px.set(ICON_EXPORT_SIZE, ICON_EXPORT_SIZE, rgba);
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
                if let Ok(mut guard) = shared_entries.lock() {
                    *guard = next_entries.clone();
                }
                bar_handle.update(move |st, _| {
                    if st.dragging.is_none() {
                        st.entries = next_entries;
                        st.sync_shared_entries();
                    }
                    st.icons = next_icons;
                });
            }

            if tick.is_multiple_of(4) {
                let snap = sampler.sample_live();
                telemetry.publish(&snap);
            }

            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

/// Captures desktop `BGRA8` pixels directly behind the taskbar strip with persistent GDI handles
/// and updates `shared_backdrop` in place (zero allocations, zero swizzle).
fn capture_and_store_backdrop_bgra(
    capturer: &mut DesktopStripCapturer,
    cfg: &ReplacementTaskbarConfig,
    monitor: MonitorGeometry,
    shared_backdrop: &Arc<Mutex<SharedBackdrop>>,
    last_bgra: &mut Vec<u8>,
    gen_counter: &AtomicU64,
) -> bool {
    let canvas_h_px = ((cfg.canvas_height_pt() * monitor.scale).round() as i32).max(24);
    let strip_y_px = match cfg.position {
        BarPosition::Bottom => monitor.top_px + monitor.height_px - canvas_h_px,
        BarPosition::Top => monitor.top_px,
    };
    let dst_w = (monitor.width_px as u32 / 3).clamp(256, 768);
    let dst_h = (canvas_h_px as u32 / 2).clamp(24, 96);

    if capturer.capture_bgra_into(
        monitor.left_px,
        strip_y_px,
        monitor.width_px,
        canvas_h_px,
        dst_w,
        dst_h,
        last_bgra,
    ) {
        let next_gen = gen_counter.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = shared_backdrop.lock() {
            guard.generation = next_gen;
            guard.width = dst_w;
            guard.height = dst_h;
            guard.bgra.clear();
            guard.bgra.extend_from_slice(last_bgra);
        }
        return true;
    }
    false
}

/// Captures live desktop pixels beneath the taskbar (`WDA_EXCLUDEFROMCAPTURE` when enabled),
/// driving Rune's compositor display link at 60–120 Hz during scrolling/switching with zero UI rebuilds.
fn spawn_backdrop_capturer(
    bar_handle: OverlayHandle<BarOverlayState>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    auto_hide_revealed: Arc<AtomicBool>,
    shared_backdrop: Arc<Mutex<SharedBackdrop>>,
    backdrop_gen: Arc<AtomicU64>,
    backdrop_animating: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut capturer = DesktopStripCapturer::new();
        let mut last_bgra: Vec<u8> = Vec::new();
        let started = Instant::now();
        let mut pacer = BackdropPacer::new(0);

        loop {
            let cfg = shared_config
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();

            if !cfg.hide_in_screenshots {
                backdrop_animating.store(false, Ordering::Release);
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            if cfg.auto_hide && !auto_hide_revealed.load(Ordering::Relaxed) {
                last_bgra.clear();
                backdrop_animating.store(false, Ordering::Release);
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }

            let monitor = shell::primary_monitor_geometry();
            let now_ms = started.elapsed().as_millis() as u64;
            if capture_and_store_backdrop_bgra(
                &mut capturer,
                &cfg,
                monitor,
                &shared_backdrop,
                &mut last_bgra,
                &backdrop_gen,
            ) {
                pacer.record_activity(now_ms, shell::foreground_window_id());
                // Wake Rune's display link once per motion burst; subsequent frames stream at VSync via `animating()`.
                if !backdrop_animating.swap(true, Ordering::AcqRel) {
                    bar_handle.update_if(|_, _| true);
                }
            } else if !pacer.should_animate_compositor(now_ms)
                && backdrop_animating.load(Ordering::Acquire)
            {
                backdrop_animating.store(false, Ordering::Release);
            }

            let target_sleep = pacer.next_sleep_ms(started.elapsed().as_millis() as u64);
            let mut slept = 0u64;
            while slept < target_sleep {
                let step = (target_sleep - slept).min(16);
                std::thread::sleep(Duration::from_millis(step));
                slept += step;
                let fg = shell::foreground_window_id();
                if pacer.fg_changed(fg) {
                    pacer.record_activity(started.elapsed().as_millis() as u64, fg);
                    break;
                }
            }
        }
    });
}

fn spawn_auto_hide_monitor(
    bar_handle: OverlayHandle<BarOverlayState>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    auto_hide_revealed: Arc<AtomicBool>,
    hold_open_count: Arc<AtomicUsize>,
    shared_backdrop: Arc<Mutex<SharedBackdrop>>,
    backdrop_gen: Arc<AtomicU64>,
) {
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut ctrl = AutoHideController::new(auto_hide_revealed.load(Ordering::Relaxed));
        let mut reveal_capturer = DesktopStripCapturer::new();
        let mut reveal_bgra_scratch: Vec<u8> = Vec::new();

        loop {
            let cfg = shared_config
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let hold = hold_open_count.load(Ordering::Acquire) > 0
                || (cfg.auto_hide && shell::is_windows_shell_flyout_open());
            let cursor = if cfg.auto_hide {
                shell::cursor_position_px()
            } else {
                None
            };
            let monitor = shell::primary_monitor_geometry();
            let now_ms = started.elapsed().as_millis() as u64;

            match ctrl.step(
                cfg.auto_hide,
                cfg.position,
                cursor,
                monitor,
                cfg.reserved_height_pt(),
                hold,
                now_ms,
            ) {
                AutoHideTransition::Reveal => {
                    reveal_bgra_scratch.clear();
                    let _ = capture_and_store_backdrop_bgra(
                        &mut reveal_capturer,
                        &cfg,
                        monitor,
                        &shared_backdrop,
                        &mut reveal_bgra_scratch,
                        &backdrop_gen,
                    );
                    auto_hide_revealed.store(true, Ordering::Release);
                    bar_handle.update(|st, tx| {
                        st.auto_hide_revealed = true;
                        tx.animated();
                    });
                }
                AutoHideTransition::Hide => {
                    auto_hide_revealed.store(false, Ordering::Release);
                    bar_handle.update(|st, tx| {
                        st.auto_hide_revealed = false;
                        st.hovered_entry_id = None;
                        tx.animated();
                    });
                }
                AutoHideTransition::Unchanged => {}
            }

            std::thread::sleep(Duration::from_millis(16));
        }
    });
}

fn spawn_tray_controller(
    app_handle: AppHandle<SettingsState>,
    bar_handle: OverlayHandle<BarOverlayState>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    auto_hide_revealed: Arc<AtomicBool>,
) -> Option<Tray> {
    let spec = TraySpec::new(
        "com.lappytools.taskbar",
        "LappyTools Taskbar",
        make_tray_icon_pixels(),
    )
    .tooltip("LappyTools Liquid Glass Taskbar (Right-click for options)")
    .menu(vec![
        TrayItem::action("settings", "Open Taskbar Settings"),
        TrayItem::action("toggle-auto-hide", "Toggle Auto-Hide Taskbar"),
        TrayItem::action("toggle-screenshots", "Toggle Hide in Screenshots"),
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
            "toggle-auto-hide" => {
                if let Ok(mut guard) = shared_config.lock() {
                    guard.auto_hide = !guard.auto_hide;
                    let updated = guard.clone();
                    drop(guard);
                    if !updated.auto_hide {
                        auto_hide_revealed.store(true, Ordering::Release);
                    }
                    sync_shell_visibility_and_work_area(&updated);
                    let cfg_bar = updated.clone();
                    bar_handle.update(move |st, tx| {
                        if !cfg_bar.auto_hide {
                            st.auto_hide_revealed = true;
                        }
                        st.config = cfg_bar;
                        tx.animated();
                    });
                    app_handle.update(move |st, _| st.config = updated);
                }
            }
            "toggle-screenshots" => {
                if let Ok(mut guard) = shared_config.lock() {
                    guard.hide_in_screenshots = !guard.hide_in_screenshots;
                    let updated = guard.clone();
                    drop(guard);
                    bar_handle.set_exclude_from_capture(updated.hide_in_screenshots);
                    let cfg_bar = updated.clone();
                    bar_handle.update(move |st, _| st.config = cfg_bar);
                    app_handle.update(move |st, _| st.config = updated);
                }
            }
            "toggle-native" => {
                if let Ok(mut guard) = shared_config.lock() {
                    guard.hide_native_taskbar = !guard.hide_native_taskbar;
                    let updated = guard.clone();
                    drop(guard);
                    sync_shell_visibility_and_work_area(&updated);
                    let cfg_bar = updated.clone();
                    bar_handle.update(move |st, _| st.config = cfg_bar);
                    app_handle.update(move |st, _| st.config = updated);
                }
            }
            "restore-quit" => {
                hotkeys::stop_win_number_hook();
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
        shell::init_dpi_awareness();
        shell::install_emergency_restore_hooks();
    }

    let monitor = shell::primary_monitor_geometry();
    let mut initial_config = ReplacementTaskbarConfig::default();
    if std::env::args().any(|a| a == "--auto-hide") {
        initial_config.auto_hide = true;
    }
    if std::env::args().any(|a| a == "--show-in-screenshots") {
        initial_config.hide_in_screenshots = false;
    }
    let shared_config = Arc::new(Mutex::new(initial_config.clone()));
    let shared_order = Arc::new(Mutex::new(load_custom_order()));
    let shared_entries = Arc::new(Mutex::new(Vec::<TaskbarEntry>::new()));
    let hotkeys_enabled = Arc::new(AtomicBool::new(
        !is_headless && initial_config.enable_win_number_shortcuts,
    ));
    let auto_hide_revealed = Arc::new(AtomicBool::new(!initial_config.auto_hide));
    let hold_open_count = Arc::new(AtomicUsize::new(0));
    let shared_telemetry = LiveTelemetry::default();
    let shared_backdrop = Arc::new(Mutex::new(SharedBackdrop::default()));
    let backdrop_gen = Arc::new(AtomicU64::new(1));
    let backdrop_animating = Arc::new(AtomicBool::new(false));

    let spec = AppSpec::<SettingsState> {
        min_size: Some((860.0, 560.0)),
        scenes: &[
            ("liquid", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::Appearance;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::ObsidianGlass;
                s.config.select_glass_style(GlassStyle::LiquidGlass);
            }),
            ("frozen", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::Appearance;
                s.config.layout = BarLayout::FloatingDock;
                s.config.theme = BarTheme::MidnightFrost;
                s.config.select_glass_style(GlassStyle::FrozenGlass);
            }),
            ("prism", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::Appearance;
                s.config.layout = BarLayout::FullBar;
                s.config.theme = BarTheme::EmeraldCarbon;
                s.config.select_glass_style(GlassStyle::CrystalPrism);
            }),
            ("light", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::Appearance;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::DaylightGlass;
                s.config.select_glass_style(GlassStyle::FrozenGlass);
            }),
            ("shell", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::ShellPrivacy;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::ObsidianGlass;
                s.config.select_glass_style(GlassStyle::LiquidGlass);
            }),
            ("shortcuts", |s| {
                s.is_headless = true;
                s.active_tab = SettingsTab::Shortcuts;
                s.config.layout = BarLayout::SplitIslands;
                s.config.theme = BarTheme::MidnightFrost;
                s.config.select_glass_style(GlassStyle::FrozenGlass);
            }),
        ],
        ..AppSpec::new(
            "LappyTools Studio",
            (940.0, 640.0),
            SettingsState::default,
            settings_view,
        )
    };

    let mut app = App::new(spec)
        .compositor(SettingsGlassCompositor::default())
        .keep_running()
        .on_quit(|_, _| {
            hotkeys::stop_win_number_hook();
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
        // Excludes the overlay from Desktop DC captures (`WDA_EXCLUDEFROMCAPTURE`) unless toggled off.
        exclude_from_capture: initial_config.hide_in_screenshots,
        ..OverlayOptions::default()
    })
    .compositor(BarGlassCompositor::new(
        shared_backdrop.clone(),
        backdrop_animating.clone(),
    ));

    let app_handle = app.handle();
    let bar_state = BarOverlayState {
        config: initial_config.clone(),
        telemetry: shared_telemetry.clone(),
        app_handle: Some(app_handle.clone()),
        shared_config: shared_config.clone(),
        shared_order: shared_order.clone(),
        shared_entries: shared_entries.clone(),
        hotkeys_enabled: hotkeys_enabled.clone(),
        shared_revealed: auto_hide_revealed.clone(),
        hold_open_count: hold_open_count.clone(),
        auto_hide_revealed: !initial_config.auto_hide,
        monitor_width_pt: monitor.width_pt,
        ..BarOverlayState::default()
    };
    let bar_handle = app.overlay(overlay_spec, bar_state);

    let _tray_guard = if !is_headless {
        spawn_tray_controller(
            app_handle,
            bar_handle.clone(),
            shared_config.clone(),
            auto_hide_revealed.clone(),
        )
    } else {
        None
    };

    let bar_for_init = bar_handle.clone();
    let cfg_for_init = shared_config.clone();
    let order_for_init = shared_order.clone();
    let entries_for_init = shared_entries.clone();
    let hotkeys_for_init = hotkeys_enabled.clone();
    let revealed_for_init = auto_hide_revealed.clone();
    let hold_for_init = hold_open_count;
    let telem_for_init = shared_telemetry.clone();
    let monitor_w = monitor.width_pt;
    let monitor_scale = monitor.scale;

    app.init(move || {
        let mut settings = SettingsState {
            config: initial_config,
            telemetry: telem_for_init.clone(),
            bar_handle: Some(bar_for_init.clone()),
            shared_config: cfg_for_init.clone(),
            shared_order: order_for_init.clone(),
            hotkeys_enabled: hotkeys_for_init.clone(),
            auto_hide_revealed: revealed_for_init.clone(),
            monitor_width_pt: monitor_w,
            monitor_scale,
            is_headless,
            ..SettingsState::default()
        };

        if !is_headless {
            // Capture a clean desktop backdrop before showing the overlay (in case capture exclusion starts off).
            let mut initial_capturer = DesktopStripCapturer::new();
            let mut initial_bgra = Vec::new();
            let _ = capture_and_store_backdrop_bgra(
                &mut initial_capturer,
                &settings.config,
                monitor,
                &shared_backdrop,
                &mut initial_bgra,
                &backdrop_gen,
            );
            settings.apply_config();
            let entries_for_hook = entries_for_init.clone();
            hotkeys::start_win_number_hook(hotkeys_for_init, move |hk| {
                let action = entries_for_hook.lock().ok().and_then(|list| {
                    list.get(hk.slot_index)
                        .map(|entry| resolve_entry_activation(entry, hk.new_instance))
                });
                if let Some(act) = action {
                    execute_resolved_action(act);
                }
            });
            spawn_desktop_poller(
                bar_for_init.clone(),
                cfg_for_init.clone(),
                order_for_init,
                entries_for_init,
                telem_for_init,
            );
            spawn_auto_hide_monitor(
                bar_for_init.clone(),
                cfg_for_init.clone(),
                revealed_for_init.clone(),
                hold_for_init,
                shared_backdrop.clone(),
                backdrop_gen.clone(),
            );
            spawn_backdrop_capturer(
                bar_for_init,
                cfg_for_init,
                revealed_for_init,
                shared_backdrop,
                backdrop_gen,
                backdrop_animating,
            );
        }
        settings
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use lappy_win32::SystemMetricsSnapshot;
    use rune::{Env, Runtime};

    #[test]
    fn settings_controls_update_layout_glass_theme_edge_and_native_hide() {
        let initial = SettingsState::default();
        if let Ok(mut guard) = initial.shared_order.lock() {
            *guard = vec!["sample-code".to_owned(), "sample-explorer".to_owned()];
        }
        let mut rt = Runtime::new(initial, settings_view, (940.0, 640.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert_eq!(rt.state.active_tab, SettingsTab::Appearance);
        assert_eq!(rt.state.config.layout, BarLayout::SplitIslands);
        assert_eq!(rt.state.config.glass_style, GlassStyle::LiquidGlass);

        let (dx, dy) = rt.find("floating-dock").expect("floating-dock segment");
        rt.pointer_down(dx, dy);
        rt.pointer_up(dx, dy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.layout, BarLayout::FloatingDock);

        let (fx, fy) = rt.find("glass-frozen").expect("glass-frozen segment");
        rt.pointer_down(fx, fy);
        rt.pointer_up(fx, fy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config.glass_style, GlassStyle::FrozenGlass);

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

        // Navigate to Dimensions tab & verify geometry + reset icon order
        let (dim_x, dim_y) = rt.find("nav-dimensions").expect("nav-dimensions tab");
        rt.pointer_down(dim_x, dim_y);
        rt.pointer_up(dim_x, dim_y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.active_tab, SettingsTab::Dimensions);
        assert!(rt.find("slider-height").is_some());
        assert!(rt.find("slider-radius").is_some());
        assert!(rt.find("slider-margin").is_some());

        let (rox, roy) = rt.find("btn-reset-order").expect("btn-reset-order button");
        rt.pointer_down(rox, roy);
        rt.pointer_up(rox, roy);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.shared_order.lock().expect("order lock").is_empty());

        // Navigate to Shell & Privacy tab & verify all integration/privacy toggles
        let (sh_x, sh_y) = rt.find("nav-shell").expect("nav-shell tab");
        rt.pointer_down(sh_x, sh_y);
        rt.pointer_up(sh_x, sh_y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.active_tab, SettingsTab::ShellPrivacy);

        let (nx, ny) = rt
            .find("toggle-hide-native")
            .expect("toggle-hide-native switch");
        rt.pointer_down(nx, ny);
        rt.pointer_up(nx, ny);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.hide_native_taskbar);

        let (wax, way) = rt
            .find("toggle-work-area")
            .expect("toggle-work-area switch");
        rt.pointer_down(wax, way);
        rt.pointer_up(wax, way);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.reserve_work_area);

        let (px, py) = rt.find("toggle-pinned").expect("toggle-pinned switch");
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.show_pinned_apps);

        let (mx, my) = rt.find("toggle-metrics").expect("toggle-metrics switch");
        rt.pointer_down(mx, my);
        rt.pointer_up(mx, my);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.show_system_metrics);

        let (ax, ay) = rt
            .find("toggle-auto-hide")
            .expect("toggle-auto-hide switch");
        rt.pointer_down(ax, ay);
        rt.pointer_up(ax, ay);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.config.auto_hide);

        let (sx, sy) = rt
            .find("toggle-hide-screenshots")
            .expect("toggle-hide-screenshots switch");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.hide_in_screenshots);

        // Navigate to Shortcuts tab & verify Win+1..0 switch + reference card
        let (sc_x, sc_y) = rt.find("nav-shortcuts").expect("nav-shortcuts tab");
        rt.pointer_down(sc_x, sc_y);
        rt.pointer_up(sc_x, sc_y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.active_tab, SettingsTab::Shortcuts);
        assert!(rt.find("sec-shortcut-ref").is_some());

        let (wx, wy) = rt
            .find("toggle-win-shortcuts")
            .expect("toggle-win-shortcuts switch");
        rt.pointer_down(wx, wy);
        rt.pointer_up(wx, wy);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.config.enable_win_number_shortcuts);

        // Navigate to Diagnostics tab & verify reset to defaults restores full config
        let (dg_x, dg_y) = rt.find("nav-diagnostics").expect("nav-diagnostics tab");
        rt.pointer_down(dg_x, dg_y);
        rt.pointer_up(dg_x, dg_y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.active_tab, SettingsTab::Diagnostics);
        assert!(rt.find("diag-registry").is_some());

        let (rdx, rdy) = rt
            .find("btn-reset-defaults")
            .expect("btn-reset-defaults button");
        rt.pointer_down(rdx, rdy);
        rt.pointer_up(rdx, rdy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.config, ReplacementTaskbarConfig::default());
    }

    #[test]
    fn settings_all_tabs_render_cleanly_in_dark_and_light_themes() {
        let mut rt = Runtime::new(
            SettingsState::default(),
            settings_view,
            (940.0, 640.0),
            Env::new(true, 2.0),
        );
        for theme in [BarTheme::ObsidianGlass, BarTheme::DaylightGlass] {
            rt.update(|st, _| {
                st.config.theme = theme;
            });
            rt.frame(1.0 / 60.0);
            for (tab, expected_section) in [
                (SettingsTab::Appearance, "sec-glass"),
                (SettingsTab::Dimensions, "sec-arrangement"),
                (SettingsTab::ShellPrivacy, "sec-privacy"),
                (SettingsTab::Shortcuts, "sec-shortcut-ref"),
                (SettingsTab::Diagnostics, "sec-recovery"),
            ] {
                let (nx, ny) = rt.find(tab.id()).expect("sidebar nav item");
                rt.pointer_down(nx, ny);
                rt.pointer_up(nx, ny);
                rt.frame(1.0 / 60.0);
                assert_eq!(rt.state.active_tab, tab);
                assert!(
                    rt.find(expected_section).is_some(),
                    "missing section {} on tab {:?}",
                    expected_section,
                    tab
                );
                assert!(rt.find("btn-hide-settings").is_some());
                assert!(rt.find("btn-restore-quit").is_some());
            }
        }
    }

    #[test]
    fn bar_overlay_auto_hide_slides_bar_inert_when_hidden() {
        let mut state = BarOverlayState::default();
        state.config.auto_hide = true;
        state.auto_hide_revealed = false;

        let mut rt = Runtime::new(
            state,
            bar_overlay_view,
            (1920.0, 98.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);

        let (hidden_rect, _hidden_opacity) = rt
            .presented("sample-zen")
            .expect("sample-zen node in tree");
        assert!(
            hidden_rect[1] >= 98.0,
            "hidden bar should slide completely below overlay canvas, got y={}",
            hidden_rect[1]
        );

        // Moving pointer over the normal dock position while hidden must not hover or trigger bar items.
        rt.pointer_move(960.0, 70.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.hovered_entry_id.is_none());

        rt.update(|st, tx| {
            st.auto_hide_revealed = true;
            tx.animated();
        });
        for _ in 0..45 {
            rt.frame(1.0 / 60.0);
        }

        let (shown_rect, shown_opacity) = rt
            .presented("sample-zen")
            .expect("sample-zen presented after reveal");
        assert!(shown_opacity > 0.99 && shown_rect[1] < 98.0);

        let (zx, zy) = rt.find("sample-zen").expect("revealed sample-zen center");
        rt.pointer_move(zx, zy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.hovered_entry_id.as_deref(), Some("sample-zen"));
    }

    #[test]
    fn bar_overlay_drag_reorders_taskbar_icons() {
        let mut rt = Runtime::new(
            BarOverlayState::default(),
            bar_overlay_view,
            (1920.0, 98.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.entries[0].id, "sample-explorer");
        assert_eq!(rt.state.entries[1].id, "sample-zen");
        assert_eq!(rt.state.entries[2].id, "sample-code");

        let (x0, y0) = rt.find("sample-explorer").expect("first taskbar tile");
        rt.pointer_down(x0, y0);
        // Drag right across ~2 icon slots (~93 pt)
        rt.pointer_move(x0 + 93.0, y0);
        rt.pointer_up(x0 + 93.0, y0);
        rt.frame(1.0 / 60.0);

        assert_ne!(rt.state.entries[0].id, "sample-explorer");
        assert!(
            rt.state.entries[1].id == "sample-explorer"
                || rt.state.entries[2].id == "sample-explorer"
        );
    }

    #[test]
    fn bar_overlay_renders_glass_islands_with_live_telemetry() {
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
            (1920.0, 98.0),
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
