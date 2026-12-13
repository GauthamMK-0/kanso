use std::sync::Mutex;

use kanso_core::RgbaColor;
use kanso_ui::layout::compute_layout;
use kanso_ui::renderer::D2dOverlayRenderer;
use kanso_ui::window::{OverlayWindow, SingleInstanceGuard};
use kanso_ui::{Align, DrawCmd, GlassAppearance, Insets, Rect, Spring, TextStyle, UiNode};

static GPU_WIN_LOCK: Mutex<()> = Mutex::new(());

fn sample_glass() -> GlassAppearance {
    GlassAppearance {
        blur_sigma_pt: 5.5,
        bevel_pt: 11.0,
        refraction: 0.48,
        dispersion: 0.22,
        vibrancy: 1.45,
        is_dark: true,
        tint: RgbaColor::new(18, 20, 26, 40),
        specular_rim: RgbaColor::new(255, 255, 255, 140),
        border: RgbaColor::new(255, 255, 255, 45),
        border_width: 0.75,
        shadow_alpha: 0.35,
    }
}

#[test]
fn spring_bidirectional_retarget_and_extreme_dt_stability() {
    let mut s = Spring::snappy(0.0);
    s.set_target(1.0);
    for _ in 0..120 {
        s.step(1.0 / 60.0);
    }
    assert!(!s.is_animating());
    assert!((s.value - 1.0).abs() < 1e-4);

    // Mid-flight reversal
    s.set_target(0.0);
    for _ in 0..10 {
        s.step(1.0 / 60.0);
    }
    assert!(s.is_animating());
    s.set_target(0.25);
    for _ in 0..150 {
        s.step(1.0 / 60.0);
    }
    assert!(!s.is_animating());
    assert!((s.value - 0.25).abs() < 1e-4);

    // Extreme dt inputs never produce NaN or infinity
    s.set_target(1.0);
    for dt in [0.0, -5.0, 100.0] {
        let _ = s.step(dt);
        assert!(s.value.is_finite());
        assert!(s.velocity.is_finite());
    }
}

#[test]
fn layout_z_order_hit_testing_alignment_and_commands() {
    let glass = sample_glass();
    let root = UiNode::col()
        .size(600.0, 120.0)
        .pad(Insets::all(10.0))
        .justify(Align::SpaceBetween)
        .child(
            UiNode::row()
                .h(48.0)
                .gap(8.0)
                .align_items(Align::Center)
                .glass(glass)
                .radius(14.0)
                .hit_id("parent-pill")
                .child(
                    UiNode::icon("app-icon", 28.0)
                        .radius(6.0)
                        .with_fallback_badge("A", RgbaColor::rgb(37, 99, 235))
                        .hit_id("child-icon"),
                )
                .child(UiNode::label(
                    "Kanso UI",
                    TextStyle::new(12.0, 600, RgbaColor::rgb(255, 255, 255))
                        .centered()
                        .tabular(),
                )),
        )
        .child(
            UiNode::row()
                .h(32.0)
                .fill(RgbaColor::rgb(30, 40, 60))
                .border(1.0, RgbaColor::rgb(255, 255, 255))
                .radius(8.0)
                .hit_id("footer-btn"),
        );

    let res = compute_layout(&root, 600.0, 120.0);
    assert!(res.commands.iter().any(|c| matches!(c, DrawCmd::GlassPill { .. })));
    assert!(res.commands.iter().any(|c| matches!(c, DrawCmd::Icon { .. })));
    assert!(res.commands.iter().any(|c| matches!(c, DrawCmd::Text { .. })));
    assert!(res.commands.iter().any(|c| matches!(c, DrawCmd::FillRoundedRect { .. })));
    assert!(res.commands.iter().any(|c| matches!(c, DrawCmd::StrokeRoundedRect { .. })));

    let icon_region = res
        .hit_regions
        .iter()
        .find(|r| r.id == "child-icon")
        .expect("child-icon hit region");
    let hit = res
        .hit_test(
            icon_region.rect.x + icon_region.rect.w * 0.5,
            icon_region.rect.y + icon_region.rect.h * 0.5,
        )
        .expect("hit_test over child-icon");
    assert_eq!(hit.id, "child-icon", "topmost child must win hit_test");

    // Empty vertical middle gap between top row and bottom row must not be interactive
    assert!(!res.is_interactive_point(300.0, 68.0));
}

#[test]
fn single_instance_guard_exclusivity_and_release() {
    let name = format!("Local\\KansoRegressionSingleInstance_{}", std::process::id());
    let g1 = SingleInstanceGuard::acquire(&name).expect("first lock acquire");
    assert!(
        SingleInstanceGuard::acquire(&name).is_none(),
        "second concurrent acquire must fail"
    );
    drop(g1);
    let _g2 = SingleInstanceGuard::acquire(&name).expect("re-acquire after drop must succeed");
}

#[test]
fn d3d11_d2d_directcomposition_and_hlsl_liquid_glass_end_to_end() {
    let _guard = GPU_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let win = OverlayWindow::new("Kanso GPU Smoke", -32000, -32000, 640, 80, 1.0, true)
        .expect("create offscreen OverlayWindow");
    win.set_visible(false);

    let mut renderer =
        D2dOverlayRenderer::new(win.hwnd(), 640, 80, 1.0).expect("create D2dOverlayRenderer");
    assert!(
        renderer.has_liquid_glass(),
        "HLSL LiquidGlassPass must compile and initialize on D3D11"
    );

    // Upload synthetic 320x40 BGRA8 desktop backdrop strip
    let mut bgra = vec![0u8; 320 * 40 * 4];
    for (idx, px) in bgra.chunks_exact_mut(4).enumerate() {
        px[0] = (idx % 255) as u8;
        px[1] = ((idx / 3) % 255) as u8;
        px[2] = 64;
        px[3] = 255;
    }
    renderer.upload_backdrop_bgra(320, 40, &bgra);

    // Upload 64x64 RGBA icon
    let icon_rgba = vec![200u8; 64 * 64 * 4];
    renderer.upload_icon_rgba("smoke-icon".to_owned(), 64, &icon_rgba);
    assert!(renderer.has_icon("smoke-icon"));

    let style = TextStyle::new(12.0, 600, RgbaColor::rgb(248, 250, 255)).tabular();
    let (tw, th) = renderer.measure_text("12:34", style);
    assert!(tw > 0.0 && th > 0.0);

    let tree = UiNode::row()
        .size(640.0, 80.0)
        .pad(Insets::xy(12.0, 10.0))
        .justify(Align::Center)
        .align_items(Align::Center)
        .child(
            UiNode::row()
                .h(52.0)
                .pad(Insets::xy(12.0, 0.0))
                .gap(10.0)
                .radius(16.0)
                .glass(sample_glass())
                .align_items(Align::Center)
                .child(UiNode::icon("smoke-icon", 28.0).radius(6.0))
                .child(UiNode::label("12:34", style)),
        );

    let layout = compute_layout(&tree, 640.0, 80.0);
    assert!(!layout.commands.is_empty());
    renderer
        .render(&layout.commands, 640.0, 80.0)
        .expect("render standard frame");
    renderer
        .render_with_transform(&layout.commands, 640.0, 80.0, 4.0, 0.75)
        .expect("render transformed frame");

    renderer.resize(800, 96, 1.25).expect("resize swapchain + DPI");
    renderer
        .render(&layout.commands, 640.0, 76.8)
        .expect("render after resize");

    // Issue #37 regression: overflowing pitch/dimensions, undersized buffers, and
    // CreateTexture2D failures (>16384 max D3D11 dimension) must NEVER call UpdateSubresource
    // against a stale mismatched texture or panic.
    renderer.upload_backdrop_bgra(u32::MAX, 1, &[]);
    renderer.upload_backdrop_bgra(0x4000_0001, 1, &[0u8; 64]);
    renderer.upload_backdrop_bgra(65_536, 65_536, &[0u8; 64]);
    renderer.upload_backdrop_bgra(32_768, 1, &vec![128u8; 32_768 * 4]);
    renderer.upload_icon_rgba("overflow-icon".to_owned(), u32::MAX, &[]);
    renderer.upload_icon_rgba("undersized-icon".to_owned(), 64, &[0u8; 16]);
    assert!(!renderer.has_icon("overflow-icon"));
    assert!(!renderer.has_icon("undersized-icon"));
    // Valid backdrop upload + render still succeeds cleanly afterwards.
    let valid_bgra = vec![200u8; 32 * 8 * 4];
    renderer.upload_backdrop_bgra(32, 8, &valid_bgra);
    renderer
        .render(&layout.commands, 640.0, 76.8)
        .expect("render after failed/valid backdrop uploads");

    // Also exercise Rect::contains edge boundary
    let r = Rect::new(10.0, 10.0, 20.0, 20.0);
    assert!(r.contains(10.0, 10.0));
    assert!(r.contains(30.0, 30.0));
    assert!(!r.contains(30.1, 15.0));
}
