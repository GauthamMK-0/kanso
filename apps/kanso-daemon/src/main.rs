//! **Kanso Daemon** — Ultra-lightweight native Windows 10/11 desktop customization shell
//! powered by Direct3D 11 + Direct2D + DirectWrite + DirectComposition (`kanso-ui`)
//! and pure in-memory Win32 APIs (`kanso-win32`, zero Windows Registry writes).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bar_view;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use kanso_taskbar::{
    AutoHideController, AutoHideTransition, BackdropPacer, BarLayout, BarPosition, BarTheme,
    EntryAction, GlassStyle, ReplacementTaskbarConfig, TaskbarEntry, apply_custom_order,
    load_custom_order, merge_taskbar_entries, reorder_entry, resolve_entry_activation,
    save_custom_order,
};
use kanso_ui::Spring;
use kanso_ui::layout::compute_layout_with_measure;
use kanso_ui::renderer::D2dOverlayRenderer;
use kanso_ui::window::{MenuItem, OverlayEvent, OverlayWindow, SingleInstanceGuard};
use kanso_win32::{
    DesktopStripCapturer, ICON_EXPORT_SIZE, MonitorGeometry, SystemMetricsSnapshot,
    SystemTelemetrySampler, actions, discover_pinned_shortcuts, enumerate_taskbar_windows,
    extract_file_icon_rgba, extract_window_icon_rgba, hotkeys, init_com_apartment, shell,
};

// Context menu command IDs
const CMD_LAYOUT_SPLIT: u32 = 1001;
const CMD_LAYOUT_DOCK: u32 = 1002;
const CMD_LAYOUT_FULL: u32 = 1003;
const CMD_GLASS_LIQUID: u32 = 1011;
const CMD_GLASS_FROZEN: u32 = 1012;
const CMD_GLASS_PRISM: u32 = 1013;
const CMD_GLASS_SMOKED: u32 = 1014;
const CMD_THEME_OBSIDIAN: u32 = 1021;
const CMD_THEME_MIDNIGHT: u32 = 1022;
const CMD_THEME_EMERALD: u32 = 1023;
const CMD_THEME_DAYLIGHT: u32 = 1024;
const CMD_POS_TOGGLE: u32 = 1030;
const CMD_TOGGLE_AUTO_HIDE: u32 = 1031;
const CMD_TOGGLE_SCREENSHOTS: u32 = 1032;
const CMD_TOGGLE_NATIVE: u32 = 1033;
const CMD_TOGGLE_METRICS: u32 = 1034;
const CMD_RESET_ORDER: u32 = 1035;
const CMD_TOGGLE_PINNED: u32 = 1036;
const CMD_TOGGLE_WORK_AREA: u32 = 1037;
const CMD_TOGGLE_SHORTCUTS: u32 = 1038;
const CMD_HEIGHT_COMPACT: u32 = 1041;
const CMD_HEIGHT_STANDARD: u32 = 1042;
const CMD_HEIGHT_TALL: u32 = 1043;
const CMD_RADIUS_SHARP: u32 = 1051;
const CMD_RADIUS_SMOOTH: u32 = 1052;
const CMD_RADIUS_PILL: u32 = 1053;
const CMD_RESET_DEFAULTS: u32 = 1090;
const CMD_RESTORE_QUIT: u32 = 1099;

const CMD_ENTRY_FOCUS: u32 = 2001;
const CMD_ENTRY_MINIMIZE: u32 = 2002;
const CMD_ENTRY_LAUNCH: u32 = 2003;
const CMD_ENTRY_CLOSE: u32 = 2004;
const CMD_ENTRY_MOVE_LEFT: u32 = 2005;
const CMD_ENTRY_MOVE_RIGHT: u32 = 2006;

struct BackdropFrame {
    generation: u64,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

enum WorkerMsg {
    EntriesUpdated(Vec<TaskbarEntry>),
    IconReady { key: String, rgba: Vec<u8> },
    TelemetryUpdated(SystemMetricsSnapshot),
    AutoHideChanged(bool),
}

struct DragState {
    entry_id: String,
    start_x: f32,
    original_idx: usize,
    current_idx: usize,
    moved: bool,
}

fn execute_resolved_action(action: EntryAction) {
    match action {
        EntryAction::FocusOrToggle(hwnd) => actions::focus_or_toggle_window(hwnd),
        EntryAction::Focus(hwnd) => actions::focus_window(hwnd),
        EntryAction::Launch(path) => actions::launch_shortcut(&path),
        EntryAction::None => {}
    }
}

fn sync_shell_visibility_and_work_area(cfg: &ReplacementTaskbarConfig) {
    if cfg.hide_native_taskbar {
        shell::hide_native_taskbar(cfg.include_secondary_monitors);
    } else {
        shell::restore_native_taskbar_now();
    }

    if cfg.effective_reserve_work_area() {
        let _ = shell::reserve_work_area(
            cfg.position == BarPosition::Bottom,
            cfg.reserved_height_pt(),
        );
    } else if cfg.hide_native_taskbar {
        shell::restore_work_area();
    }
}

fn compute_overlay_bounds_px(
    cfg: &ReplacementTaskbarConfig,
    monitor: MonitorGeometry,
) -> (i32, i32, i32, i32, f32, f32) {
    let canvas_h_pt = cfg.canvas_height_pt().ceil();
    let canvas_h_px = ((canvas_h_pt * monitor.scale).round() as i32).max(24);
    let y_px = match cfg.position {
        BarPosition::Bottom => monitor.top_px + monitor.height_px - canvas_h_px,
        BarPosition::Top => monitor.top_px,
    };
    (
        monitor.left_px,
        y_px,
        monitor.width_px.max(1),
        canvas_h_px,
        monitor.width_pt,
        canvas_h_pt,
    )
}

fn capture_strip_into(
    capturer: &mut DesktopStripCapturer,
    cfg: &ReplacementTaskbarConfig,
    monitor: MonitorGeometry,
    shared_backdrop: &Arc<Mutex<BackdropFrame>>,
    scratch: &mut Vec<u8>,
    gen_counter: &AtomicU64,
) -> bool {
    let (_, strip_y_px, width_px, height_px, _, _) = compute_overlay_bounds_px(cfg, monitor);
    let dst_w = (width_px as u32 / 2).clamp(384, 1024);
    let dst_h = (height_px as u32 / 2).clamp(32, 128);

    if capturer.capture_bgra_into(
        monitor.left_px,
        strip_y_px,
        width_px,
        height_px,
        dst_w,
        dst_h,
        scratch,
    ) {
        let next_gen = gen_counter.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut guard) = shared_backdrop.lock() {
            guard.generation = next_gen;
            guard.width = dst_w;
            guard.height = dst_h;
            guard.bgra.clear();
            guard.bgra.extend_from_slice(scratch);
        }
        return true;
    }
    false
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
    hwnd_raw: isize,
    tx: mpsc::Sender<WorkerMsg>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    shared_order: Arc<Mutex<Vec<String>>>,
    shared_entries: Arc<Mutex<Vec<TaskbarEntry>>>,
    running: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("kanso-desktop-poller".to_owned())
        .spawn(move || {
            init_com_apartment();
            let self_pid = std::process::id();
            let mut sampler = SystemTelemetrySampler::new();
            let mut pinned = discover_pinned_shortcuts();
            let mut extracted_icons: HashSet<String> = HashSet::new();
            let mut last_sig = Vec::new();
            let mut tick: u32 = 0;

            while running.load(Ordering::Acquire) {
                let cfg = shared_config.lock().map(|g| g.clone()).unwrap_or_default();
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

                let mut woke = false;
                for entry in &entries {
                    if entry.icon_key.is_empty() || extracted_icons.contains(&entry.icon_key) {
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
                        extracted_icons.insert(entry.icon_key.clone());
                        let _ = tx.send(WorkerMsg::IconReady {
                            key: entry.icon_key.clone(),
                            rgba,
                        });
                        woke = true;
                    }
                }

                let sig = entry_signature(&entries);
                if sig != last_sig {
                    last_sig = sig;
                    if let Ok(mut guard) = shared_entries.lock() {
                        *guard = entries.clone();
                    }
                    let _ = tx.send(WorkerMsg::EntriesUpdated(entries));
                    woke = true;
                }

                if tick.is_multiple_of(4) {
                    let snap = sampler.sample_live();
                    let _ = tx.send(WorkerMsg::TelemetryUpdated(snap));
                    woke = true;
                }

                if woke {
                    OverlayWindow::post_wake(hwnd_raw);
                }

                tick = tick.wrapping_add(1);
                std::thread::sleep(Duration::from_millis(250));
            }
        });
}

fn spawn_backdrop_capturer(
    hwnd_raw: isize,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    auto_hide_revealed: Arc<AtomicBool>,
    shared_backdrop: Arc<Mutex<BackdropFrame>>,
    backdrop_gen: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("kanso-backdrop-capturer".to_owned())
        .spawn(move || {
            let mut capturer = DesktopStripCapturer::new();
            let mut last_bgra: Vec<u8> = Vec::new();
            let started = Instant::now();
            let mut pacer = BackdropPacer::new(0);

            while running.load(Ordering::Acquire) {
                let cfg = shared_config.lock().map(|g| g.clone()).unwrap_or_default();

                // Invariant #3: pause continuous capture whenever bar is visible in screenshots
                // or collapsed in auto-hide mode to prevent feedback loops and idle GPU burn.
                if !cfg.hide_in_screenshots {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                if cfg.auto_hide && !auto_hide_revealed.load(Ordering::Acquire) {
                    last_bgra.clear();
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }

                let monitor = shell::primary_monitor_geometry();
                let now_ms = started.elapsed().as_millis() as u64;
                if capture_strip_into(
                    &mut capturer,
                    &cfg,
                    monitor,
                    &shared_backdrop,
                    &mut last_bgra,
                    &backdrop_gen,
                ) {
                    pacer.record_activity(now_ms, shell::foreground_window_id());
                    OverlayWindow::post_wake(hwnd_raw);
                }

                let sleep_ms = pacer.next_sleep_ms(started.elapsed().as_millis() as u64).max(16);
                let mut slept = 0u64;
                while slept < sleep_ms && running.load(Ordering::Acquire) {
                    let step = (sleep_ms - slept).min(24);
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
    hwnd_raw: isize,
    tx: mpsc::Sender<WorkerMsg>,
    shared_config: Arc<Mutex<ReplacementTaskbarConfig>>,
    auto_hide_revealed: Arc<AtomicBool>,
    hold_open_count: Arc<AtomicUsize>,
    shared_backdrop: Arc<Mutex<BackdropFrame>>,
    backdrop_gen: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("kanso-auto-hide".to_owned())
        .spawn(move || {
            let started = Instant::now();
            let mut ctrl = AutoHideController::new(auto_hide_revealed.load(Ordering::Acquire));
            let mut reveal_capturer = DesktopStripCapturer::new();
            let mut reveal_scratch = Vec::new();

            while running.load(Ordering::Acquire) {
                let cfg = shared_config.lock().map(|g| g.clone()).unwrap_or_default();
                if !cfg.auto_hide {
                    if !auto_hide_revealed.swap(true, Ordering::AcqRel) {
                        let _ = tx.send(WorkerMsg::AutoHideChanged(true));
                        OverlayWindow::post_wake(hwnd_raw);
                    }
                    std::thread::sleep(Duration::from_millis(60));
                    continue;
                }

                let hold = hold_open_count.load(Ordering::Acquire) > 0
                    || shell::is_windows_shell_flyout_open();
                let cursor = shell::cursor_position_px();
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
                        // Invariant #3: pre-capture clean desktop pixels before revealing the bar.
                        reveal_scratch.clear();
                        let _ = capture_strip_into(
                            &mut reveal_capturer,
                            &cfg,
                            monitor,
                            &shared_backdrop,
                            &mut reveal_scratch,
                            &backdrop_gen,
                        );
                        auto_hide_revealed.store(true, Ordering::Release);
                        let _ = tx.send(WorkerMsg::AutoHideChanged(true));
                        OverlayWindow::post_wake(hwnd_raw);
                    }
                    AutoHideTransition::Hide => {
                        auto_hide_revealed.store(false, Ordering::Release);
                        let _ = tx.send(WorkerMsg::AutoHideChanged(false));
                        OverlayWindow::post_wake(hwnd_raw);
                    }
                    AutoHideTransition::Unchanged => {}
                }

                std::thread::sleep(Duration::from_millis(16));
            }
        });
}

fn build_bar_context_menu(cfg: &ReplacementTaskbarConfig) -> Vec<MenuItem> {
    vec![
        MenuItem::Submenu {
            label: "Taskbar Layout".to_owned(),
            items: vec![
                MenuItem::Action {
                    id: CMD_LAYOUT_SPLIT,
                    label: "Split Islands".to_owned(),
                    checked: cfg.layout == BarLayout::SplitIslands,
                },
                MenuItem::Action {
                    id: CMD_LAYOUT_DOCK,
                    label: "Floating Dock".to_owned(),
                    checked: cfg.layout == BarLayout::FloatingDock,
                },
                MenuItem::Action {
                    id: CMD_LAYOUT_FULL,
                    label: "Full Bar".to_owned(),
                    checked: cfg.layout == BarLayout::FullBar,
                },
            ],
        },
        MenuItem::Submenu {
            label: "Glass Material".to_owned(),
            items: vec![
                MenuItem::Action {
                    id: CMD_GLASS_LIQUID,
                    label: "Liquid Glass".to_owned(),
                    checked: cfg.glass_style == GlassStyle::LiquidGlass,
                },
                MenuItem::Action {
                    id: CMD_GLASS_FROZEN,
                    label: "Frozen Glass".to_owned(),
                    checked: cfg.glass_style == GlassStyle::FrozenGlass,
                },
                MenuItem::Action {
                    id: CMD_GLASS_PRISM,
                    label: "Crystal Prism".to_owned(),
                    checked: cfg.glass_style == GlassStyle::CrystalPrism,
                },
                MenuItem::Action {
                    id: CMD_GLASS_SMOKED,
                    label: "Smoked Glass".to_owned(),
                    checked: cfg.glass_style == GlassStyle::SmokedGlass,
                },
            ],
        },
        MenuItem::Submenu {
            label: "Theme".to_owned(),
            items: vec![
                MenuItem::Action {
                    id: CMD_THEME_OBSIDIAN,
                    label: "Obsidian Glass".to_owned(),
                    checked: cfg.theme == BarTheme::ObsidianGlass,
                },
                MenuItem::Action {
                    id: CMD_THEME_MIDNIGHT,
                    label: "Midnight Frost".to_owned(),
                    checked: cfg.theme == BarTheme::MidnightFrost,
                },
                MenuItem::Action {
                    id: CMD_THEME_EMERALD,
                    label: "Emerald Carbon".to_owned(),
                    checked: cfg.theme == BarTheme::EmeraldCarbon,
                },
                MenuItem::Action {
                    id: CMD_THEME_DAYLIGHT,
                    label: "Daylight Glass".to_owned(),
                    checked: cfg.theme == BarTheme::DaylightGlass,
                },
            ],
        },
        MenuItem::Submenu {
            label: "Dimensions".to_owned(),
            items: vec![
                MenuItem::Action {
                    id: CMD_HEIGHT_COMPACT,
                    label: "Height: Compact (44 pt)".to_owned(),
                    checked: (cfg.bar_height - 44.0).abs() < 2.0,
                },
                MenuItem::Action {
                    id: CMD_HEIGHT_STANDARD,
                    label: "Height: Standard (50 pt)".to_owned(),
                    checked: (cfg.bar_height - 50.0).abs() < 2.0,
                },
                MenuItem::Action {
                    id: CMD_HEIGHT_TALL,
                    label: "Height: Tall (58 pt)".to_owned(),
                    checked: (cfg.bar_height - 58.0).abs() < 2.0,
                },
                MenuItem::Separator,
                MenuItem::Action {
                    id: CMD_RADIUS_SHARP,
                    label: "Corners: Sharp (8 pt)".to_owned(),
                    checked: (cfg.corner_radius - 8.0).abs() < 2.0,
                },
                MenuItem::Action {
                    id: CMD_RADIUS_SMOOTH,
                    label: "Corners: Smooth (17 pt)".to_owned(),
                    checked: (cfg.corner_radius - 17.0).abs() < 2.0,
                },
                MenuItem::Action {
                    id: CMD_RADIUS_PILL,
                    label: "Corners: Pill (24 pt)".to_owned(),
                    checked: (cfg.corner_radius - 24.0).abs() < 2.0,
                },
            ],
        },
        MenuItem::Separator,
        MenuItem::Action {
            id: CMD_POS_TOGGLE,
            label: if cfg.position == BarPosition::Bottom {
                "Move Bar to Top".to_owned()
            } else {
                "Move Bar to Bottom".to_owned()
            },
            checked: false,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_AUTO_HIDE,
            label: "Auto-Hide Taskbar".to_owned(),
            checked: cfg.auto_hide,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_SCREENSHOTS,
            label: "Hide in Screenshots".to_owned(),
            checked: cfg.hide_in_screenshots,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_PINNED,
            label: "Show Pinned Apps".to_owned(),
            checked: cfg.show_pinned_apps,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_METRICS,
            label: "Show CPU / RAM Telemetry".to_owned(),
            checked: cfg.show_system_metrics,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_SHORTCUTS,
            label: "Enable Win + 1..0 Shortcuts".to_owned(),
            checked: cfg.enable_win_number_shortcuts,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_WORK_AREA,
            label: "Reserve Screen Work Area".to_owned(),
            checked: cfg.reserve_work_area,
        },
        MenuItem::Action {
            id: CMD_TOGGLE_NATIVE,
            label: "Hide Native Windows Taskbar".to_owned(),
            checked: cfg.hide_native_taskbar,
        },
        MenuItem::Separator,
        MenuItem::Action {
            id: CMD_RESET_ORDER,
            label: "Reset Icon Order".to_owned(),
            checked: false,
        },
        MenuItem::Action {
            id: CMD_RESET_DEFAULTS,
            label: "Reset Settings to Defaults".to_owned(),
            checked: false,
        },
        MenuItem::Separator,
        MenuItem::Action {
            id: CMD_RESTORE_QUIT,
            label: "Restore Windows Taskbar & Quit".to_owned(),
            checked: false,
        },
    ]
}

fn build_entry_context_menu(entry: &TaskbarEntry, idx: usize, total: usize) -> Vec<MenuItem> {
    let mut items = Vec::new();
    if !entry.windows.is_empty() {
        items.push(MenuItem::Action {
            id: CMD_ENTRY_FOCUS,
            label: format!("Focus / Toggle {}", entry.label),
            checked: false,
        });
        items.push(MenuItem::Action {
            id: CMD_ENTRY_MINIMIZE,
            label: "Minimize".to_owned(),
            checked: false,
        });
        if entry.launch_path.is_some() {
            items.push(MenuItem::Action {
                id: CMD_ENTRY_LAUNCH,
                label: "Open New Window".to_owned(),
                checked: false,
            });
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::Action {
            id: CMD_ENTRY_CLOSE,
            label: "Close Window".to_owned(),
            checked: false,
        });
    } else if entry.launch_path.is_some() {
        items.push(MenuItem::Action {
            id: CMD_ENTRY_LAUNCH,
            label: format!("Open {}", entry.label),
            checked: false,
        });
    }

    if total > 1 {
        items.push(MenuItem::Separator);
        if idx > 0 {
            items.push(MenuItem::Action {
                id: CMD_ENTRY_MOVE_LEFT,
                label: "Move Left".to_owned(),
                checked: false,
            });
        }
        if idx + 1 < total {
            items.push(MenuItem::Action {
                id: CMD_ENTRY_MOVE_RIGHT,
                label: "Move Right".to_owned(),
                checked: false,
            });
        }
    }
    items
}

fn parse_initial_config() -> ReplacementTaskbarConfig {
    let mut cfg = ReplacementTaskbarConfig::default();
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--auto-hide" => cfg.auto_hide = true,
            "--show-in-screenshots" => cfg.hide_in_screenshots = false,
            "--top" => cfg.position = BarPosition::Top,
            "--layout" if i + 1 < args.len() => {
                i += 1;
                cfg.layout = match args[i].as_str() {
                    "dock" | "floating" => BarLayout::FloatingDock,
                    "full" => BarLayout::FullBar,
                    _ => BarLayout::SplitIslands,
                };
            }
            "--glass" if i + 1 < args.len() => {
                i += 1;
                let style = match args[i].as_str() {
                    "frozen" => GlassStyle::FrozenGlass,
                    "prism" => GlassStyle::CrystalPrism,
                    "smoked" => GlassStyle::SmokedGlass,
                    _ => GlassStyle::LiquidGlass,
                };
                cfg.select_glass_style(style);
            }
            "--theme" if i + 1 < args.len() => {
                i += 1;
                cfg.theme = match args[i].as_str() {
                    "midnight" => BarTheme::MidnightFrost,
                    "emerald" => BarTheme::EmeraldCarbon,
                    "daylight" | "light" => BarTheme::DaylightGlass,
                    _ => BarTheme::ObsidianGlass,
                };
            }
            _ => {}
        }
        i += 1;
    }
    cfg
}

fn main() {
    if std::env::args().any(|a| a == "--restore") {
        shell::restore_native_taskbar_now();
        println!("Restored native Windows taskbar and screen work area.");
        return;
    }

    let Some(_single_instance) = SingleInstanceGuard::acquire("Local\\KansoDaemonSingleInstance") else {
        return;
    };

    // Invariant #2: Initialize Per-Monitor V2 DPI before querying monitor geometry or cursor coords.
    shell::init_dpi_awareness();
    shell::install_emergency_restore_hooks();

    let mut cfg = parse_initial_config();
    let monitor = shell::primary_monitor_geometry();

    let shared_config = Arc::new(Mutex::new(cfg.clone()));
    let shared_order = Arc::new(Mutex::new(load_custom_order()));
    let shared_entries = Arc::new(Mutex::new(Vec::<TaskbarEntry>::new()));
    let hotkeys_enabled = Arc::new(AtomicBool::new(cfg.enable_win_number_shortcuts));
    let auto_hide_revealed = Arc::new(AtomicBool::new(!cfg.auto_hide));
    let hold_open_count = Arc::new(AtomicUsize::new(0));
    let running = Arc::new(AtomicBool::new(true));
    let backdrop_gen = Arc::new(AtomicU64::new(0));
    let shared_backdrop = Arc::new(Mutex::new(BackdropFrame {
        generation: 0,
        width: 0,
        height: 0,
        bgra: Vec::new(),
    }));

    // Hide the native Windows taskbar BEFORE capturing the initial clean desktop strip so
    // `--show-in-screenshots` never freezes an image of `Shell_TrayWnd` behind our glass.
    sync_shell_visibility_and_work_area(&cfg);
    if cfg.hide_native_taskbar {
        std::thread::sleep(Duration::from_millis(40));
    }
    {
        let mut init_cap = DesktopStripCapturer::new();
        let mut scratch = Vec::new();
        let _ = capture_strip_into(
            &mut init_cap,
            &cfg,
            monitor,
            &shared_backdrop,
            &mut scratch,
            &backdrop_gen,
        );
    }

    let (x_px, y_px, w_px, h_px, mut canvas_w_pt, mut canvas_h_pt) =
        compute_overlay_bounds_px(&cfg, monitor);

    let mut window = match OverlayWindow::new(
        "Kanso Taskbar",
        x_px,
        y_px,
        w_px,
        h_px,
        monitor.scale,
        cfg.hide_in_screenshots,
    ) {
        Ok(w) => w,
        Err(_) => {
            shell::restore_native_taskbar_now();
            return;
        }
    };

    let mut renderer = match D2dOverlayRenderer::new(
        window.hwnd(),
        w_px as u32,
        h_px as u32,
        monitor.scale,
    ) {
        Ok(r) => r,
        Err(_) => {
            shell::restore_native_taskbar_now();
            return;
        }
    };

    let entries_for_hook = shared_entries.clone();
    hotkeys::start_win_number_hook(hotkeys_enabled.clone(), move |hk| {
        let act = entries_for_hook.lock().ok().and_then(|list| {
            list.get(hk.slot_index)
                .map(|entry| resolve_entry_activation(entry, hk.new_instance))
        });
        if let Some(a) = act {
            execute_resolved_action(a);
        }
    });

    let (tx, rx) = mpsc::channel::<WorkerMsg>();
    let hwnd_raw = window.hwnd_raw();

    spawn_desktop_poller(
        hwnd_raw,
        tx.clone(),
        shared_config.clone(),
        shared_order.clone(),
        shared_entries.clone(),
        running.clone(),
    );
    spawn_backdrop_capturer(
        hwnd_raw,
        shared_config.clone(),
        auto_hide_revealed.clone(),
        shared_backdrop.clone(),
        backdrop_gen.clone(),
        running.clone(),
    );
    spawn_auto_hide_monitor(
        hwnd_raw,
        tx,
        shared_config.clone(),
        auto_hide_revealed.clone(),
        hold_open_count.clone(),
        shared_backdrop.clone(),
        backdrop_gen.clone(),
        running.clone(),
    );

    let mut entries: Vec<TaskbarEntry> = Vec::new();
    let mut telemetry = SystemMetricsSnapshot::deterministic_default();
    let mut hovered_id: Option<String> = None;
    let mut dragging: Option<DragState> = None;
    let mut bar_visible = !cfg.auto_hide;
    // Start at 0.0 so the taskbar smoothly springs out from the screen edge on startup & auto-hide.
    let mut reveal_spring = Spring::snappy(0.0);
    reveal_spring.set_target(if bar_visible { 1.0 } else { 0.0 });
    let mut last_frame_time = Instant::now();
    let mut uploaded_backdrop_gen = 0u64;
    let mut dirty = true;
    let mut animating = reveal_spring.is_animating();
    let mut last_layout = compute_layout_with_measure(
        &bar_view::build_taskbar_tree(&cfg, &entries, &telemetry, None, None, true, canvas_w_pt, canvas_h_pt),
        canvas_w_pt,
        canvas_h_pt,
        |s, st| renderer.measure_text(s, st),
    );

    'main_loop: loop {
        // Block in the OS kernel at 0% idle CPU when settled; wake immediately on any input,
        // shell event, or worker `WM_KANSO_WAKE`. Use 6 ms pacing only while spring-animating.
        let events = if dirty {
            window.poll_events()
        } else {
            window.wait_for_events(if animating { Some(6) } else { None })
        };

        let now = Instant::now();
        let dt_sec = now.duration_since(last_frame_time).as_secs_f32();
        last_frame_time = now;

        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::EntriesUpdated(next) => {
                    if dragging.is_none() {
                        entries = next;
                        dirty = true;
                    }
                }
                WorkerMsg::IconReady { key, rgba } => {
                    if !renderer.has_icon(&key) {
                        renderer.upload_icon_rgba(key, ICON_EXPORT_SIZE, &rgba);
                        dirty = true;
                    }
                }
                WorkerMsg::TelemetryUpdated(snap) => {
                    telemetry = snap;
                    dirty = true;
                }
                WorkerMsg::AutoHideChanged(revealed) => {
                    if bar_visible != revealed {
                        bar_visible = revealed;
                        reveal_spring.set_target(if bar_visible { 1.0 } else { 0.0 });
                        if !bar_visible {
                            hovered_id = None;
                        }
                        dirty = true;
                    }
                }
            }
        }

        // Upload new backdrop pixels into D3D11 if generation advanced.
        if let Ok(bd) = shared_backdrop.lock()
            && bd.generation != uploaded_backdrop_gen
            && bd.width > 0
            && bd.height > 0
        {
            renderer.upload_backdrop_bgra(bd.width, bd.height, &bd.bgra);
            uploaded_backdrop_gen = bd.generation;
            dirty = true;
        }

        for ev in events {
            match ev {
                OverlayEvent::Quit => break 'main_loop,
                OverlayEvent::Wake => {}
                OverlayEvent::CaptureLost => {
                    if let Some(drag) = dragging.take() {
                        hold_open_count.fetch_sub(1, Ordering::AcqRel);
                        if drag.moved
                            && let Ok(order) = shared_order.lock()
                        {
                            save_custom_order(&order);
                        }
                        dirty = true;
                    }
                }
                OverlayEvent::DisplayChanged => {
                    reposition_overlay_and_recapture(
                        &cfg,
                        &window,
                        &mut renderer,
                        &shared_backdrop,
                        &backdrop_gen,
                        &mut canvas_w_pt,
                        &mut canvas_h_pt,
                    );
                    sync_shell_visibility_and_work_area(&cfg);
                    dirty = true;
                }
                OverlayEvent::TaskbarCreated => {
                    window.reinstall_tray_icon();
                    sync_shell_visibility_and_work_area(&cfg);
                    dirty = true;
                }
                OverlayEvent::MouseLeave => {
                    if hovered_id.is_some() {
                        hovered_id = None;
                        dirty = true;
                    }
                }
                OverlayEvent::MouseMove { x_pt, y_pt } => {
                    if let Some(ref mut drag) = dragging {
                        let dx = x_pt - drag.start_x;
                        if dx.abs() >= 6.0 {
                            drag.moved = true;
                        }
                        if drag.moved {
                            let tile_stride = (cfg.bar_height.clamp(42.0, 64.0) - 10.0).clamp(36.0, 46.0) + 6.0;
                            let max_idx = entries.len().min(15).saturating_sub(1);
                            let delta_slots = (dx / tile_stride).round() as isize;
                            let target = (drag.original_idx as isize + delta_slots)
                                .clamp(0, max_idx as isize)
                                as usize;
                            if target != drag.current_idx
                                && let Ok(mut order) = shared_order.lock()
                                && reorder_entry(&mut entries, &mut order, drag.current_idx, target)
                            {
                                drag.current_idx = target;
                                if let Ok(mut guard) = shared_entries.lock() {
                                    *guard = entries.clone();
                                }
                                dirty = true;
                            }
                        }
                    } else {
                        let next_hover = last_layout.hit_test(x_pt, y_pt).map(|h| h.id.clone());
                        if next_hover != hovered_id {
                            hovered_id = next_hover;
                            dirty = true;
                        }
                    }
                }
                OverlayEvent::LeftDown { x_pt, y_pt } => {
                    if let Some(hit) = last_layout.hit_test(x_pt, y_pt)
                        && let Some(entry_id) = hit.id.strip_prefix("entry:")
                        && let Some(orig_idx) = entries.iter().position(|e| e.id == entry_id)
                    {
                        hold_open_count.fetch_add(1, Ordering::AcqRel);
                        dragging = Some(DragState {
                            entry_id: entry_id.to_owned(),
                            start_x: x_pt,
                            original_idx: orig_idx,
                            current_idx: orig_idx,
                            moved: false,
                        });
                        dirty = true;
                    }
                }
                OverlayEvent::LeftUp { x_pt, y_pt } => {
                    if let Some(drag) = dragging.take() {
                        hold_open_count.fetch_sub(1, Ordering::AcqRel);
                        if drag.moved {
                            if let Ok(order) = shared_order.lock() {
                                save_custom_order(&order);
                            }
                        } else if let Some(entry) = entries.iter().find(|e| e.id == drag.entry_id) {
                            execute_resolved_action(resolve_entry_activation(entry, false));
                        }
                        dirty = true;
                    } else if let Some(hit) = last_layout.hit_test(x_pt, y_pt) {
                        match hit.id.as_str() {
                            "btn-win-start" => actions::open_start_menu(),
                            "btn-win-search" => actions::open_search(),
                            "btn-win-taskview" => actions::open_task_view(),
                            "btn-quick-settings" => actions::open_quick_settings(),
                            "btn-clock-notify" => actions::open_notifications(),
                            "btn-show-desktop" => actions::show_desktop(),
                            _ => {}
                        }
                    }
                }
                OverlayEvent::RightClick {
                    x_pt,
                    y_pt,
                    screen_x,
                    screen_y,
                } => {
                    hold_open_count.fetch_add(1, Ordering::AcqRel);
                    let picked_entry = last_layout
                        .hit_test(x_pt, y_pt)
                        .and_then(|h| h.id.strip_prefix("entry:"))
                        .and_then(|id| entries.iter().enumerate().find(|(_, e)| e.id == id))
                        .map(|(idx, e)| (idx, e.clone()));

                    if let Some((idx, entry)) = picked_entry {
                        let menu = build_entry_context_menu(&entry, idx, entries.len().min(15));
                        let picked = window.show_popup_menu(&menu, screen_x, screen_y);
                        hold_open_count.fetch_sub(1, Ordering::AcqRel);
                        let hwnd = entry.windows.first().map(|w| w.hwnd);
                        match picked {
                            Some(CMD_ENTRY_FOCUS) => {
                                if let Some(h) = hwnd {
                                    actions::focus_or_toggle_window(h);
                                }
                            }
                            Some(CMD_ENTRY_MINIMIZE) => {
                                if let Some(h) = hwnd {
                                    actions::minimize_window(h);
                                }
                            }
                            Some(CMD_ENTRY_CLOSE) => {
                                if let Some(h) = hwnd {
                                    actions::close_window(h);
                                }
                            }
                            Some(CMD_ENTRY_LAUNCH) => {
                                if let Some(ref p) = entry.launch_path {
                                    actions::launch_shortcut(p);
                                }
                            }
                            Some(CMD_ENTRY_MOVE_LEFT) => {
                                if let Some(pos) = entries.iter().position(|e| e.id == entry.id)
                                    && pos > 0
                                    && let Ok(mut order) = shared_order.lock()
                                    && reorder_entry(&mut entries, &mut order, pos, pos - 1)
                                {
                                    save_custom_order(&order);
                                    if let Ok(mut guard) = shared_entries.lock() {
                                        *guard = entries.clone();
                                    }
                                    dirty = true;
                                }
                            }
                            Some(CMD_ENTRY_MOVE_RIGHT) => {
                                if let Some(pos) = entries.iter().position(|e| e.id == entry.id)
                                    && pos + 1 < entries.len()
                                    && let Ok(mut order) = shared_order.lock()
                                    && reorder_entry(&mut entries, &mut order, pos, pos + 1)
                                {
                                    save_custom_order(&order);
                                    if let Ok(mut guard) = shared_entries.lock() {
                                        *guard = entries.clone();
                                    }
                                    dirty = true;
                                }
                            }
                            _ => {}
                        }
                    } else {
                        let menu = build_bar_context_menu(&cfg);
                        let picked = window.show_popup_menu(&menu, screen_x, screen_y);
                        hold_open_count.fetch_sub(1, Ordering::AcqRel);
                        if handle_bar_menu_command(
                            picked,
                            &mut cfg,
                            &window,
                            &mut renderer,
                            &shared_config,
                            &shared_order,
                            &shared_backdrop,
                            &backdrop_gen,
                            &hotkeys_enabled,
                            &auto_hide_revealed,
                            &mut bar_visible,
                            &mut canvas_w_pt,
                            &mut canvas_h_pt,
                        ) {
                            break 'main_loop;
                        }
                        dirty = true;
                    }
                }
                OverlayEvent::TrayRightClick { screen_x, screen_y } => {
                    let menu = build_bar_context_menu(&cfg);
                    let picked = window.show_popup_menu(&menu, screen_x, screen_y);
                    if handle_bar_menu_command(
                        picked,
                        &mut cfg,
                        &window,
                        &mut renderer,
                        &shared_config,
                        &shared_order,
                        &shared_backdrop,
                        &backdrop_gen,
                        &hotkeys_enabled,
                        &auto_hide_revealed,
                        &mut bar_visible,
                        &mut canvas_w_pt,
                        &mut canvas_h_pt,
                    ) {
                        break 'main_loop;
                    }
                    dirty = true;
                }
                OverlayEvent::TrayLeftClick => {
                    // Reveal bar smoothly when tray icon is clicked.
                    bar_visible = true;
                    reveal_spring.set_target(1.0);
                    auto_hide_revealed.store(true, Ordering::Release);
                    dirty = true;
                }
            }
        }

        reveal_spring.set_target(if bar_visible { 1.0 } else { 0.0 });
        animating = reveal_spring.step(dt_sec);
        if animating {
            dirty = true;
        }

        if dirty {
            let progress = reveal_spring.value;
            let visible_for_draw = progress > 0.005 || bar_visible;
            let drag_id = dragging.as_ref().filter(|d| d.moved).map(|d| d.entry_id.as_str());
            let tree = bar_view::build_taskbar_tree(
                &cfg,
                &entries,
                &telemetry,
                hovered_id.as_deref(),
                drag_id,
                visible_for_draw,
                canvas_w_pt,
                canvas_h_pt,
            );
            last_layout = compute_layout_with_measure(
                &tree,
                canvas_w_pt,
                canvas_h_pt,
                |s, st| renderer.measure_text(s, st),
            );
            if progress >= 0.15 {
                window.set_interactive_rects(last_layout.interactive_rects.clone());
            } else {
                window.set_interactive_rects(Vec::new());
            }

            let slide_dist = canvas_h_pt + 14.0;
            let y_offset_pt = match cfg.position {
                BarPosition::Bottom => (1.0 - progress) * slide_dist,
                BarPosition::Top => -(1.0 - progress) * slide_dist,
            };
            let global_opacity = (progress * 1.15).clamp(0.0, 1.0);
            let _ = renderer.render_with_transform(
                &last_layout.commands,
                canvas_w_pt,
                canvas_h_pt,
                y_offset_pt,
                global_opacity,
            );
            dirty = false;
        }
    }

    running.store(false, Ordering::Release);
    // Invariant #4: unhook keyboard hook strictly on process exit, then restore native taskbar.
    hotkeys::stop_win_number_hook();
    shell::restore_native_taskbar_now();
}

fn reposition_overlay_and_recapture(
    cfg: &ReplacementTaskbarConfig,
    window: &OverlayWindow,
    renderer: &mut D2dOverlayRenderer,
    shared_backdrop: &Arc<Mutex<BackdropFrame>>,
    backdrop_gen: &AtomicU64,
    canvas_w_pt: &mut f32,
    canvas_h_pt: &mut f32,
) {
    let monitor = shell::primary_monitor_geometry();
    let (x, y, w, h, cw, ch) = compute_overlay_bounds_px(cfg, monitor);
    *canvas_w_pt = cw;
    *canvas_h_pt = ch;

    if !cfg.hide_in_screenshots {
        // Hide overlay briefly before recapturing the new edge strip so it never captures itself.
        window.set_visible(false);
        std::thread::sleep(Duration::from_millis(25));
        let mut cap = DesktopStripCapturer::new();
        let mut scratch = Vec::new();
        let _ = capture_strip_into(&mut cap, cfg, monitor, shared_backdrop, &mut scratch, backdrop_gen);
    }

    window.set_bounds(x, y, w, h, monitor.scale);
    let _ = renderer.resize(w as u32, h as u32, monitor.scale);
}

#[allow(clippy::too_many_arguments)]
fn handle_bar_menu_command(
    picked: Option<u32>,
    cfg: &mut ReplacementTaskbarConfig,
    window: &OverlayWindow,
    renderer: &mut D2dOverlayRenderer,
    shared_config: &Arc<Mutex<ReplacementTaskbarConfig>>,
    shared_order: &Arc<Mutex<Vec<String>>>,
    shared_backdrop: &Arc<Mutex<BackdropFrame>>,
    backdrop_gen: &AtomicU64,
    hotkeys_enabled: &Arc<AtomicBool>,
    auto_hide_revealed: &Arc<AtomicBool>,
    bar_visible: &mut bool,
    canvas_w_pt: &mut f32,
    canvas_h_pt: &mut f32,
) -> bool {
    let Some(cmd) = picked else {
        return false;
    };
    if cmd == CMD_RESTORE_QUIT {
        return true;
    }

    let mut reposition = false;
    let mut sync_shell = false;
    match cmd {
        CMD_LAYOUT_SPLIT => {
            cfg.layout = BarLayout::SplitIslands;
            reposition = true;
            sync_shell = true;
        }
        CMD_LAYOUT_DOCK => {
            cfg.layout = BarLayout::FloatingDock;
            reposition = true;
            sync_shell = true;
        }
        CMD_LAYOUT_FULL => {
            cfg.layout = BarLayout::FullBar;
            reposition = true;
            sync_shell = true;
        }
        CMD_GLASS_LIQUID => cfg.select_glass_style(GlassStyle::LiquidGlass),
        CMD_GLASS_FROZEN => cfg.select_glass_style(GlassStyle::FrozenGlass),
        CMD_GLASS_PRISM => cfg.select_glass_style(GlassStyle::CrystalPrism),
        CMD_GLASS_SMOKED => cfg.select_glass_style(GlassStyle::SmokedGlass),
        CMD_THEME_OBSIDIAN => cfg.theme = BarTheme::ObsidianGlass,
        CMD_THEME_MIDNIGHT => cfg.theme = BarTheme::MidnightFrost,
        CMD_THEME_EMERALD => cfg.theme = BarTheme::EmeraldCarbon,
        CMD_THEME_DAYLIGHT => cfg.theme = BarTheme::DaylightGlass,
        CMD_HEIGHT_COMPACT => {
            cfg.bar_height = 44.0;
            reposition = true;
            sync_shell = true;
        }
        CMD_HEIGHT_STANDARD => {
            cfg.bar_height = 50.0;
            reposition = true;
            sync_shell = true;
        }
        CMD_HEIGHT_TALL => {
            cfg.bar_height = 58.0;
            reposition = true;
            sync_shell = true;
        }
        CMD_RADIUS_SHARP => cfg.corner_radius = 8.0,
        CMD_RADIUS_SMOOTH => cfg.corner_radius = 17.0,
        CMD_RADIUS_PILL => cfg.corner_radius = 24.0,
        CMD_POS_TOGGLE => {
            cfg.position = match cfg.position {
                BarPosition::Bottom => BarPosition::Top,
                BarPosition::Top => BarPosition::Bottom,
            };
            reposition = true;
            sync_shell = true;
        }
        CMD_TOGGLE_AUTO_HIDE => {
            cfg.auto_hide = !cfg.auto_hide;
            if !cfg.auto_hide {
                *bar_visible = true;
                auto_hide_revealed.store(true, Ordering::Release);
            }
            sync_shell = true;
        }
        CMD_TOGGLE_SCREENSHOTS => {
            cfg.hide_in_screenshots = !cfg.hide_in_screenshots;
            window.set_exclude_from_capture(cfg.hide_in_screenshots);
        }
        CMD_TOGGLE_PINNED => {
            cfg.show_pinned_apps = !cfg.show_pinned_apps;
        }
        CMD_TOGGLE_METRICS => {
            cfg.show_system_metrics = !cfg.show_system_metrics;
        }
        CMD_TOGGLE_SHORTCUTS => {
            cfg.enable_win_number_shortcuts = !cfg.enable_win_number_shortcuts;
            hotkeys_enabled.store(cfg.enable_win_number_shortcuts, Ordering::Release);
        }
        CMD_TOGGLE_WORK_AREA => {
            cfg.reserve_work_area = !cfg.reserve_work_area;
            sync_shell = true;
        }
        CMD_TOGGLE_NATIVE => {
            cfg.hide_native_taskbar = !cfg.hide_native_taskbar;
            sync_shell = true;
        }
        CMD_RESET_ORDER => {
            if let Ok(mut order) = shared_order.lock() {
                order.clear();
                save_custom_order(&order);
            }
        }
        CMD_RESET_DEFAULTS => {
            *cfg = ReplacementTaskbarConfig::default();
            *bar_visible = !cfg.auto_hide;
            auto_hide_revealed.store(!cfg.auto_hide, Ordering::Release);
            hotkeys_enabled.store(cfg.enable_win_number_shortcuts, Ordering::Release);
            window.set_exclude_from_capture(cfg.hide_in_screenshots);
            reposition = true;
            sync_shell = true;
        }
        _ => {}
    }

    if let Ok(mut guard) = shared_config.lock() {
        *guard = cfg.clone();
    }
    if sync_shell {
        sync_shell_visibility_and_work_area(cfg);
    }
    if reposition {
        reposition_overlay_and_recapture(
            cfg,
            window,
            renderer,
            shared_backdrop,
            backdrop_gen,
            canvas_w_pt,
            canvas_h_pt,
        );
    }
    false
}
