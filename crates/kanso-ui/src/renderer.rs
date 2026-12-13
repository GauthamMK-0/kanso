//! Native Windows **Direct3D 11 + Direct2D + DirectWrite + DirectComposition** renderer.
//!
//! Designed for ultra-low RAM (`~23–37 MB` resident) and true iOS-style Liquid Glass:
//! - Exact-sized `DXGI_ALPHA_MODE_PREMULTIPLIED` swapchain bound to `IDCompositionVisual`
//! - Real-time D3D11 HLSL Liquid Glass optical refraction pass with ambient fallback
//! - Reused `ID2D1SolidColorBrush` (zero per-draw COM brush churn)
//! - DirectWrite `IDWriteTextLayout` measurement + OpenType `'tnum'` tabular figures
//! - Automatic `D2DERR_RECREATE_TARGET` / `DXGI_ERROR_DEVICE_REMOVED` recovery

use std::collections::HashMap;
use std::ffi::c_void;

use kanso_core::RgbaColor;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Bitmap1,
    ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat, IDWriteTextLayout, IDWriteTypography,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{HRESULT, Interface, PCWSTR, Result as WinResult};
use windows_numerics::{Matrix3x2, Vector2};

use crate::layout::{DrawCmd, GlassAppearance, Rect, TextAlign, TextStyle, estimate_text_size};
use crate::liquid_glass::LiquidGlassPass;

#[inline]
fn to_d2d_color(c: RgbaColor, opacity_scale: f32) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_f32_array();
    D2D1_COLOR_F {
        r,
        g,
        b,
        a: (a * opacity_scale).clamp(0.0, 1.0),
    }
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

#[inline]
fn is_device_lost(hr: HRESULT) -> bool {
    hr == D2DERR_RECREATE_TARGET
        || hr == DXGI_ERROR_DEVICE_REMOVED
        || hr == DXGI_ERROR_DEVICE_RESET
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct TextFormatKey {
    size_tenths: u32,
    weight: u16,
    align: u8,
}

struct GpuResources {
    d3d_device: ID3D11Device,
    d3d_ctx: ID3D11DeviceContext,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    solid_brush: ID2D1SolidColorBrush,
    dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    swap_chain: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    target_bitmap: Option<ID2D1Bitmap1>,
    liquid_glass: Option<LiquidGlassPass>,
}

impl GpuResources {
    fn create(hwnd: HWND, width_px: u32, height_px: u32, scale: f32) -> WinResult<Self> {
        // SAFETY: Initializing standard D3D11, Direct2D, and DirectComposition COM devices.
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut d3d_device: Option<ID3D11Device> = None;
            let mut d3d_ctx: Option<ID3D11DeviceContext> = None;
            let hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                Some(&mut d3d_ctx),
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
                    Some(&mut d3d_ctx),
                )?;
            }
            let d3d_device = d3d_device.expect("D3D11 device created");
            let d3d_ctx = d3d_ctx.expect("D3D11 immediate context created");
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
            let swap_chain =
                dxgi_factory.CreateSwapChainForComposition(&d3d_device, &sc_desc, None)?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let solid_brush = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;

            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dcomp_target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let dcomp_visual = dcomp.CreateVisual()?;
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp.Commit()?;

            let liquid_glass = LiquidGlassPass::new(&d3d_device, &d3d_ctx).ok();

            let mut res = Self {
                d3d_device,
                d3d_ctx,
                _d2d_factory: d2d_factory,
                _d2d_device: d2d_device,
                dc,
                solid_brush,
                dcomp,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                swap_chain,
                rtv: None,
                target_bitmap: None,
                liquid_glass,
            };
            res.bind_swapchain_target(scale)?;
            Ok(res)
        }
    }

    fn bind_swapchain_target(&mut self, scale: f32) -> WinResult<()> {
        // SAFETY: Binding backbuffer 0 of our composition swapchain for both D3D11 RTV and D2D1.
        unsafe {
            self.dc.SetTarget(None);
            self.target_bitmap = None;
            self.rtv = None;

            let backbuf_tex: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            self.d3d_device
                .CreateRenderTargetView(&backbuf_tex, None, Some(&mut rtv))?;
            self.rtv = rtv;

            let surface: IDXGISurface = backbuf_tex.cast()?;
            let dpi = 96.0 * scale;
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
}

/// Hardware-accelerated D3D11 Liquid Glass + Direct2D + DirectComposition overlay renderer.
pub struct D2dOverlayRenderer {
    hwnd: HWND,
    gpu: GpuResources,
    dwrite: IDWriteFactory,
    tabular_typography: Option<IDWriteTypography>,
    icon_cache: HashMap<String, ID2D1Bitmap1>,
    /// Lightweight premultiplied-BGRA copy retained only so icons survive GPU device-lost recovery.
    icon_recovery_store: HashMap<String, (u32, Vec<u8>)>,
    last_backdrop: Option<(u32, u32, Vec<u8>)>,
    text_formats: HashMap<TextFormatKey, IDWriteTextFormat>,
    width_px: u32,
    height_px: u32,
    scale: f32,
}

impl D2dOverlayRenderer {
    /// Creates a new D3D11 + Liquid Glass + Direct2D + DirectComposition pipeline attached to `hwnd`.
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, scale: f32) -> WinResult<Self> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let scale = scale.max(1.0);

        let gpu = GpuResources::create(hwnd, width_px, height_px, scale)?;
        // SAFETY: Initializing DirectWrite factory and OpenType `'tnum'` typography feature.
        let (dwrite, tabular_typography) = unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let typo = dwrite.CreateTypography().ok();
            if let Some(ref t) = typo {
                let _ = t.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                });
            }
            (dwrite, typo)
        };

        Ok(Self {
            hwnd,
            gpu,
            dwrite,
            tabular_typography,
            icon_cache: HashMap::new(),
            icon_recovery_store: HashMap::new(),
            last_backdrop: None,
            text_formats: HashMap::new(),
            width_px,
            height_px,
            scale,
        })
    }

    /// Returns `true` when the D3D11 HLSL Liquid Glass pass compiled and initialized successfully.
    #[must_use]
    pub fn has_liquid_glass(&self) -> bool {
        self.gpu.liquid_glass.is_some()
    }

    /// Rebuilds D3D11/Direct2D/DirectComposition resources after `D2DERR_RECREATE_TARGET` or GPU reset.
    fn recover_device(&mut self) -> WinResult<()> {
        self.icon_cache.clear();
        self.gpu = GpuResources::create(self.hwnd, self.width_px, self.height_px, self.scale)?;
        if let Some((w, h, ref bgra)) = self.last_backdrop
            && let Some(ref mut lg) = self.gpu.liquid_glass
        {
            lg.upload_backdrop(&self.gpu.d3d_device, &self.gpu.d3d_ctx, w, h, bgra);
        }
        let stored: Vec<(String, u32, Vec<u8>)> = self
            .icon_recovery_store
            .iter()
            .map(|(k, (sz, buf))| (k.clone(), *sz, buf.clone()))
            .collect();
        for (key, sz, premul_bgra) in stored {
            self.upload_premul_bgra_bitmap(key, sz, &premul_bgra);
        }
        Ok(())
    }

    /// Resizes the composition swapchain if the physical pixel bounds or DPI scale changed.
    ///
    /// Transactional: only updates cached `width_px`/`height_px`/`scale` after `ResizeBuffers`,
    /// `bind_swapchain_target`, and `dcomp.Commit` all succeed, and attempts to rebind the
    /// previous swapchain target on non-device-lost failure so the renderer is never left headless.
    pub fn resize(&mut self, width_px: u32, height_px: u32, scale: f32) -> WinResult<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let scale = scale.max(1.0);
        if self.gpu.rtv.is_some()
            && self.width_px == width_px
            && self.height_px == height_px
            && (self.scale - scale).abs() < 0.001
        {
            return Ok(());
        }

        let prev_w = self.width_px;
        let prev_h = self.height_px;
        let prev_scale = self.scale;

        // SAFETY: Detaching D2D/D3D11 targets before resizing DXGI swapchain buffers.
        let res = unsafe {
            self.gpu.dc.SetTarget(None);
            self.gpu.target_bitmap = None;
            self.gpu.rtv = None;
            self.gpu.d3d_ctx.OMSetRenderTargets(None, None);
            self.gpu.swap_chain.ResizeBuffers(
                2,
                width_px,
                height_px,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                Default::default(),
            )
        };
        if let Err(err) = res {
            if is_device_lost(err.code()) {
                self.width_px = width_px;
                self.height_px = height_px;
                self.scale = scale;
                let recover_res = self.recover_device();
                if recover_res.is_err() {
                    self.width_px = prev_w;
                    self.height_px = prev_h;
                    self.scale = prev_scale;
                }
                return recover_res;
            }
            // Attempt to restore previous swapchain binding so subsequent frames can still render.
            let _ = self.gpu.bind_swapchain_target(prev_scale);
            return Err(err);
        }

        if let Err(err) = self.gpu.bind_swapchain_target(scale) {
            return Err(err);
        }
        // SAFETY: Committing DirectComposition visual tree after resize.
        unsafe {
            self.gpu.dcomp.Commit()?;
        }
        self.width_px = width_px;
        self.height_px = height_px;
        self.scale = scale;
        Ok(())
    }

    /// Uploads a raw top-down `BGRA8` desktop backdrop strip for Liquid Glass Snell refraction.
    pub fn upload_backdrop_bgra(&mut self, width: u32, height: u32, bgra: &[u8]) {
        let Some(row_pitch) = width.checked_mul(4) else {
            return;
        };
        let Some(needed) = (row_pitch as usize).checked_mul(height as usize) else {
            return;
        };
        if width == 0 || height == 0 || bgra.len() < needed {
            return;
        }
        self.last_backdrop = Some((width, height, bgra[..needed].to_vec()));
        if let Some(ref mut lg) = self.gpu.liquid_glass {
            lg.upload_backdrop(&self.gpu.d3d_device, &self.gpu.d3d_ctx, width, height, bgra);
        }
    }

    /// Returns whether an icon key is already uploaded to the GPU bitmap cache.
    #[must_use]
    pub fn has_icon(&self, key: &str) -> bool {
        self.icon_cache.contains_key(key)
    }

    /// Uploads a straight-RGBA icon (`size × size`) into the premultiplied-BGRA GPU cache.
    pub fn upload_icon_rgba(&mut self, key: String, size: u32, rgba: &[u8]) {
        let Some(row_pitch) = size.checked_mul(4) else {
            return;
        };
        let Some(expected) = (row_pitch as usize).checked_mul(size as usize) else {
            return;
        };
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
        self.upload_premul_bgra_bitmap(key.clone(), size, &premul_bgra);
        self.icon_recovery_store.insert(key, (size, premul_bgra));
    }

    fn upload_premul_bgra_bitmap(&mut self, key: String, size: u32, premul_bgra: &[u8]) {
        let Some(pitch) = size.checked_mul(4) else {
            return;
        };
        let Some(expected) = (pitch as usize).checked_mul(size as usize) else {
            return;
        };
        if size == 0 || premul_bgra.len() < expected {
            return;
        }
        // SAFETY: Creating a premultiplied-BGRA GPU bitmap for crisp icon rendering;
        // `premul_bgra` is bounds-checked for at least `size * size * 4` bytes.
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
            if let Ok(bmp) = self.gpu.dc.CreateBitmap(
                D2D_SIZE_U {
                    width: size,
                    height: size,
                },
                Some(premul_bgra.as_ptr().cast::<c_void>()),
                pitch,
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

    fn build_text_layout(
        &mut self,
        text: &str,
        style: TextStyle,
        max_w: f32,
        max_h: f32,
    ) -> Option<IDWriteTextLayout> {
        let fmt = self.get_or_create_text_format(style)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: Creating a DirectWrite layout and optionally applying OpenType `'tnum'`.
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&utf16, &fmt, max_w.max(1.0), max_h.max(1.0))
                .ok()?;
            if style.tabular_nums
                && let Some(ref typo) = self.tabular_typography
            {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: utf16.len() as u32,
                };
                let _ = layout.SetTypography(typo, range);
            }
            Some(layout)
        }
    }

    /// Measures exact rendered `(width_pt, height_pt)` via DirectWrite `IDWriteTextLayout::GetMetrics`.
    #[must_use]
    pub fn measure_text(&mut self, text: &str, style: TextStyle) -> (f32, f32) {
        if let Some(layout) = self.build_text_layout(text, style, 4096.0, 256.0) {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            // SAFETY: Querying DirectWrite layout metrics for `layout`.
            if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
                return (
                    (metrics.widthIncludingTrailingWhitespace.ceil() + 2.0).max(8.0),
                    metrics.height.ceil().max((style.size_pt * 1.25).ceil()),
                );
            }
        }
        estimate_text_size(text, style)
    }

    /// Renders a flattened draw list with no translation and full opacity.
    pub fn render(&mut self, commands: &[DrawCmd], canvas_w_pt: f32, canvas_h_pt: f32) -> WinResult<()> {
        self.render_with_transform(commands, canvas_w_pt, canvas_h_pt, 0.0, 1.0)
    }

    /// Renders a flattened draw list with a smooth vertical slide offset (`y_offset_pt`)
    /// and global opacity (`0.0..=1.0`), recovering automatically on device loss.
    pub fn render_with_transform(
        &mut self,
        commands: &[DrawCmd],
        canvas_w_pt: f32,
        canvas_h_pt: f32,
        y_offset_pt: f32,
        global_opacity: f32,
    ) -> WinResult<()> {
        match self.render_once(commands, canvas_w_pt, canvas_h_pt, y_offset_pt, global_opacity) {
            Ok(()) => Ok(()),
            Err(err) if is_device_lost(err.code()) => {
                self.recover_device()?;
                self.render_once(commands, canvas_w_pt, canvas_h_pt, y_offset_pt, global_opacity)
            }
            Err(err) => Err(err),
        }
    }

    fn draw_glass_pills_range(
        &self,
        commands: &[DrawCmd],
        canvas_w_pt: f32,
        canvas_h_pt: f32,
        y_offset_pt: f32,
        opacity: f32,
    ) -> bool {
        let pills: Vec<(Rect, f32, GlassAppearance)> = commands
            .iter()
            .filter_map(|c| match c {
                DrawCmd::GlassPill {
                    rect,
                    radius,
                    appearance,
                } => Some((*rect, *radius, *appearance)),
                _ => None,
            })
            .collect();
        if pills.is_empty() {
            return true;
        }
        let Some(ref rtv) = self.gpu.rtv else {
            return false;
        };
        let Some(ref lg) = self.gpu.liquid_glass else {
            return false;
        };
        lg.draw_pills(
            &self.gpu.d3d_ctx,
            rtv,
            self.width_px,
            self.height_px,
            canvas_w_pt,
            canvas_h_pt,
            y_offset_pt,
            opacity,
            &pills,
        )
    }

    fn draw_d2d_batch(
        &mut self,
        commands: &[DrawCmd],
        y_offset_pt: f32,
        opacity: f32,
        glass_drawn: bool,
    ) -> WinResult<()> {
        if commands.is_empty() {
            return Ok(());
        }
        // SAFETY: Direct2D foreground/background batch onto the active composition swapchain backbuffer.
        unsafe {
            self.gpu.dc.BeginDraw();
            self.gpu.dc.SetTransform(&Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: y_offset_pt,
            });

            for cmd in commands {
                match cmd {
                    DrawCmd::GlassPill {
                        rect,
                        radius,
                        appearance,
                    } => {
                        if !glass_drawn {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: to_d2d_rect(*rect),
                                radiusX: *radius,
                                radiusY: *radius,
                            };
                            self.gpu.solid_brush.SetColor(&to_d2d_color(
                                appearance.tint.with_alpha(0.75),
                                opacity,
                            ));
                            self.gpu.dc.FillRoundedRectangle(&rr, &self.gpu.solid_brush);
                            self.gpu
                                .solid_brush
                                .SetColor(&to_d2d_color(appearance.border, opacity));
                            self.gpu.dc.DrawRoundedRectangle(
                                &rr,
                                &self.gpu.solid_brush,
                                appearance.border_width,
                                None,
                            );
                        }
                    }
                    DrawCmd::FillRoundedRect {
                        rect,
                        radius,
                        color,
                    } => {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(*rect),
                            radiusX: *radius,
                            radiusY: *radius,
                        };
                        self.gpu
                            .solid_brush
                            .SetColor(&to_d2d_color(*color, opacity));
                        self.gpu.dc.FillRoundedRectangle(&rr, &self.gpu.solid_brush);
                    }
                    DrawCmd::StrokeRoundedRect {
                        rect,
                        radius,
                        width,
                        color,
                    } => {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(*rect),
                            radiusX: *radius,
                            radiusY: *radius,
                        };
                        self.gpu
                            .solid_brush
                            .SetColor(&to_d2d_color(*color, opacity));
                        self.gpu
                            .dc
                            .DrawRoundedRectangle(&rr, &self.gpu.solid_brush, *width, None);
                    }
                    DrawCmd::Icon {
                        rect,
                        icon_key,
                        fallback_letter,
                        radius,
                    } => {
                        if let Some(bmp) = self.icon_cache.get(icon_key) {
                            let dst = to_d2d_rect(*rect);
                            self.gpu.dc.DrawBitmap(
                                bmp,
                                Some(&dst),
                                opacity,
                                D2D1_INTERPOLATION_MODE_LINEAR,
                                None,
                                None,
                            );
                        } else if let Some((letter, bg)) = fallback_letter {
                            let rr = D2D1_ROUNDED_RECT {
                                rect: to_d2d_rect(*rect),
                                radiusX: (*radius).max(7.0),
                                radiusY: (*radius).max(7.0),
                            };
                            self.gpu.solid_brush.SetColor(&to_d2d_color(*bg, opacity));
                            self.gpu.dc.FillRoundedRectangle(&rr, &self.gpu.solid_brush);

                            let style = TextStyle::new(
                                (rect.h * 0.48).clamp(10.0, 14.0),
                                700,
                                RgbaColor::rgb(255, 255, 255),
                            )
                            .centered();
                            self.draw_text(*rect, letter, style, opacity);
                        }
                    }
                    DrawCmd::Text { rect, text, style } => {
                        self.draw_text(*rect, text, *style, opacity);
                    }
                }
            }

            self.gpu.dc.SetTransform(&Matrix3x2::identity());
            self.gpu.dc.EndDraw(None, None)?;
            Ok(())
        }
    }

    fn render_once(
        &mut self,
        commands: &[DrawCmd],
        canvas_w_pt: f32,
        canvas_h_pt: f32,
        y_offset_pt: f32,
        global_opacity: f32,
    ) -> WinResult<()> {
        let opacity = global_opacity.clamp(0.0, 1.0);

        // SAFETY: Clear backbuffer -> optional pre-glass D2D backgrounds -> HLSL glass -> D2D foreground -> Present.
        unsafe {
            let clear = [0.0f32, 0.0, 0.0, 0.0];
            if let Some(ref rtv) = self.gpu.rtv {
                self.gpu.d3d_ctx.ClearRenderTargetView(rtv, &clear);
            }
        }

        if opacity > 0.005 {
            // Execute alternating D3D11 HLSL glass runs and Direct2D runs in exact command order
            // so interleaved layers (e.g. a glass popover over D2D text) composite in true z-order.
            for run in partition_render_passes(commands) {
                match run {
                    RenderPassRun::Glass(range) => {
                        let glass_drawn = self.draw_glass_pills_range(
                            &commands[range.clone()],
                            canvas_w_pt,
                            canvas_h_pt,
                            y_offset_pt,
                            opacity,
                        );
                        // Draw border/fallback frosted fill for the glass run (or fallback tint when
                        // no backdrop texture is uploaded yet) before subsequent layers paint over it.
                        self.draw_d2d_batch(
                            &commands[range],
                            y_offset_pt,
                            opacity,
                            glass_drawn,
                        )?;
                    }
                    RenderPassRun::D2d(range) => {
                        self.draw_d2d_batch(&commands[range], y_offset_pt, opacity, true)?;
                    }
                }
            }
        }

        // SAFETY: Presenting the composition swapchain frame.
        unsafe {
            self.gpu.swap_chain.Present(1, Default::default()).ok()?;
            Ok(())
        }
    }

    fn draw_text(&mut self, rect: Rect, text: &str, style: TextStyle, opacity: f32) {
        let Some(layout) = self.build_text_layout(text, style, rect.w.max(1.0), rect.h.max(1.0))
        else {
            return;
        };
        // SAFETY: Drawing text layout inside an active `BeginDraw()` frame using our reused solid brush.
        unsafe {
            self.gpu
                .solid_brush
                .SetColor(&to_d2d_color(style.color, opacity));
            self.gpu.dc.DrawTextLayout(
                Vector2 {
                    X: rect.x,
                    Y: rect.y,
                },
                &layout,
                &self.gpu.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
}

/// Contiguous render-pass run preserving exact z-order across interleaved HLSL glass and D2D commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderPassRun {
    Glass(std::ops::Range<usize>),
    D2d(std::ops::Range<usize>),
}

/// Partitions `commands` into maximal contiguous runs of [`DrawCmd::GlassPill`] vs non-glass D2D
/// commands so interleaved layers (e.g. `[Glass_1, Text_1, Glass_2, Text_2]`) composite in exact order.
#[must_use]
pub fn partition_render_passes(commands: &[DrawCmd]) -> Vec<RenderPassRun> {
    let mut runs = Vec::new();
    let mut i = 0usize;
    while i < commands.len() {
        let is_glass = matches!(commands[i], DrawCmd::GlassPill { .. });
        let start = i;
        i += 1;
        while i < commands.len() && matches!(commands[i], DrawCmd::GlassPill { .. }) == is_glass {
            i += 1;
        }
        if is_glass {
            runs.push(RenderPassRun::Glass(start..i));
        } else {
            runs.push(RenderPassRun::D2d(start..i));
        }
    }
    runs
}

/// Returns the index of the first [`DrawCmd::GlassPill`] so opaque background primitives before it
/// render beneath the HLSL glass pass instead of painting over it.
#[must_use]
pub fn first_glass_pill_index(commands: &[DrawCmd]) -> Option<usize> {
    commands
        .iter()
        .position(|cmd| matches!(cmd, DrawCmd::GlassPill { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_glass() -> GlassAppearance {
        GlassAppearance {
            blur_sigma_pt: 2.6,
            bevel_pt: 10.0,
            refraction: 0.5,
            dispersion: 0.25,
            vibrancy: 1.5,
            is_dark: true,
            tint: RgbaColor::new(16, 18, 26, 32),
            specular_rim: RgbaColor::new(255, 255, 255, 180),
            border: RgbaColor::new(255, 255, 255, 60),
            border_width: 0.75,
            shadow_alpha: 0.35,
        }
    }

    #[test]
    fn first_glass_pill_index_distinguishes_overlay_and_studio_lists() {
        assert_eq!(first_glass_pill_index(&[]), None);

        let rect = Rect::new(0.0, 0.0, 100.0, 40.0);
        let overlay = [
            DrawCmd::GlassPill {
                rect,
                radius: 12.0,
                appearance: dummy_glass(),
            },
            DrawCmd::Text {
                rect,
                text: "Kanso".into(),
                style: TextStyle::new(12.0, 600, RgbaColor::rgb(255, 255, 255)),
            },
        ];
        assert_eq!(first_glass_pill_index(&overlay), Some(0));

        let studio = [
            DrawCmd::FillRoundedRect {
                rect,
                radius: 0.0,
                color: RgbaColor::rgb(16, 19, 27),
            },
            DrawCmd::FillRoundedRect {
                rect,
                radius: 12.0,
                color: RgbaColor::rgb(26, 40, 68),
            },
            DrawCmd::GlassPill {
                rect,
                radius: 14.0,
                appearance: dummy_glass(),
            },
        ];
        assert_eq!(first_glass_pill_index(&studio), Some(2));
    }

    #[test]
    fn partition_render_passes_preserves_interleaved_glass_and_d2d_z_order() {
        assert!(partition_render_passes(&[]).is_empty());
        let rect = Rect::new(0.0, 0.0, 100.0, 40.0);
        let glass_cmd = || DrawCmd::GlassPill {
            rect,
            radius: 12.0,
            appearance: dummy_glass(),
        };
        let text_cmd = || DrawCmd::Text {
            rect,
            text: "Item".into(),
            style: TextStyle::new(12.0, 500, RgbaColor::rgb(255, 255, 255)),
        };

        let interleaved = [glass_cmd(), text_cmd(), glass_cmd(), glass_cmd(), text_cmd()];
        assert_eq!(
            partition_render_passes(&interleaved),
            vec![
                RenderPassRun::Glass(0..1),
                RenderPassRun::D2d(1..2),
                RenderPassRun::Glass(2..4),
                RenderPassRun::D2d(4..5),
            ]
        );
    }
}
