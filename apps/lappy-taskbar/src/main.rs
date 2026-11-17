//! **LappyTools Studio — Windows UI Customizer Framework**
//!
//! Built with [Rune (`anomalyco/rune`)](https://github.com/anomalyco/rune) and `rune-fx`.
//!
//! - Interactive window: `.\run-studio.bat` or `cargo run -p lappy-taskbar-app`
//! - Headless PNG snapshot: `cargo run -p lappy-taskbar-app -- --snap studio.png --scale 2`
//! - Headless scenes: `--scene liquid-glass | glass-tab | wallpapers-tab | daemon-tab | clear | light`

pub mod compositor;
pub mod state;
pub mod ui;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use lappy_taskbar::{OverlayBarMode, TaskbarConfig};
use lappy_wallpaper::GifFrame;
use lappy_win32::{
    SystemTelemetrySampler, TaskbarBackendMode, Win32TaskbarSpec, apply_taskbar_spec,
};
use rune::{Align, App, AppSpec, OverlaySpec, Pixels, ScreenEdge};

use crate::compositor::LappyCompositor;
use crate::state::{
    AppState, LiveWidgets, MediaWallpaperRuntime, OverlayState, StudioAppearance, StudioTab,
};
use crate::ui::{overlay_bar_view, view};

fn main() {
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

    if !is_headless && !rune::single_instance("com.lappytools.studio") {
        // Another instance is already running in the background; `single_instance`
        // signalled it to reopen and focus its Studio window.
        return;
    }

    let shared_widgets = LiveWidgets::default();
    let shared_win32_spec: Arc<Mutex<Option<Win32TaskbarSpec>>> = Arc::new(Mutex::new(None));
    let shared_gif_frames: Arc<Mutex<Vec<GifFrame>>> = Arc::new(Mutex::new(Vec::new()));
    let gif_pixels = Pixels::new();
    gif_pixels.set(
        2,
        2,
        vec![
            16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255, 16, 24, 38, 255,
        ],
    );

    if !is_headless {
        let producer_widgets = shared_widgets.clone();
        let enforcer_spec = shared_win32_spec.clone();
        std::thread::spawn(move || {
            let mut sampler = SystemTelemetrySampler::new();
            let mut tick: u32 = 0;
            loop {
                if let Ok(guard) = enforcer_spec.lock()
                    && let Some(spec) = *guard
                {
                    let _ = apply_taskbar_spec(&spec, TaskbarBackendMode::LiveWin32);
                }
                if tick.is_multiple_of(5) {
                    let snap = sampler.sample_live();
                    producer_widgets.publish(&snap);
                }
                tick = tick.wrapping_add(1);
                std::thread::sleep(Duration::from_millis(150));
            }
        });

        // Dedicated animated GIF live wallpaper frame streamer thread
        let anim_frames = shared_gif_frames.clone();
        let anim_pixels = gif_pixels.clone();
        std::thread::spawn(move || {
            let mut frame_idx = 0usize;
            loop {
                let next_frame = {
                    if let Ok(guard) = anim_frames.lock() {
                        if guard.is_empty() {
                            None
                        } else {
                            frame_idx %= guard.len();
                            let f = guard[frame_idx].clone();
                            frame_idx = (frame_idx + 1) % guard.len();
                            Some(f)
                        }
                    } else {
                        None
                    }
                };
                if let Some(frame) = next_frame {
                    anim_pixels.set(frame.width, frame.height, frame.rgba);
                    std::thread::sleep(frame.delay);
                } else {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        });
    }

    let spec = AppSpec::<AppState> {
        min_size: Some((920.0, 620.0)),
        scenes: &[
            ("liquid-glass", |s| {
                s.tab = StudioTab::Taskbar;
                s.taskbar.select_preset(0);
            }),
            ("glass-tab", |s| {
                s.tab = StudioTab::LiquidGlass;
                s.taskbar.select_preset(0);
            }),
            ("wallpapers-tab", |s| {
                s.tab = StudioTab::Wallpapers;
                s.select_wallpaper_and_apply(1);
            }),
            ("daemon-tab", |s| {
                s.tab = StudioTab::BackgroundDaemon;
                s.taskbar.select_preset(0);
            }),
            ("clear", |s| {
                s.tab = StudioTab::Taskbar;
                s.taskbar.select_preset(1);
            }),
            ("light", |s| {
                s.appearance = StudioAppearance::Light;
                s.tab = StudioTab::LiquidGlass;
                s.taskbar.select_preset(0);
            }),
            ("overlay", |s| {
                s.tab = StudioTab::Taskbar;
                s.taskbar.select_preset(3);
                s.taskbar.config.overlay_mode = OverlayBarMode::BottomDock;
            }),
        ],
        ..AppSpec::new(
            "LappyTools — Windows UI Customizer Studio",
            (1020.0, 680.0),
            AppState::default,
            view,
        )
    };

    let mut app = App::new(spec)
        .compositor(LappyCompositor::default())
        .keep_running()
        .on_close(|s: &mut AppState, tx| {
            if !s.keep_running_in_bg {
                s.reset_all();
                tx.quit();
            }
        });

    let overlay_handle = app.overlay(
        OverlaySpec {
            name: "LappyTools Hybrid Overlay",
            size: (540.0, 34.0),
            edge: ScreenEdge::Top,
            margin: 10.0,
            align: Align::Center,
            inset: 0.0,
            interactive: false,
            view: overlay_bar_view,
        },
        OverlayState {
            config: TaskbarConfig::default(),
            widgets: shared_widgets.clone(),
        },
    );

    app.init(move || {
        let media = MediaWallpaperRuntime {
            video_player: None,
            gif_pixels,
            static_pixels: Pixels::new(),
            shared_gif_frames,
        };
        let mut state = AppState {
            widgets: shared_widgets,
            media,
            overlay_handle: Some(overlay_handle),
            shared_win32_spec,
            ..AppState::default()
        };
        if !is_headless {
            state.apply_all();
        }
        state
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use lappy_taskbar::BackdropKind;
    use lappy_win32::SystemMetricsSnapshot;
    use rune::{Env, Runtime};

    #[test]
    fn switching_tabs_presets_and_wallpapers_updates_state() {
        let mut rt = Runtime::new(
            AppState::default(),
            view,
            (1020.0, 680.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.taskbar.config.backdrop, BackdropKind::LiquidGlass);
        assert!(rt.state.taskbar.config.glass.enabled);

        // Toggle Start Menu preview on stage via the simulated Start button
        let (sx, sy) = rt
            .find("preview-start-btn")
            .expect("preview-start-btn exists");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.taskbar.config.glass.show_start_menu_on_stage);

        // Switch to Wallpapers tab in left navigation rail
        let (wx, wy) = rt.find("tab-wallpapers").expect("tab-wallpapers exists");
        rt.pointer_down(wx, wy);
        rt.pointer_up(wx, wy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tab, StudioTab::Wallpapers);

        // Switch back to Taskbar tab and click Reset Default
        let (tx_pt, ty_pt) = rt.find("tab-taskbar").expect("tab-taskbar exists");
        rt.pointer_down(tx_pt, ty_pt);
        rt.pointer_up(tx_pt, ty_pt);
        rt.frame(1.0 / 60.0);

        let (rx, ry) = rt.find("btn-reset").expect("btn-reset exists");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.taskbar.config.backdrop, BackdropKind::Native);
    }

    #[test]
    fn live_widgets_update_studio_and_overlay_without_rebuild() {
        let widgets = LiveWidgets::default();
        let mut overlay_rt = Runtime::new(
            OverlayState {
                config: TaskbarConfig::preset_liquid_glass(),
                widgets: widgets.clone(),
            },
            overlay_bar_view,
            (540.0, 34.0),
            Env::new(true, 2.0),
        );
        overlay_rt.frame(0.0);
        assert!(overlay_rt.find("overlay-active-window").is_some());
        assert!(overlay_rt.find("overlay-cpu-ram").is_some());
        assert!(overlay_rt.find("overlay-clock").is_some());

        let snap = SystemMetricsSnapshot {
            cpu_usage_pct: 48.0,
            memory_load_pct: 65,
            memory_used_gb: 10.4,
            memory_total_gb: 16.0,
            clock_hm: "18:15".to_owned(),
            clock_hms: "18:15:42".to_owned(),
            active_window_title: "Cargo Build".to_owned(),
        };
        widgets.publish(&snap);
        overlay_rt.frame(1.0 / 60.0);
        assert_eq!(&*widgets.clock_hms.get(), "18:15:42");
        assert_eq!(&*widgets.active_window.get(), "WS 1 · Cargo Build");
        assert_eq!(&*widgets.cpu_ram_short.get(), "CPU 48% · RAM 65%");
    }
}
