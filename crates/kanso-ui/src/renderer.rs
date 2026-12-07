//! Native Windows **Direct3D 11 + Direct2D + DirectWrite + DirectComposition** renderer.
//!
//! Designed for ultra-low RAM (`~15–35 MB` resident) and crisp HiDPI glass overlays:
//! - Allocates an exact-sized `DXGI_ALPHA_MODE_PREMULTIPLIED` swapchain bound to `IDCompositionVisual`
//! - Hardware-accelerated `CLSID_D2D1GaussianBlur` over the live desktop `BGRA8` strip
//! - Cached `IDWriteTextFormat` styles and `64×64` GPU `ID2D1Bitmap1` app icons

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use kanso_core::RgbaColor;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED,
    D2D1_BORDER_MODE_HARD, D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT, D2D1CreateFactory,
    ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Effect, ID2D1Factory1, ID2D1Image,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{Interface, PCWSTR, Result as WinResult};
use windows_numerics::{Matrix3x2, Vector2};

use crate::layout::{DrawCmd, GlassAppearance, Rect, TextAlign, TextStyle};

#[inline]
fn to_d2d_color(c: RgbaColor) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_f32_array();
    D2D1_COLOR_F { r, g, b, a }
}

#[inline]
fn to_d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct TextFormatKey {
    size_tenths: u32,
    weight: u16,
    align: u8,
}

/// Hardware-accelerated Direct2D + DirectComposition overlay renderer for a single `HWND`.
pub struct D2dOverlayRenderer {
    _d3d_device: ID3D11Device,
    d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    dwrite: IDWriteFactory,
    dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    swap_chain: IDXGISwapChain1,
    target_bitmap: Option<ID2D1Bitmap1>,
    blur_effect: Option<ID2D1Effect>,
    backdrop_bitmap: Option<(u32, u32, ID2D1Bitmap1)>,
    icon_cache: HashMap<String, ID2D1Bitmap1>,
    text_formats: HashMap<TextFormatKey, IDWriteTextFormat>,
    width_px: u32,
    height_px: u32,
    scale: f32,
}

impl D2dOverlayRenderer {
    /// Creates a new D3D11 + Direct2D + DirectComposition pipeline attached to `hwnd`.
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, scale: f32) -> WinResult<Self> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let scale = scale.max(1.0);

        // SAFETY: Initializing standard D3D11, Direct2D, DirectWrite, and DirectComposition COM devices.
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut d3d_device: Option<ID3D11Device> = None;
            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            );
            if hr.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )?;
            }
            let d3d_device = d3d_device.expect("D3D11 device created");
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let dxgi_adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = dxgi_adapter.GetParent()?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width_px,
                Height: height_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap_chain = dxgi_factory.CreateSwapChainForComposition(&d3d_device, &sc_desc, None)?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dcomp_target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let dcomp_visual = dcomp.CreateVisual()?;
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp.Commit()?;

            let blur_effect = dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok();
            if let Some(ref fx) = blur_effect {
                let border_mode = (D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes();
                let _ = fx.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &border_mode,
                );
            }

            let mut this = Self {
                _d3d_device: d3d_device,
                d2d_factory,
                _d2d_device: d2d_device,
                dc,
                dwrite,
                dcomp,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                swap_chain,
                target_bitmap: None,
                blur_effect,
                backdrop_bitmap: None,
                icon_cache: HashMap::new(),
                text_formats: HashMap::new(),
                width_px,
                height_px,
                scale,
            };
            this.bind_swapchain_target()?;
            Ok(this)
        }
    }

    fn bind_swapchain_target(&mut self) -> WinResult<()> {
        // SAFETY: Binding backbuffer 0 of our composition swapchain as the D2D1 render target.
        unsafe {
            self.dc.SetTarget(None);
            self.target_bitmap = None;

            let surface: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let dpi = 96.0 * self.scale;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&bmp);
            self.dc.SetDpi(dpi, dpi);
            self.target_bitmap = Some(bmp);
            Ok(())
        }
    }

    /// Resizes the composition swapchain if the physical pixel bounds or DPI scale changed.
    pub fn resize(&mut self, width_px: u32, height_px: u32, scale: f32) -> WinResult<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let scale = scale.max(1.0);
        if self.width_px == width_px
            && self.height_px == height_px
            && (self.scale - scale).abs() < 0.001
        {
            return Ok(());
        }

        // SAFETY: Detaching D2D target before resizing DXGI swapchain buffers.
        unsafe {
            self.dc.SetTarget(None);
            self.target_bitmap = None;
            self.swap_chain
                .ResizeBuffers(2, width_px, height_px, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())?;
        }
        self.width_px = width_px;
        self.height_px = height_px;
        self.scale = scale;
        self.bind_swapchain_target()?;
        // SAFETY: Committing DirectComposition visual tree after resize.
        unsafe {
            self.dcomp.Commit()?;
        }
        Ok(())
    }

    /// Uploads a raw top-down `BGRA8` desktop backdrop strip for glass blur refraction.
    pub fn upload_backdrop_bgra(&mut self, width: u32, height: u32, bgra: &[u8]) {
        let needed = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || bgra.len() < needed {
            return;
        }

        let reuse = self
            .backdrop_bitmap
            .as_ref()
            .is_some_and(|(w, h, _)| *w == width && *h == height);

        // SAFETY: Creating or updating a GPU-side D2D1 bitmap from `bgra` (`width * 4` stride).
        unsafe {
            if !reuse {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                    ..Default::default()
                };
                if let Ok(bmp) = self.dc.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra.as_ptr().cast::<c_void>()),
                    width * 4,
                    &props,
                ) {
                    self.backdrop_bitmap = Some((width, height, bmp));
                }
            } else if let Some((_, _, ref bmp)) = self.backdrop_bitmap {
                let dst = D2D_RECT_U {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                let _ = bmp.CopyFromMemory(
                    Some(&dst),
                    bgra.as_ptr().cast::<c_void>(),
                    width * 4,
                );
            }
        }
    }

    /// Returns whether an icon key is already uploaded to the GPU bitmap cache.
    #[must_use]
    pub fn has_icon(&self, key: &str) -> bool {
        self.icon_cache.contains_key(key)
    }

    /// Uploads a straight-RGBA icon (`size × size`) into the premultiplied-BGRA GPU cache.
    pub fn upload_icon_rgba(&mut self, key: String, size: u32, rgba: &[u8]) {
        let expected = (size as usize) * (size as usize) * 4;
        if size == 0 || rgba.len() < expected {
            return;
        }
        let mut premul_bgra = Vec::with_capacity(expected);
        for px in rgba[..expected].chunks_exact(4) {
            let a = u16::from(px[3]);
            let r = ((u16::from(px[0]) * a + 127) / 255) as u8;
            let g = ((u16::from(px[1]) * a + 127) / 255) as u8;
            let b = ((u16::from(px[2]) * a + 127) / 255) as u8;
            premul_bgra.extend_from_slice(&[b, g, r, px[3]]);
        }

        // SAFETY: Creating a premultiplied-BGRA GPU bitmap for crisp icon rendering.
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                ..Default::default()
            };
            if let Ok(bmp) = self.dc.CreateBitmap(
                D2D_SIZE_U {
                    width: size,
                    height: size,
                },
                Some(premul_bgra.as_ptr().cast::<c_void>()),
                size * 4,
                &props,
            ) {
                self.icon_cache.insert(key, bmp);
            }
        }
    }

    fn get_or_create_text_format(&mut self, style: TextStyle) -> Option<IDWriteTextFormat> {
        let key = TextFormatKey {
            size_tenths: (style.size_pt * 10.0).round() as u32,
            weight: style.weight,
            align: match style.align {
                TextAlign::Leading => 0,
                TextAlign::Center => 1,
                TextAlign::Trailing => 2,
            },
        };
        if let Some(fmt) = self.text_formats.get(&key) {
            return Some(fmt.clone());
        }

        let family: Vec<u16> = "Segoe UI Variable Text\0".encode_utf16().collect();
        let locale: Vec<u16> = "en-us\0".encode_utf16().collect();
        // SAFETY: Creating a cached DirectWrite text format object.
        unsafe {
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(family.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(i32::from(style.weight)),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    style.size_pt,
                    PCWSTR(locale.as_ptr()),
                )
                .ok()?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetTextAlignment(match style.align {
                TextAlign::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.text_formats.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    /// Renders a flattened draw list and presents the DirectComposition swapchain.
    pub fn render(&mut self, commands: &[DrawCmd], canvas_w_pt: f32, canvas_h_pt: f32) -> WinResult<()> {
        // SAFETY: Standard BeginDraw -> draw primitives -> EndDraw -> Present cycle.
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            for cmd in commands {
                match cmd {
                    DrawCmd::GlassPill {
                        rect,
                        radius,
                        appearance,
                    } => {
                        self.draw_glass_pill(*rect, *radius, *appearance, canvas_w_pt, canvas_h_pt);
                    }
                    DrawCmd::FillRoundedRect {
                        rect,
                        radius,
                        color,
                    } => {
                        if let Ok(brush) = self.dc.CreateSolidColorBrush(&to_d2d_color(*color), None) {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: to_d2d_rect(*rect),
                                radiusX: *radius,
                                radiusY: *radius,
                            };
                            self.dc.FillRoundedRectangle(&rr, &brush);
                        }
                    }
                    DrawCmd::StrokeRoundedRect {
                        rect,
                        radius,
                        width,
                        color,
                    } => {
                        if let Ok(brush) = self.dc.CreateSolidColorBrush(&to_d2d_color(*color), None) {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: to_d2d_rect(*rect),
                                radiusX: *radius,
                                radiusY: *radius,
                            };
                            self.dc.DrawRoundedRectangle(&rr, &brush, *width, None);
                        }
                    }
                    DrawCmd::Icon {
                        rect,
                        icon_key,
                        fallback_letter,
                        radius,
                    } => {
                        if let Some(bmp) = self.icon_cache.get(icon_key) {
                            let dst = to_d2d_rect(*rect);
                            self.dc.DrawBitmap(
                                bmp,
                                Some(&dst),
                                1.0,
                                D2D1_INTERPOLATION_MODE_LINEAR,
                                None,
                                None,
                            );
                        } else if let Some((letter, bg)) = fallback_letter {
                            if let Ok(brush) = self.dc.CreateSolidColorBrush(&to_d2d_color(*bg), None) {
                                let rr = D2D1_ROUNDED_RECT {
                                    rect: to_d2d_rect(*rect),
                                    radiusX: (*radius).max(7.0),
                                    radiusY: (*radius).max(7.0),
                                };
                                self.dc.FillRoundedRectangle(&rr, &brush);
                            }
                            let style = TextStyle::new(
                                (rect.h * 0.48).clamp(10.0, 14.0),
                                700,
                                RgbaColor::rgb(255, 255, 255),
                            )
                            .centered();
                            self.draw_text(*rect, letter, style);
                        }
                    }
                    DrawCmd::Text { rect, text, style } => {
                        self.draw_text(*rect, text, *style);
                    }
                }
            }

            self.dc.EndDraw(None, None)?;
            self.swap_chain.Present(1, Default::default()).ok()?;
            Ok(())
        }
    }

    unsafe fn draw_glass_pill(
        &self,
        rect: Rect,
        radius: f32,
        appearance: GlassAppearance,
        canvas_w_pt: f32,
        canvas_h_pt: f32,
    ) {
        // SAFETY: Caller ensures this runs inside an active `dc.BeginDraw()` block.
        unsafe {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: radius,
                radiusY: radius,
            };

            // 1. Soft ambient drop shadow behind the glass island
            if appearance.shadow_alpha > 0.01 {
                for (expand, y_off, alpha_scale) in [(4.0f32, 3.0f32, 0.28f32), (1.8, 1.5, 0.45)] {
                    let sh_col = D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: (appearance.shadow_alpha * alpha_scale).clamp(0.0, 0.45),
                    };
                    if let Ok(brush) = self.dc.CreateSolidColorBrush(&sh_col, None) {
                        let sh_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: rect.x - expand,
                                top: rect.y - expand * 0.4 + y_off,
                                right: rect.x + rect.w + expand,
                                bottom: rect.y + rect.h + expand + y_off,
                            },
                            radiusX: radius + expand * 0.6,
                            radiusY: radius + expand * 0.6,
                        };
                        self.dc.FillRoundedRectangle(&sh_rr, &brush);
                    }
                }
            }

            // 2. Clipped GPU-blurred desktop backdrop inside the rounded glass silhouette
            if let (Some((bw, bh, bmp)), Ok(geom)) = (
                &self.backdrop_bitmap,
                self.d2d_factory.CreateRoundedRectangleGeometry(&rr),
            ) {
                let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: rr.rect,
                    geometricMask: ManuallyDrop::new(Some(geom.into())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                self.dc.PushLayer(&layer_params, None);
                ManuallyDrop::drop(&mut layer_params.geometricMask);
                ManuallyDrop::drop(&mut layer_params.opacityBrush);

                if let Some(ref fx) = self.blur_effect {
                    let sx = (canvas_w_pt / (*bw as f32).max(1.0)).max(0.01);
                    let sy = (canvas_h_pt / (*bh as f32).max(1.0)).max(0.01);
                    let sigma_src = (appearance.blur_sigma_pt / sx.max(sy)).clamp(1.2, 24.0);
                    let _ = fx.SetValue(
                        D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                        D2D1_PROPERTY_TYPE_FLOAT,
                        &sigma_src.to_le_bytes(),
                    );
                    fx.SetInput(0, bmp, true);

                    let mut prev = Matrix3x2::identity();
                    self.dc.GetTransform(&mut prev);
                    let scale_m = Matrix3x2 {
                        M11: sx,
                        M12: 0.0,
                        M21: 0.0,
                        M22: sy,
                        M31: 0.0,
                        M32: 0.0,
                    };
                    self.dc.SetTransform(&scale_m);
                    if let Ok(img) = fx.GetOutput() {
                        let img: ID2D1Image = img;
                        self.dc.DrawImage(
                            &img,
                            Some(&Vector2 { X: 0.0, Y: 0.0 }),
                            None,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            D2D1_COMPOSITE_MODE_SOURCE_OVER,
                        );
                    }
                    self.dc.SetTransform(&prev);
                } else {
                    let full_dst = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: canvas_w_pt,
                        bottom: canvas_h_pt,
                    };
                    self.dc.DrawBitmap(
                        bmp,
                        Some(&full_dst),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                }

                // 3. Architectural glass tint wash
                if let Ok(tint_brush) = self
                    .dc
                    .CreateSolidColorBrush(&to_d2d_color(appearance.tint), None)
                {
                    self.dc.FillRoundedRectangle(&rr, &tint_brush);
                }

                // 4. Subtle top specular Fresnel rim inside the clipped pill
                if appearance.specular_rim.a > 0
                    && let Ok(rim_brush) = self
                        .dc
                        .CreateSolidColorBrush(&to_d2d_color(appearance.specular_rim), None)
                {
                    let inset = (radius * 0.45).clamp(4.0, 14.0);
                    self.dc.DrawLine(
                        Vector2 {
                            X: rect.x + inset,
                            Y: rect.y + 0.75,
                        },
                        Vector2 {
                            X: rect.x + rect.w - inset,
                            Y: rect.y + 0.75,
                        },
                        &rim_brush,
                        1.0,
                        None,
                    );
                }

                self.dc.PopLayer();
            } else if let Ok(tint_brush) = self
                .dc
                .CreateSolidColorBrush(&to_d2d_color(appearance.tint), None)
            {
                self.dc.FillRoundedRectangle(&rr, &tint_brush);
            }

            // 5. Crisp outer hairline border
            if appearance.border_width > 0.0
                && appearance.border.a > 0
                && let Ok(border_brush) = self
                    .dc
                    .CreateSolidColorBrush(&to_d2d_color(appearance.border), None)
            {
                self.dc
                    .DrawRoundedRectangle(&rr, &border_brush, appearance.border_width, None);
            }
        }
    }

    fn draw_text(&mut self, rect: Rect, text: &str, style: TextStyle) {
        let Some(fmt) = self.get_or_create_text_format(style) else {
            return;
        };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: Drawing text inside an active `BeginDraw()` frame.
        unsafe {
            if let Ok(brush) = self
                .dc
                .CreateSolidColorBrush(&to_d2d_color(style.color), None)
            {
                let d2d_rect = to_d2d_rect(rect);
                self.dc.DrawText(
                    &utf16,
                    &fmt,
                    &d2d_rect,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }
}
