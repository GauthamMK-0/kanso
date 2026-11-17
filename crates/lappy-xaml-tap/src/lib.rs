//! In-process XAML Diagnostics payload (`lappy_xaml_tap.dll`) loaded into `explorer.exe`
//! (Windows 11 Taskbar) and `StartMenuExperienceHost.exe` / `SearchHost.exe` (Windows 11 Start Menu)
//! via Microsoft's `InitializeXamlDiagnosticsEx` API (`Windows.UI.Xaml.dll`).
//!
//! Directly manipulates the live XAML visual tree (`Rectangle#BackgroundFill`,
//! `Rectangle#BackgroundStroke`, `Border#AcrylicBorder`, `Border#AcrylicOverlay`,
//! `Border#AppBorder`) to apply real Liquid Glass, Acrylic, Blur, Clear, and Rounded Dock styles
//! to the native Windows 11 Taskbar and Start Menu without any fake overlay windows.

/// Shared configuration file path readable by both `explorer.exe` and AppContainer `StartMenuExperienceHost.exe`.
pub const SHARED_XAML_CFG_PATH: &str = r"C:\Users\Public\LappyTools\lappy_xaml.cfg";

/// `{8F4E7B21-5C9A-4D83-9E41-2A6B8C1D3F55}` — CLSID of our XAML Diagnostics TAP class.
pub const CLSID_LAPPY_XAML_TAP_BYTES: (u32, u16, u16, [u8; 8]) = (
    0x8F4E_7B21,
    0x5C9A,
    0x4D83,
    [0x9E, 0x41, 0x2A, 0x6B, 0x8C, 0x1D, 0x3F, 0x55],
);

/// Parsed live XAML configuration shared between `lappy-win32` and `lappy_xaml_tap.dll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedXamlConfig {
    pub seq: u64,
    /// `0` = Native, `1` = Clear, `2` = Blur, `3` = Acrylic, `4` = LiquidGlass, `5` = Solid
    pub mode: u32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    pub hl_r: u8,
    pub hl_g: u8,
    pub hl_b: u8,
    /// `0..=100` frost percentage
    pub frost_pct: u32,
    pub corner_radius_pt: u32,
    pub margin_pt: u32,
    pub show_border: bool,
    pub style_start_menu: bool,
}

impl Default for SharedXamlConfig {
    fn default() -> Self {
        Self {
            seq: 1,
            mode: 4, // LiquidGlass
            r: 10,
            g: 38,
            b: 54,
            a: 90,
            hl_r: 6,
            hl_g: 182,
            hl_b: 212,
            frost_pct: 68,
            corner_radius_pt: 16,
            margin_pt: 6,
            show_border: true,
            style_start_menu: true,
        }
    }
}

impl SharedXamlConfig {
    /// Serializes to a compact key=value text format.
    #[must_use]
    pub fn serialize(&self) -> String {
        format!(
            "seq={}\nmode={}\nr={}\ng={}\nb={}\na={}\nhl_r={}\nhl_g={}\nhl_b={}\nfrost={}\nradius={}\nmargin={}\nborder={}\nstart={}\n",
            self.seq,
            self.mode,
            self.r,
            self.g,
            self.b,
            self.a,
            self.hl_r,
            self.hl_g,
            self.hl_b,
            self.frost_pct,
            self.corner_radius_pt,
            self.margin_pt,
            u8::from(self.show_border),
            u8::from(self.style_start_menu),
        )
    }

    /// Parses from key=value text.
    #[must_use]
    pub fn parse(src: &str) -> Self {
        let mut cfg = Self::default();
        for line in src.lines() {
            let Some((k, v)) = line.trim().split_once('=') else {
                continue;
            };
            match k {
                "seq" => cfg.seq = v.parse().unwrap_or(cfg.seq),
                "mode" => cfg.mode = v.parse().unwrap_or(cfg.mode),
                "r" => cfg.r = v.parse().unwrap_or(cfg.r),
                "g" => cfg.g = v.parse().unwrap_or(cfg.g),
                "b" => cfg.b = v.parse().unwrap_or(cfg.b),
                "a" => cfg.a = v.parse().unwrap_or(cfg.a),
                "hl_r" => cfg.hl_r = v.parse().unwrap_or(cfg.hl_r),
                "hl_g" => cfg.hl_g = v.parse().unwrap_or(cfg.hl_g),
                "hl_b" => cfg.hl_b = v.parse().unwrap_or(cfg.hl_b),
                "frost" => cfg.frost_pct = v.parse().unwrap_or(cfg.frost_pct),
                "radius" => cfg.corner_radius_pt = v.parse().unwrap_or(cfg.corner_radius_pt),
                "margin" => cfg.margin_pt = v.parse().unwrap_or(cfg.margin_pt),
                "border" => cfg.show_border = v != "0",
                "start" => cfg.style_start_menu = v != "0",
                _ => {}
            }
        }
        cfg
    }
}

#[cfg(target_os = "windows")]
mod win_tap {
    use super::*;
    use std::ffi::c_void;
    use std::fs;
    use std::ptr::null_mut;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

    use windows_sys::Win32::Foundation::{
        BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_NOINTERFACE, E_POINTER,
        S_FALSE, S_OK, SysAllocString, SysFreeString, SysStringLen,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
    use windows_sys::core::GUID;

    type HResult = i32;
    type InstanceHandle = u64;
    type Bstr = *const u16;

    const IID_IUNKNOWN: GUID = GUID {
        data1: 0x0000_0000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const IID_ICLASSFACTORY: GUID = GUID {
        data1: 0x0000_0001,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const IID_IOBJECT_WITH_SITE: GUID = GUID {
        data1: 0xFC48_01A3,
        data2: 0x2BA9,
        data3: 0x11CF,
        data4: [0xA2, 0x29, 0x00, 0xAA, 0x00, 0x3D, 0x73, 0x52],
    };

    const IID_IVISUAL_TREE_SERVICE_CALLBACK: GUID = GUID {
        data1: 0xAA7A_8931,
        data2: 0x80E4,
        data3: 0x4FEC,
        data4: [0x8F, 0x3B, 0x55, 0x3F, 0x87, 0xB4, 0x96, 0x6E],
    };

    const IID_IVISUAL_TREE_SERVICE_CALLBACK2: GUID = GUID {
        data1: 0xBAD9_EB88,
        data2: 0xAE77,
        data3: 0x4397,
        data4: [0xB9, 0x48, 0x5F, 0xA2, 0xDB, 0x0A, 0x19, 0xEA],
    };

    const IID_IVISUAL_TREE_SERVICE2: GUID = GUID {
        data1: 0x130F_5136,
        data2: 0xEC43,
        data3: 0x4F61,
        data4: [0x89, 0xC7, 0x98, 0x01, 0xA3, 0x6D, 0x2E, 0x95],
    };

    const CLSID_LAPPY_XAML_TAP: GUID = GUID {
        data1: CLSID_LAPPY_XAML_TAP_BYTES.0,
        data2: CLSID_LAPPY_XAML_TAP_BYTES.1,
        data3: CLSID_LAPPY_XAML_TAP_BYTES.2,
        data4: CLSID_LAPPY_XAML_TAP_BYTES.3,
    };

    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SourceInfo {
        pub file_name: Bstr,
        pub line_number: u32,
        pub column_number: u32,
        pub char_position: u32,
        pub hash: Bstr,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ParentChildRelation {
        pub parent: InstanceHandle,
        pub child: InstanceHandle,
        pub child_index: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct VisualElement {
        pub handle: InstanceHandle,
        pub src_info: SourceInfo,
        pub element_type: Bstr,
        pub name: Bstr,
        pub num_children: u32,
    }

    #[repr(C)]
    pub struct IUnknownRaw {
        pub lp_vtbl: *const IUnknownVtbl,
    }

    #[repr(C)]
    pub struct IUnknownVtbl {
        pub query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HResult,
        pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        pub release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    pub struct IVisualTreeService2Raw {
        pub lp_vtbl: *const IVisualTreeService2Vtbl,
    }

    #[repr(C)]
    pub struct IVisualTreeService2Vtbl {
        pub query_interface: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            *const GUID,
            *mut *mut c_void,
        ) -> HResult,
        pub add_ref: unsafe extern "system" fn(*mut IVisualTreeService2Raw) -> u32,
        pub release: unsafe extern "system" fn(*mut IVisualTreeService2Raw) -> u32,
        pub advise_visual_tree_change:
            unsafe extern "system" fn(*mut IVisualTreeService2Raw, *mut c_void) -> HResult,
        pub unadvise_visual_tree_change:
            unsafe extern "system" fn(*mut IVisualTreeService2Raw, *mut c_void) -> HResult,
        pub get_enums: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            *mut u32,
            *mut *mut c_void,
        ) -> HResult,
        pub create_instance: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            Bstr,
            Bstr,
            *mut InstanceHandle,
        ) -> HResult,
        pub get_property_values_chain: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            *mut u32,
            *mut *mut c_void,
            *mut u32,
            *mut *mut c_void,
        ) -> HResult,
        pub set_property: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            InstanceHandle,
            u32,
        ) -> HResult,
        pub clear_property:
            unsafe extern "system" fn(*mut IVisualTreeService2Raw, InstanceHandle, u32) -> HResult,
        pub get_collection_count: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            *mut u32,
        ) -> HResult,
        pub get_collection_elements: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            u32,
            *mut u32,
            *mut *mut c_void,
        ) -> HResult,
        pub add_child: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            InstanceHandle,
            u32,
        ) -> HResult,
        pub remove_child:
            unsafe extern "system" fn(*mut IVisualTreeService2Raw, InstanceHandle, u32) -> HResult,
        pub clear_children:
            unsafe extern "system" fn(*mut IVisualTreeService2Raw, InstanceHandle) -> HResult,
        pub get_property_index: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            *const u16,
            *mut u32,
        ) -> HResult,
        pub get_property: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            u32,
            *mut InstanceHandle,
        ) -> HResult,
        pub replace_resource: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            InstanceHandle,
            InstanceHandle,
        ) -> HResult,
        pub render_target_bitmap: unsafe extern "system" fn(
            *mut IVisualTreeService2Raw,
            InstanceHandle,
            i32,
            u32,
            u32,
            *mut *mut c_void,
        ) -> HResult,
    }

    #[derive(Default)]
    struct TrackedElements {
        taskbar_bg_fills: Vec<InstanceHandle>,
        taskbar_bg_strokes: Vec<InstanceHandle>,
        start_acrylic_borders: Vec<InstanceHandle>,
        start_overlays: Vec<InstanceHandle>,
        start_containers: Vec<InstanceHandle>,
    }

    static TRACKED: Mutex<TrackedElements> = Mutex::new(TrackedElements {
        taskbar_bg_fills: Vec::new(),
        taskbar_bg_strokes: Vec::new(),
        start_acrylic_borders: Vec::new(),
        start_overlays: Vec::new(),
        start_containers: Vec::new(),
    });

    static ACTIVE_VTS: AtomicU64 = AtomicU64::new(0);
    static LAST_APPLIED_SEQ: AtomicU64 = AtomicU64::new(0);

    fn encode_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn bstr_to_string(bstr: Bstr) -> String {
        if bstr.is_null() {
            return String::new();
        }
        // SAFETY: `bstr` is a valid BSTR allocated by COM.
        let len = unsafe { SysStringLen(bstr) } as usize;
        if len == 0 {
            return String::new();
        }
        // SAFETY: `bstr` points to `len` UTF-16 code units.
        let slice = unsafe { std::slice::from_raw_parts(bstr, len) };
        String::from_utf16_lossy(slice)
    }

    unsafe fn create_xaml_instance(
        vts: *mut IVisualTreeService2Raw,
        type_name: &str,
        value: Option<&str>,
    ) -> Option<InstanceHandle> {
        let type_w = encode_wide(type_name);
        // SAFETY: `type_w` is null-terminated UTF-16.
        let bstr_type = unsafe { SysAllocString(type_w.as_ptr()) };
        let bstr_val = match value {
            Some(v) => {
                let vw = encode_wide(v);
                // SAFETY: `vw` is null-terminated UTF-16.
                unsafe { SysAllocString(vw.as_ptr()) }
            }
            None => std::ptr::null(),
        };
        let mut handle: InstanceHandle = 0;
        // SAFETY: Calling COM vtable method `CreateInstance`.
        let hr =
            unsafe { ((*(*vts).lp_vtbl).create_instance)(vts, bstr_type, bstr_val, &raw mut handle) };
        unsafe {
            SysFreeString(bstr_type);
            if !bstr_val.is_null() {
                SysFreeString(bstr_val);
            }
        }
        if hr >= 0 && handle != 0 {
            Some(handle)
        } else {
            None
        }
    }

    unsafe fn set_xaml_property_handle(
        vts: *mut IVisualTreeService2Raw,
        target: InstanceHandle,
        prop_name: &str,
        val_handle: InstanceHandle,
    ) -> bool {
        let prop_w = encode_wide(prop_name);
        let mut prop_idx: u32 = 0;
        // SAFETY: Calling `GetPropertyIndex` and `SetProperty` on valid `vts`.
        unsafe {
            if ((*(*vts).lp_vtbl).get_property_index)(
                vts,
                target,
                prop_w.as_ptr(),
                &raw mut prop_idx,
            ) < 0
            {
                return false;
            }
            ((*(*vts).lp_vtbl).set_property)(vts, target, val_handle, prop_idx) >= 0
        }
    }

    unsafe fn set_xaml_property(
        vts: *mut IVisualTreeService2Raw,
        target: InstanceHandle,
        prop_name: &str,
        type_name: &str,
        val_str: &str,
    ) -> bool {
        let Some(val_handle) = (unsafe { create_xaml_instance(vts, type_name, Some(val_str)) })
        else {
            return false;
        };
        unsafe { set_xaml_property_handle(vts, target, prop_name, val_handle) }
    }

    unsafe fn clear_xaml_property(
        vts: *mut IVisualTreeService2Raw,
        target: InstanceHandle,
        prop_name: &str,
    ) {
        let prop_w = encode_wide(prop_name);
        let mut prop_idx: u32 = 0;
        // SAFETY: Calling `GetPropertyIndex` and `ClearProperty` on valid `vts`.
        unsafe {
            if ((*(*vts).lp_vtbl).get_property_index)(
                vts,
                target,
                prop_w.as_ptr(),
                &raw mut prop_idx,
            ) >= 0
            {
                let _ = ((*(*vts).lp_vtbl).clear_property)(vts, target, prop_idx);
            }
        }
    }

    unsafe fn get_xaml_property_handle(
        vts: *mut IVisualTreeService2Raw,
        target: InstanceHandle,
        prop_name: &str,
    ) -> Option<InstanceHandle> {
        let prop_w = encode_wide(prop_name);
        let mut prop_idx: u32 = 0;
        let mut handle: InstanceHandle = 0;
        // SAFETY: Calling `GetPropertyIndex` and `GetProperty` on valid `vts`.
        unsafe {
            if ((*(*vts).lp_vtbl).get_property_index)(
                vts,
                target,
                prop_w.as_ptr(),
                &raw mut prop_idx,
            ) < 0
            {
                return None;
            }
            if ((*(*vts).lp_vtbl).get_property)(vts, target, prop_idx, &raw mut handle) >= 0
                && handle != 0
            {
                Some(handle)
            } else {
                None
            }
        }
    }

    unsafe fn create_solid_color_brush(
        vts: *mut IVisualTreeService2Raw,
        hex_color: &str,
    ) -> Option<InstanceHandle> {
        // In UWP/WinUI XAML Diagnostics, `SolidColorBrush` is a DependencyObject created with `None`,
        // and its `Color` property is set using a `Windows.UI.Color` value instance.
        unsafe {
            if let Some(brush) =
                create_xaml_instance(vts, "Windows.UI.Xaml.Media.SolidColorBrush", None)
            {
                if set_xaml_property(vts, brush, "Color", "Windows.UI.Color", hex_color) {
                    return Some(brush);
                }
            }
            create_xaml_instance(
                vts,
                "Windows.UI.Xaml.Media.SolidColorBrush",
                Some(hex_color),
            )
        }
    }

    unsafe fn set_xaml_brush_property(
        vts: *mut IVisualTreeService2Raw,
        target: InstanceHandle,
        prop_name: &str,
        hex_color: &str,
    ) -> bool {
        unsafe {
            let Some(brush) = create_solid_color_brush(vts, hex_color) else {
                return false;
            };
            set_xaml_property_handle(vts, target, prop_name, brush)
        }
    }

    unsafe fn configure_acrylic_brush_handle(
        vts: *mut IVisualTreeService2Raw,
        brush: InstanceHandle,
        cfg: &SharedXamlConfig,
    ) -> bool {
        let color_hex = format!("#FF{:02X}{:02X}{:02X}", cfg.r, cfg.g, cfg.b);
        let tint_opacity = (f32::from(cfg.a) / 255.0 * 0.45).clamp(0.04, 0.72);
        let lum_opacity = (cfg.frost_pct as f32 / 100.0 * 0.36).clamp(0.04, 0.52);

        unsafe {
            let ok_tint =
                set_xaml_property(vts, brush, "TintColor", "Windows.UI.Color", &color_hex);
            let _ = set_xaml_property(vts, brush, "FallbackColor", "Windows.UI.Color", &color_hex);
            let _ = set_xaml_property(
                vts,
                brush,
                "TintOpacity",
                "Double",
                &format!("{tint_opacity:.3}"),
            );
            let _ = set_xaml_property(
                vts,
                brush,
                "TintLuminosityOpacity",
                "Double",
                &format!("{lum_opacity:.3}"),
            );
            ok_tint
        }
    }

    unsafe fn create_liquid_acrylic_brush(
        vts: *mut IVisualTreeService2Raw,
        cfg: &SharedXamlConfig,
    ) -> Option<InstanceHandle> {
        let brush = unsafe {
            create_xaml_instance(vts, "Windows.UI.Xaml.Media.AcrylicBrush", None)?
        };
        unsafe {
            if configure_acrylic_brush_handle(vts, brush, cfg) {
                Some(brush)
            } else {
                None
            }
        }
    }

    unsafe fn apply_config_to_tracked(vts: *mut IVisualTreeService2Raw, cfg: &SharedXamlConfig) {
        if vts.is_null() {
            return;
        }
        let Ok(tracked) = TRACKED.lock() else {
            return;
        };

        // 1. Style Windows 11 Taskbar strokes (`Rectangle#BackgroundStroke`)
        for &stroke_h in &tracked.taskbar_bg_strokes {
            unsafe {
                if cfg.mode == 0 {
                    clear_xaml_property(vts, stroke_h, "Opacity");
                } else {
                    let _ = set_xaml_property(vts, stroke_h, "Opacity", "Double", "0.0");
                }
            }
        }

        // 2. Style Windows 11 Taskbar background (`Rectangle#BackgroundFill`)
        // Note: `Shell_TrayWnd` has hardware DWM Blur/Acrylic applied via `SetWindowCompositionAttribute`.
        // By giving `Rectangle#BackgroundFill` a translucent `SolidColorBrush` Fill + rounded `RadiusX`/`RadiusY`
        // + specular Fresnel `Stroke`, the DWM glass blur shines directly through the native taskbar!
        for &fill_h in &tracked.taskbar_bg_fills {
            unsafe {
                if cfg.mode == 0 {
                    // Restore stock Windows 11 Taskbar
                    clear_xaml_property(vts, fill_h, "Fill");
                    clear_xaml_property(vts, fill_h, "Opacity");
                    clear_xaml_property(vts, fill_h, "RadiusX");
                    clear_xaml_property(vts, fill_h, "RadiusY");
                    clear_xaml_property(vts, fill_h, "Stroke");
                    clear_xaml_property(vts, fill_h, "StrokeThickness");
                    clear_xaml_property(vts, fill_h, "Margin");
                    continue;
                }

                if cfg.mode == 1 {
                    // Crystal Clear
                    let _ = set_xaml_property(vts, fill_h, "Opacity", "Double", "0.0");
                    continue;
                }

                let _ = set_xaml_property(vts, fill_h, "Opacity", "Double", "1.0");
                let r_str = format!("{}", cfg.corner_radius_pt);
                let _ = set_xaml_property(vts, fill_h, "RadiusX", "Double", &r_str);
                let _ = set_xaml_property(vts, fill_h, "RadiusY", "Double", &r_str);

                if cfg.margin_pt > 0 {
                    let m = cfg.margin_pt;
                    let margin_str = format!("{m},3,{m},3");
                    let _ = set_xaml_property(
                        vts,
                        fill_h,
                        "Margin",
                        "Windows.UI.Xaml.Thickness",
                        &margin_str,
                    );
                } else {
                    clear_xaml_property(vts, fill_h, "Margin");
                }

                if cfg.show_border {
                    let rim_hex = if cfg.mode == 4 {
                        // Specular Liquid Glass Fresnel rim
                        format!("#C8{:02X}{:02X}{:02X}", cfg.hl_r, cfg.hl_g, cfg.hl_b)
                    } else {
                        format!("#88{:02X}{:02X}{:02X}", cfg.hl_r, cfg.hl_g, cfg.hl_b)
                    };
                    let _ = set_xaml_brush_property(vts, fill_h, "Stroke", &rim_hex);
                    let _ = set_xaml_property(vts, fill_h, "StrokeThickness", "Double", "1.5");
                } else {
                    let _ = set_xaml_property(vts, fill_h, "StrokeThickness", "Double", "0.0");
                }

                let fill_hex = if cfg.mode == 5 {
                    // Solid Opaque
                    format!("#FF{:02X}{:02X}{:02X}", cfg.r, cfg.g, cfg.b)
                } else if cfg.mode == 4 {
                    // Liquid Glass: subtle optical tint so Shell_TrayWnd's DWM blur/refraction shines through
                    let glass_alpha = (cfg.a / 2).clamp(28, 120);
                    format!("#{:02X}{:02X}{:02X}{:02X}", glass_alpha, cfg.r, cfg.g, cfg.b)
                } else {
                    // Blur / Acrylic
                    let alpha = (cfg.a / 2).clamp(24, 150);
                    format!("#{:02X}{:02X}{:02X}{:02X}", alpha, cfg.r, cfg.g, cfg.b)
                };
                let _ = set_xaml_brush_property(vts, fill_h, "Fill", &fill_hex);
            }
        }

        // 3. Style Windows 11 Start Menu overlays (`Border#AcrylicOverlay`)
        for &ov_h in &tracked.start_overlays {
            unsafe {
                if cfg.mode == 0 || !cfg.style_start_menu {
                    clear_xaml_property(vts, ov_h, "Opacity");
                } else {
                    let _ = set_xaml_property(vts, ov_h, "Opacity", "Double", "0.0");
                }
            }
        }

        // 4. Style Windows 11 Start Menu inner containers (`Grid#PageRoot`, `Grid#MainMenu`)
        for &cont_h in &tracked.start_containers {
            unsafe {
                if cfg.mode == 0 || !cfg.style_start_menu {
                    clear_xaml_property(vts, cont_h, "Background");
                } else {
                    let _ = set_xaml_brush_property(vts, cont_h, "Background", "#00000000");
                }
            }
        }

        // 5. Style Windows 11 Start Menu main surface (`Border#AcrylicBorder`, `Border#AppBorder`, `Border#TaskbarSearchBackground`)
        for &border_h in &tracked.start_acrylic_borders {
            unsafe {
                if cfg.mode == 0 || !cfg.style_start_menu {
                    clear_xaml_property(vts, border_h, "Background");
                    clear_xaml_property(vts, border_h, "CornerRadius");
                    clear_xaml_property(vts, border_h, "BorderBrush");
                    clear_xaml_property(vts, border_h, "BorderThickness");
                    continue;
                }

                let start_r = cfg.corner_radius_pt.max(22);
                let cr_str = format!("{start_r},{start_r},{start_r},{start_r}");
                let _ = set_xaml_property(
                    vts,
                    border_h,
                    "CornerRadius",
                    "Windows.UI.Xaml.CornerRadius",
                    &cr_str,
                );

                if cfg.show_border {
                    let rim_hex = format!("#B8{:02X}{:02X}{:02X}", cfg.hl_r, cfg.hl_g, cfg.hl_b);
                    let _ = set_xaml_brush_property(vts, border_h, "BorderBrush", &rim_hex);
                    let _ = set_xaml_property(
                        vts,
                        border_h,
                        "BorderThickness",
                        "Windows.UI.Xaml.Thickness",
                        "1.5,2.2,1.5,1.2",
                    );
                }

                if cfg.mode == 1 {
                    // Crystal clear glass Start Menu
                    let clear_hex =
                        format!("#{:02X}{:02X}{:02X}{:02X}", 28u8, cfg.r, cfg.g, cfg.b);
                    let _ = set_xaml_brush_property(vts, border_h, "Background", &clear_hex);
                } else if cfg.mode == 5 {
                    let solid_hex = format!("#FF{:02X}{:02X}{:02X}", cfg.r, cfg.g, cfg.b);
                    let _ = set_xaml_brush_property(vts, border_h, "Background", &solid_hex);
                } else {
                    // First try tuning the existing HostBackdrop AcrylicBrush on `Border#AcrylicBorder`
                    let mut configured_existing = false;
                    if let Some(existing_bg) =
                        get_xaml_property_handle(vts, border_h, "Background")
                    {
                        configured_existing =
                            configure_acrylic_brush_handle(vts, existing_bg, cfg);
                    }
                    if !configured_existing {
                        if let Some(acrylic) = create_liquid_acrylic_brush(vts, cfg) {
                            let _ = set_xaml_property_handle(vts, border_h, "Background", acrylic);
                        } else {
                            let glass_hex = format!(
                                "#{:02X}{:02X}{:02X}{:02X}",
                                cfg.a.clamp(45, 160),
                                cfg.r,
                                cfg.g,
                                cfg.b
                            );
                            let _ =
                                set_xaml_brush_property(vts, border_h, "Background", &glass_hex);
                        }
                    }
                }
            }
        }
    }

    fn read_shared_config() -> Option<SharedXamlConfig> {
        let text = fs::read_to_string(SHARED_XAML_CFG_PATH).ok()?;
        Some(SharedXamlConfig::parse(&text))
    }

    unsafe extern "system" fn ui_timer_proc(
        _hwnd: *mut c_void,
        _msg: u32,
        _id: usize,
        _time: u32,
    ) {
        let vts_ptr = ACTIVE_VTS.load(Ordering::Acquire) as *mut IVisualTreeService2Raw;
        if vts_ptr.is_null() {
            return;
        }
        let Some(cfg) = read_shared_config() else {
            return;
        };
        let prev = LAST_APPLIED_SEQ.load(Ordering::Acquire);
        if cfg.seq != prev {
            LAST_APPLIED_SEQ.store(cfg.seq, Ordering::Release);
            unsafe {
                apply_config_to_tracked(vts_ptr, &cfg);
            }
        }
    }

    // ========================================================================
    // COM Object implementing IObjectWithSite + IVisualTreeServiceCallback2
    // ========================================================================

    #[repr(C)]
    struct IObjectWithSiteVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        set_site: unsafe extern "system" fn(*mut c_void, *mut IUnknownRaw) -> HResult,
        get_site:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HResult,
    }

    #[repr(C)]
    struct IVisualTreeServiceCallback2Vtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        on_visual_tree_change: unsafe extern "system" fn(
            *mut c_void,
            ParentChildRelation,
            VisualElement,
            i32,
        ) -> HResult,
        on_element_state_changed:
            unsafe extern "system" fn(*mut c_void, InstanceHandle, i32, *const u16) -> HResult,
    }

    #[repr(C)]
    struct LappyTapObject {
        site_vtbl: *const IObjectWithSiteVtbl,
        cb_vtbl: *const IVisualTreeServiceCallback2Vtbl,
        ref_count: AtomicU32,
    }

    const CB_OFFSET: usize = std::mem::size_of::<*const IObjectWithSiteVtbl>();

    unsafe fn from_cb_ptr(this: *mut c_void) -> *mut LappyTapObject {
        unsafe { this.byte_sub(CB_OFFSET).cast::<LappyTapObject>() }
    }

    static SITE_VTBL: IObjectWithSiteVtbl = IObjectWithSiteVtbl {
        query_interface: tap_site_qi,
        add_ref: tap_site_add_ref,
        release: tap_site_release,
        set_site: tap_set_site,
        get_site: tap_get_site,
    };

    static CB_VTBL: IVisualTreeServiceCallback2Vtbl = IVisualTreeServiceCallback2Vtbl {
        query_interface: tap_cb_qi,
        add_ref: tap_cb_add_ref,
        release: tap_cb_release,
        on_visual_tree_change: tap_on_visual_tree_change,
        on_element_state_changed: tap_on_element_state_changed,
    };

    unsafe extern "system" fn tap_site_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let obj = this.cast::<LappyTapObject>();
        let iid = unsafe { &*riid };
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IOBJECT_WITH_SITE) {
            unsafe {
                *ppv = obj.cast::<c_void>();
                tap_site_add_ref(this);
            }
            S_OK
        } else if guid_eq(iid, &IID_IVISUAL_TREE_SERVICE_CALLBACK)
            || guid_eq(iid, &IID_IVISUAL_TREE_SERVICE_CALLBACK2)
        {
            unsafe {
                *ppv = (&raw mut (*obj).cb_vtbl).cast::<c_void>();
                tap_site_add_ref(this);
            }
            S_OK
        } else {
            unsafe {
                *ppv = null_mut();
            }
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn tap_site_add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*this.cast::<LappyTapObject>() };
        obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn tap_site_release(this: *mut c_void) -> u32 {
        let obj = unsafe { &*this.cast::<LappyTapObject>() };
        let prev = obj.ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            unsafe {
                drop(Box::from_raw(this.cast::<LappyTapObject>()));
            }
        }
        prev.saturating_sub(1)
    }

    unsafe extern "system" fn tap_cb_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        unsafe { tap_site_qi(from_cb_ptr(this).cast(), riid, ppv) }
    }

    unsafe extern "system" fn tap_cb_add_ref(this: *mut c_void) -> u32 {
        unsafe { tap_site_add_ref(from_cb_ptr(this).cast()) }
    }

    unsafe extern "system" fn tap_cb_release(this: *mut c_void) -> u32 {
        unsafe { tap_site_release(from_cb_ptr(this).cast()) }
    }

    unsafe extern "system" fn tap_set_site(
        this: *mut c_void,
        p_unk_site: *mut IUnknownRaw,
    ) -> HResult {
        if p_unk_site.is_null() {
            return S_OK;
        }
        let mut vts_ptr: *mut c_void = null_mut();
        let iid_vts2 = IID_IVISUAL_TREE_SERVICE2;
        // SAFETY: Querying `IVisualTreeService2` from `p_unk_site`.
        let hr = unsafe {
            ((*(*p_unk_site).lp_vtbl).query_interface)(
                p_unk_site.cast(),
                &raw const iid_vts2,
                &raw mut vts_ptr,
            )
        };
        if hr < 0 || vts_ptr.is_null() {
            return S_OK;
        }

        ACTIVE_VTS.store(vts_ptr as u64, Ordering::Release);

        // Start a 150ms timer on this XAML UI thread so live slider changes in LappyTools Studio
        // apply immediately on the XAML UI thread.
        unsafe {
            SetTimer(null_mut(), 0, 150, Some(ui_timer_proc));
        }

        let obj = this.cast::<LappyTapObject>();
        unsafe {
            tap_site_add_ref(this);
        }
        let cb_ptr_val = unsafe { (&raw mut (*obj).cb_vtbl) as usize };
        let vts_addr = vts_ptr as usize;

        // Call `AdviseVisualTreeChange` from a worker thread to avoid `Advising::RunOnUIThread` re-entrancy hangs.
        std::thread::spawn(move || {
            let vts = vts_addr as *mut IVisualTreeService2Raw;
            let cb = cb_ptr_val as *mut c_void;
            unsafe {
                let _ = ((*(*vts).lp_vtbl).advise_visual_tree_change)(vts, cb);
            }
        });

        S_OK
    }

    unsafe extern "system" fn tap_get_site(
        _this: *mut c_void,
        _riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        if !ppv.is_null() {
            unsafe {
                *ppv = null_mut();
            }
        }
        E_NOINTERFACE
    }

    unsafe extern "system" fn tap_on_visual_tree_change(
        _this: *mut c_void,
        _relation: ParentChildRelation,
        element: VisualElement,
        mutation_type: i32,
    ) -> HResult {
        if mutation_type == 0 {
            // VisualMutationType::Add
            let name = unsafe { bstr_to_string(element.name) };
            let el_type = unsafe { bstr_to_string(element.element_type) };
            unsafe {
                if !element.src_info.file_name.is_null() {
                    SysFreeString(element.src_info.file_name);
                }
                if !element.src_info.hash.is_null() {
                    SysFreeString(element.src_info.hash);
                }
                if !element.name.is_null() {
                    SysFreeString(element.name);
                }
                if !element.element_type.is_null() {
                    SysFreeString(element.element_type);
                }
            }

            let mut matched = false;
            if let Ok(mut tracked) = TRACKED.lock() {
                if name == "BackgroundFill" && el_type.ends_with("Rectangle") {
                    if !tracked.taskbar_bg_fills.contains(&element.handle) {
                        tracked.taskbar_bg_fills.push(element.handle);
                    }
                    matched = true;
                } else if name == "BackgroundStroke" && el_type.ends_with("Rectangle") {
                    if !tracked.taskbar_bg_strokes.contains(&element.handle) {
                        tracked.taskbar_bg_strokes.push(element.handle);
                    }
                    matched = true;
                } else if (name == "AcrylicBorder"
                    || name == "AppBorder"
                    || name == "AccentAppBorder"
                    || name == "TaskbarSearchBackground")
                    && el_type.ends_with("Border")
                {
                    if !tracked.start_acrylic_borders.contains(&element.handle) {
                        tracked.start_acrylic_borders.push(element.handle);
                    }
                    matched = true;
                } else if (name == "AcrylicOverlay"
                    || name == "DropShadow"
                    || name == "StartDropShadow"
                    || name == "RootGridDropShadow")
                    && el_type.ends_with("Border")
                {
                    if !tracked.start_overlays.contains(&element.handle) {
                        tracked.start_overlays.push(element.handle);
                    }
                    matched = true;
                } else if (name == "PageRoot" || name == "MainMenu") && el_type.ends_with("Grid") {
                    if !tracked.start_containers.contains(&element.handle) {
                        tracked.start_containers.push(element.handle);
                    }
                    matched = true;
                }
            }

            if matched {
                let vts = ACTIVE_VTS.load(Ordering::Acquire) as *mut IVisualTreeService2Raw;
                let cfg = read_shared_config().unwrap_or_default();
                unsafe {
                    apply_config_to_tracked(vts, &cfg);
                }
            }
        } else if mutation_type == 1 {
            // VisualMutationType::Remove
            if let Ok(mut tracked) = TRACKED.lock() {
                tracked.taskbar_bg_fills.retain(|&h| h != element.handle);
                tracked.taskbar_bg_strokes.retain(|&h| h != element.handle);
                tracked
                    .start_acrylic_borders
                    .retain(|&h| h != element.handle);
                tracked.start_overlays.retain(|&h| h != element.handle);
                tracked.start_containers.retain(|&h| h != element.handle);
            }
        }
        S_OK
    }

    unsafe extern "system" fn tap_on_element_state_changed(
        _this: *mut c_void,
        _element: InstanceHandle,
        _state: i32,
        _context: *const u16,
    ) -> HResult {
        S_OK
    }

    // ========================================================================
    // IClassFactory Implementation
    // ========================================================================

    #[repr(C)]
    struct IClassFactoryVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        create_instance: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const GUID,
            *mut *mut c_void,
        ) -> HResult,
        lock_server: unsafe extern "system" fn(*mut c_void, BOOL) -> HResult,
    }

    #[repr(C)]
    struct LappyClassFactory {
        lp_vtbl: *const IClassFactoryVtbl,
    }

    // SAFETY: `LappyClassFactory` contains only a static vtable pointer and is immutable.
    unsafe impl Sync for LappyClassFactory {}

    static FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
        query_interface: factory_qi,
        add_ref: factory_add_ref,
        release: factory_release,
        create_instance: factory_create_instance,
        lock_server: factory_lock_server,
    };

    static STATIC_FACTORY: LappyClassFactory = LappyClassFactory {
        lp_vtbl: &raw const FACTORY_VTBL,
    };

    unsafe extern "system" fn factory_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { &*riid };
        if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_ICLASSFACTORY) {
            unsafe {
                *ppv = this;
            }
            S_OK
        } else {
            unsafe {
                *ppv = null_mut();
            }
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn factory_add_ref(_this: *mut c_void) -> u32 {
        1
    }

    unsafe extern "system" fn factory_release(_this: *mut c_void) -> u32 {
        1
    }

    unsafe extern "system" fn factory_create_instance(
        _this: *mut c_void,
        p_unk_outer: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = null_mut();
        }
        if !p_unk_outer.is_null() {
            return CLASS_E_NOAGGREGATION;
        }
        let boxed = Box::new(LappyTapObject {
            site_vtbl: &raw const SITE_VTBL,
            cb_vtbl: &raw const CB_VTBL,
            ref_count: AtomicU32::new(1),
        });
        let raw = Box::into_raw(boxed).cast::<c_void>();
        let hr = unsafe { tap_site_qi(raw, riid, ppv) };
        unsafe {
            tap_site_release(raw);
        }
        hr
    }

    unsafe extern "system" fn factory_lock_server(_this: *mut c_void, _lock: BOOL) -> HResult {
        S_OK
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HResult {
        if ppv.is_null() || rclsid.is_null() {
            return E_POINTER;
        }
        let clsid = unsafe { &*rclsid };
        if guid_eq(clsid, &CLSID_LAPPY_XAML_TAP) {
            unsafe {
                factory_qi(
                    (&raw const STATIC_FACTORY).cast_mut().cast(),
                    riid,
                    ppv,
                )
            }
        } else {
            unsafe {
                *ppv = null_mut();
            }
            CLASS_E_CLASSNOTAVAILABLE
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllCanUnloadNow() -> HResult {
        S_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_xaml_config_roundtrips_cleanly() {
        let cfg = SharedXamlConfig {
            seq: 42,
            mode: 4,
            r: 12,
            g: 34,
            b: 56,
            a: 128,
            hl_r: 200,
            hl_g: 220,
            hl_b: 255,
            frost_pct: 72,
            corner_radius_pt: 18,
            margin_pt: 8,
            show_border: true,
            style_start_menu: true,
        };
        let text = cfg.serialize();
        let parsed = SharedXamlConfig::parse(&text);
        assert_eq!(cfg, parsed);
    }
}
