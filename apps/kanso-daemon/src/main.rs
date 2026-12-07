//! **Kanso Daemon** — Ultra-lightweight native Windows 10/11 desktop customization shell
//! powered by Direct3D 11 + Direct2D + DirectWrite + DirectComposition (`kanso-ui`)
//! and pure in-memory Win32 APIs (`kanso-win32`, zero Windows Registry writes).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bar_view;
mod studio_view;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use kanso_taskbar::{
    AutoHideController, AutoHideTransition, BackdropPacer, BarLayout, BarPosition, BarTheme,
    EntryAction, GlassStyle, ReplacementTaskbarConfig, TaskbarEntry, apply_custom_order,
    load_custom_order, merge_taskbar_entries, reorder_entry, resolve_entry_activation,
    save_custom_order,
};
use kanso_ui::Spring;
use kanso_ui::layout::{LayoutResult, compute_layout_with_measure};
use kanso_ui::renderer::D2dOverlayRenderer;
use kanso_ui::window::{
    AppWindow, AppWindowEvent, MenuItem, OverlayEvent, OverlayWindow, SingleInstanceGuard,
};
use kanso_win32::{
    DesktopStripCapturer, ICON_EXPORT_SIZE, MonitorGeometry, SystemMetricsSnapshot,
    SystemTelemetrySampler, actions, discover_pinned_shortcuts, enumerate_taskbar_windows,
    extract_file_icon_rgba, extract_window_icon_rgba, hotkeys, init_com_apartment, shell,
};
use studio_view::{StudioTab, apply_studio_interaction, build_studio_tree};

// Minimal tray escape menu command IDs (full settings live in Kanso Studio)
const CMD_TRAY_OPEN_STUDIO: u32 = 1001;
const CMD_TRAY_RESTORE_QUIT: u32 = 1099;

// Per-icon dock context menu command IDs
const CMD_ENTRY_FOCUS: u32 = 2001;
const CMD_ENTRY_MINIMIZE: u32 = 2002;
const CMD_ENTRY_LAUNCH: u32 = 2003;
const CMD_ENTRY_CLOSE: u32 = 2004;
const CMD_ENTRY_MOVE_LEFT: u32 = 2005;
const CMD_ENTRY_MOVE_RIGHT: u32 = 2006;

/// On-demand **Kanso Studio** window state; dropped completely (`0 MB` idle RAM) when closed.
struct StudioHost {
    window: AppWindow,
    renderer: D2dOverlayRenderer,
    active_tab: StudioTab,
    hovered_id: Option<String>,
    pressed_id: Option<String>,
    dragging_slider: Option<(String, kanso_ui::Rect)>,
    status_line: String,
    width_pt: f32,
    height_pt: f32,
    scale: f32,
    last_layout: LayoutResult,
    dirty: bool,
}

impl StudioHost {
    fn open(cfg: &ReplacementTaskbarConfig, monitor: MonitorGeometry) -> Option<Self> {
        let scale = monitor.scale.max(1.0);
        let dark = cfg.theme != BarTheme::DaylightGlass;
        let window = AppWindow::new("Kanso Studio", 940.0, 640.0, scale, dark).ok()?;
        let (w_px, h_px) = window.client_size_px();
        let renderer = D2dOverlayRenderer::new(window.hwnd(), w_px, h_px, scale).ok()?;
        Some(Self {
            window,
            renderer,
            active_tab: StudioTab::Appearance,
            hovered_id: None,
            pressed_id: None,
            dragging_slider: None,
            status_line: "Ready · Zero Registry / In-Memory".to_owned(),
            width_pt: (w_px as f32 / scale).max(640.0),
            height_pt: (h_px as f32 / scale).max(480.0),
            scale,
            last_layout: LayoutResult::default(),
            dirty: true,
        })
    }

    fn render_if_dirty(&mut self, cfg: &ReplacementTaskbarConfig, monitor_info: &str) {
        if !self.dirty {
            return;
        }
        let tree = build_studio_tree(
            self.active_tab,
            cfg,
            self.hovered_id.as_deref(),
            &self.status_line,
            monitor_info,
            self.width_pt,
            self.height_pt,
        );
        self.last_layout = compute_layout_with_measure(
            &tree,
            self.width_pt,
            self.height_pt,
            |s, st| self.renderer.measure_text(s, st),
        );
        let _ = self
            .renderer
            .render(&self.last_layout.commands, self.width_pt, self.height_pt);
        self.dirty = false;
    }
}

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
        // Auto-hide or reserve_work_area=false while native taskbar is hidden:
        // expand work area to the full monitor instead of restoring the native taskbar's slot.
        let _ = shell::expand_work_area_to_full_monitor();
    }
}

/// Coalescing background worker that executes `SPI_SETWORKAREA` + `SPIF_SENDCHANGE` off the UI
/// thread so switching layouts, edges, or dragging sliders in Studio never stalls rendering.
struct ShellSyncWorker {
    pending: Arc<(Mutex<Option<(ReplacementTaskbarConfig, bool)>>, Condvar)>,
}

impl ShellSyncWorker {
    fn spawn(running: Arc<AtomicBool>) -> Self {
        let pending = Arc::new((Mutex::new(None::<(ReplacementTaskbarConfig, bool)>), Condvar::new()));
        let shared = pending.clone();
        let _ = std::thread::Builder::new()
            .name("kanso-shell-sync".to_owned())
            .spawn(move || {
                let (lock, cvar) = &*shared;
                loop {
                    let job = {
                        let Ok(mut guard) = lock.lock() else {
                            break;
                        };
                        while guard.is_none() && running.load(Ordering::Acquire) {
                            match cvar.wait(guard) {
                                Ok(g) => guard = g,
                                Err(_) => return,
                            }
                        }
                        if !running.load(Ordering::Acquire) {
                            break;
                        }
                        guard.take()
                    };
                    if let Some((cfg, invalidate_cache)) = job {
                        if invalidate_cache {
                            shell::invalidate_work_area_cache();
                        }
                        sync_shell_visibility_and_work_area(&cfg);
                    }
                }
            });
        Self { pending }
    }

    fn request(&self, cfg: &ReplacementTaskbarConfig, invalidate_cache: bool) {
        let (lock, cvar) = &*self.pending;
        if let Ok(mut guard) = lock.lock() {
            let prev_invalidate = guard.as_ref().is_some_and(|(_, inv)| *inv);
            *guard = Some((cfg.clone(), invalidate_cache || prev_invalidate));
            cvar.notify_one();
        }
    }

    fn wake_for_exit(&self) {
        let (lock, cvar) = &*self.pending;
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
            cvar.notify_all();
        }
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

fn build_tray_context_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::Action {
            id: CMD_TRAY_OPEN_STUDIO,
            label: "Open Kanso Studio...".to_owned(),
            checked: false,
        },
        MenuItem::Separator,
        MenuItem::Action {
            id: CMD_TRAY_RESTORE_QUIT,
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
    let open_studio_now = std::env::args().any(|a| a == "--settings");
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
    let mut last_overlay_bounds = (
        x_px,
        y_px,
        w_px,
        h_px,
        (monitor.scale * 100.0).round() as i32,
    );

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

    let shell_sync = ShellSyncWorker::spawn(running.clone());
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
    let mut studio: Option<StudioHost> = if open_studio_now {
        StudioHost::open(&cfg, monitor)
    } else {
        None
    };
    let mut monitor_info = format!(
        "{} × {} @ {:.0}%",
        monitor.width_px,
        monitor.height_px,
        monitor.scale * 100.0
    );
    let mut last_layout = compute_layout_with_measure(
        &bar_view::build_taskbar_tree(&cfg, &entries, &telemetry, None, None, true, canvas_w_pt, canvas_h_pt),
        canvas_w_pt,
        canvas_h_pt,
        |s, st| renderer.measure_text(s, st),
    );

    'main_loop: loop {
        // Block in the OS kernel at 0% idle CPU when settled; wake immediately on any input,
        // shell event, or worker `WM_KANSO_WAKE`. Use 6 ms pacing only while spring-animating.
        let studio_dirty = studio.as_ref().is_some_and(|s| s.dirty);
        let events = if dirty || studio_dirty {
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
                        &mut uploaded_backdrop_gen,
                        &mut canvas_w_pt,
                        &mut canvas_h_pt,
                        &mut last_overlay_bounds,
                        bar_visible,
                    );
                    let m = shell::primary_monitor_geometry();
                    monitor_info = format!("{} × {} @ {:.0}%", m.width_px, m.height_px, m.scale * 100.0);
                    if let Some(ref mut st) = studio {
                        st.dirty = true;
                    }
                    shell_sync.request(&cfg, true);
                    dirty = true;
                }
                OverlayEvent::TaskbarCreated => {
                    window.reinstall_tray_icon();
                    shell_sync.request(&cfg, true);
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
                            "btn-open-settings" => {
                                if let Some(ref st) = studio {
                                    st.window.focus();
                                } else {
                                    studio = StudioHost::open(&cfg, shell::primary_monitor_geometry());
                                }
                            }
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
                    // Right-clicking a dock icon opens its per-app menu; settings live exclusively in Kanso Studio.
                    let picked_entry = last_layout
                        .hit_test(x_pt, y_pt)
                        .and_then(|h| h.id.strip_prefix("entry:"))
                        .and_then(|id| entries.iter().enumerate().find(|(_, e)| e.id == id))
                        .map(|(idx, e)| (idx, e.clone()));

                    if let Some((idx, entry)) = picked_entry {
                        hold_open_count.fetch_add(1, Ordering::AcqRel);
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
                    }
                }
                OverlayEvent::TrayRightClick { screen_x, screen_y } => {
                    let menu = build_tray_context_menu();
                    match window.show_popup_menu(&menu, screen_x, screen_y) {
                        Some(CMD_TRAY_OPEN_STUDIO) => {
                            if let Some(ref st) = studio {
                                st.window.focus();
                            } else {
                                studio = StudioHost::open(&cfg, shell::primary_monitor_geometry());
                            }
                        }
                        Some(CMD_TRAY_RESTORE_QUIT) => break 'main_loop,
                        _ => {}
                    }
                }
                OverlayEvent::TrayLeftClick => {
                    if let Some(ref st) = studio {
                        st.window.focus();
                    } else {
                        studio = StudioHost::open(&cfg, shell::primary_monitor_geometry());
                    }
                }
            }
        }

        // Process dedicated Kanso Studio window events (and drop Studio to 0 MB when closed).
        let mut close_studio_now = false;
        let mut quit_from_studio = false;
        if let Some(ref mut st) = studio {
            let studio_events = st.window.take_events();
            for sev in studio_events {
                match sev {
                    AppWindowEvent::CloseRequested => {
                        close_studio_now = true;
                    }
                    AppWindowEvent::Resized { width_px, height_px } => {
                        st.width_pt = (width_px as f32 / st.scale).max(640.0);
                        st.height_pt = (height_px as f32 / st.scale).max(480.0);
                        let _ = st.renderer.resize(width_px, height_px, st.scale);
                        st.dirty = true;
                    }
                    AppWindowEvent::DpiChanged { scale } => {
                        st.scale = scale;
                        let (w_px, h_px) = st.window.client_size_px();
                        st.width_pt = (w_px as f32 / scale).max(640.0);
                        st.height_pt = (h_px as f32 / scale).max(480.0);
                        let _ = st.renderer.resize(w_px, h_px, scale);
                        st.dirty = true;
                    }
                    AppWindowEvent::MouseLeave => {
                        if st.hovered_id.take().is_some() {
                            st.dirty = true;
                        }
                    }
                    AppWindowEvent::CaptureLost => {
                        st.dragging_slider = None;
                        st.pressed_id = None;
                    }
                    AppWindowEvent::MouseMove { x_pt, y_pt } => {
                        if let Some((ref slider_id, rect)) = st.dragging_slider.clone() {
                            let frac = ((x_pt - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0);
                            let act = apply_studio_interaction(
                                slider_id,
                                Some(frac),
                                &mut cfg,
                                &mut st.active_tab,
                            );
                            apply_studio_side_effects(
                                &act,
                                &cfg,
                                &window,
                                &mut renderer,
                                &shell_sync,
                                &shared_config,
                                &shared_order,
                                &shared_backdrop,
                                &backdrop_gen,
                                &mut uploaded_backdrop_gen,
                                &hotkeys_enabled,
                                &auto_hide_revealed,
                                &mut bar_visible,
                                &mut canvas_w_pt,
                                &mut canvas_h_pt,
                                &mut last_overlay_bounds,
                                st,
                                &mut dirty,
                                &mut close_studio_now,
                                &mut quit_from_studio,
                            );
                        } else {
                            let next_hover = st.last_layout.hit_test(x_pt, y_pt).map(|h| h.id.clone());
                            if next_hover != st.hovered_id {
                                st.hovered_id = next_hover;
                                st.dirty = true;
                            }
                        }
                    }
                    AppWindowEvent::LeftDown { x_pt, y_pt } => {
                        let hit = st.last_layout.hit_test(x_pt, y_pt).cloned();
                        if let Some(hit) = hit {
                            if hit.id.starts_with("slider-") {
                                st.pressed_id = None;
                                let frac = ((x_pt - hit.rect.x) / hit.rect.w.max(1.0)).clamp(0.0, 1.0);
                                st.dragging_slider = Some((hit.id.clone(), hit.rect));
                                let act = apply_studio_interaction(
                                    &hit.id,
                                    Some(frac),
                                    &mut cfg,
                                    &mut st.active_tab,
                                );
                                apply_studio_side_effects(
                                    &act,
                                    &cfg,
                                    &window,
                                    &mut renderer,
                                    &shell_sync,
                                    &shared_config,
                                    &shared_order,
                                    &shared_backdrop,
                                    &backdrop_gen,
                                    &mut uploaded_backdrop_gen,
                                    &hotkeys_enabled,
                                    &auto_hide_revealed,
                                    &mut bar_visible,
                                    &mut canvas_w_pt,
                                    &mut canvas_h_pt,
                                    &mut last_overlay_bounds,
                                    st,
                                    &mut dirty,
                                    &mut close_studio_now,
                                    &mut quit_from_studio,
                                );
                            } else {
                                st.pressed_id = Some(hit.id);
                            }
                        } else {
                            st.pressed_id = None;
                        }
                    }
                    AppWindowEvent::LeftUp { x_pt, y_pt } => {
                        if st.dragging_slider.take().is_some() {
                            st.pressed_id = None;
                            st.dirty = true;
                        } else {
                            let pressed = st.pressed_id.take();
                            if let Some(hit) = st.last_layout.hit_test(x_pt, y_pt).cloned()
                                && pressed.as_deref() == Some(hit.id.as_str())
                            {
                                let act = apply_studio_interaction(
                                    &hit.id,
                                    None,
                                    &mut cfg,
                                    &mut st.active_tab,
                                );
                                apply_studio_side_effects(
                                    &act,
                                    &cfg,
                                    &window,
                                    &mut renderer,
                                    &shell_sync,
                                    &shared_config,
                                    &shared_order,
                                    &shared_backdrop,
                                    &backdrop_gen,
                                    &mut uploaded_backdrop_gen,
                                    &hotkeys_enabled,
                                    &auto_hide_revealed,
                                    &mut bar_visible,
                                    &mut canvas_w_pt,
                                    &mut canvas_h_pt,
                                    &mut last_overlay_bounds,
                                    st,
                                    &mut dirty,
                                    &mut close_studio_now,
                                    &mut quit_from_studio,
                                );
                            }
                        }
                    }
                }
            }
            if !close_studio_now && !quit_from_studio {
                st.render_if_dirty(&cfg, &monitor_info);
            }
        }
        if quit_from_studio {
            break 'main_loop;
        }
        if close_studio_now {
            studio = None;
        }

        reveal_spring.set_target(if bar_visible { 1.0 } else { 0.0 });
        animating = reveal_spring.step(dt_sec);
        if animating {
            dirty = true;
        }

        if dirty {
            let progress = reveal_spring.value;
            let visible_for_draw = progress > 0.005 || bar_visible;
            if !visible_for_draw {
                window.set_interactive_regions(Vec::new(), &[], false);
                window.set_visible(false);
                dirty = false;
                continue;
            }
            window.set_visible(true);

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

            let slide_dist = canvas_h_pt + 14.0;
            let y_offset_pt = match cfg.position {
                BarPosition::Bottom => (1.0 - progress) * slide_dist,
                BarPosition::Top => -(1.0 - progress) * slide_dist,
            };

            if progress >= 0.85 {
                let region_rects = bar_view::compute_window_region_rects(
                    &last_layout,
                    y_offset_pt,
                    canvas_w_pt,
                    canvas_h_pt,
                );
                window.set_interactive_regions(
                    last_layout.interactive_rects.clone(),
                    &region_rects,
                    true,
                );
            } else {
                // While sliding in/out, stay 100% click-through and unclipped so animation is smooth.
                window.set_interactive_regions(Vec::new(), &[], false);
            }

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
    shell_sync.wake_for_exit();
    // Invariant #4: unhook keyboard hook strictly on process exit, then restore native taskbar.
    hotkeys::stop_win_number_hook();
    shell::restore_native_taskbar_now();
}

#[allow(clippy::too_many_arguments)]
fn reposition_overlay_and_recapture(
    cfg: &ReplacementTaskbarConfig,
    window: &OverlayWindow,
    renderer: &mut D2dOverlayRenderer,
    shared_backdrop: &Arc<Mutex<BackdropFrame>>,
    backdrop_gen: &AtomicU64,
    uploaded_backdrop_gen: &mut u64,
    canvas_w_pt: &mut f32,
    canvas_h_pt: &mut f32,
    last_overlay_bounds: &mut (i32, i32, i32, i32, i32),
    bar_visible: bool,
) {
    let monitor = shell::primary_monitor_geometry();
    let (x, y, w, h, cw, ch) = compute_overlay_bounds_px(cfg, monitor);
    let scale_i = (monitor.scale * 100.0).round() as i32;
    let next_bounds = (x, y, w, h, scale_i);
    if next_bounds == *last_overlay_bounds {
        return;
    }
    let (_, _, prev_w, prev_h, prev_scale_i) = *last_overlay_bounds;
    let size_or_scale_changed = (w, h, scale_i) != (prev_w, prev_h, prev_scale_i);
    *last_overlay_bounds = next_bounds;
    *canvas_w_pt = cw;
    *canvas_h_pt = ch;

    if !cfg.hide_in_screenshots {
        // Hide overlay briefly before recapturing the new edge strip so it never captures itself.
        window.set_visible(false);
        std::thread::sleep(Duration::from_millis(25));
        let mut cap = DesktopStripCapturer::new();
        let mut scratch = Vec::new();
        if capture_strip_into(&mut cap, cfg, monitor, shared_backdrop, &mut scratch, backdrop_gen)
            && let Ok(bd) = shared_backdrop.lock()
            && bd.width > 0
            && bd.height > 0
        {
            renderer.upload_backdrop_bgra(bd.width, bd.height, &bd.bgra);
            *uploaded_backdrop_gen = bd.generation;
        }
        window.set_visible(bar_visible);
    }

    window.set_bounds(x, y, w, h, monitor.scale);
    if size_or_scale_changed {
        let _ = renderer.resize(w as u32, h as u32, monitor.scale);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_studio_side_effects(
    act: &studio_view::StudioAction,
    cfg: &ReplacementTaskbarConfig,
    window: &OverlayWindow,
    renderer: &mut D2dOverlayRenderer,
    shell_sync: &ShellSyncWorker,
    shared_config: &Arc<Mutex<ReplacementTaskbarConfig>>,
    shared_order: &Arc<Mutex<Vec<String>>>,
    shared_backdrop: &Arc<Mutex<BackdropFrame>>,
    backdrop_gen: &AtomicU64,
    uploaded_backdrop_gen: &mut u64,
    hotkeys_enabled: &Arc<AtomicBool>,
    auto_hide_revealed: &Arc<AtomicBool>,
    bar_visible: &mut bool,
    canvas_w_pt: &mut f32,
    canvas_h_pt: &mut f32,
    last_overlay_bounds: &mut (i32, i32, i32, i32, i32),
    studio: &mut StudioHost,
    bar_dirty: &mut bool,
    close_studio_now: &mut bool,
    quit_from_studio: &mut bool,
) {
    if let Some(ref msg) = act.status_message {
        studio.status_line = msg.clone();
    }
    if act.restore_and_quit {
        *quit_from_studio = true;
        return;
    }
    if act.close_studio {
        *close_studio_now = true;
        return;
    }
    if act.reset_order
        && let Ok(mut order) = shared_order.lock()
    {
        order.clear();
        save_custom_order(&order);
        *bar_dirty = true;
    }
    if act.tab_changed || act.config_changed || act.reset_order {
        studio.dirty = true;
    }
    if !act.config_changed {
        return;
    }
    if let Ok(mut guard) = shared_config.lock() {
        *guard = cfg.clone();
    }
    if !cfg.auto_hide {
        *bar_visible = true;
        auto_hide_revealed.store(true, Ordering::Release);
    }
    if act.screenshots_changed {
        window.set_exclude_from_capture(cfg.hide_in_screenshots);
    }
    if act.hotkeys_changed {
        hotkeys_enabled.store(cfg.enable_win_number_shortcuts, Ordering::Release);
    }
    if act.theme_changed {
        studio
            .window
            .set_dark_titlebar(cfg.theme != BarTheme::DaylightGlass);
    }
    if act.sync_shell {
        shell_sync.request(cfg, false);
    }
    if act.reposition {
        reposition_overlay_and_recapture(
            cfg,
            window,
            renderer,
            shared_backdrop,
            backdrop_gen,
            uploaded_backdrop_gen,
            canvas_w_pt,
            canvas_h_pt,
            last_overlay_bounds,
            *bar_visible,
        );
    }
    *bar_dirty = true;
}
