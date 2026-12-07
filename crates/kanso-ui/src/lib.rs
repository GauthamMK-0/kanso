//! Lightweight native Windows overlay UI engine for **Kanso**.
//!
//! - [`layout`]: Pure Rust declarative flexbox tree (`taffy`), hit-testing, and flattened draw commands.
//! - [`renderer`]: Native D3D11 + Direct2D + DirectWrite + DirectComposition GPU compositor
//!   with hardware Gaussian-blur glass islands and cached `64×64` app icons (`~15–35 MB` RAM).
//! - [`window`]: Click-through DirectComposition overlay window (`WS_EX_NOREDIRECTIONBITMAP`),
//!   native Win32 popup menus, and system tray controller.

pub mod anim;
pub mod layout;

#[cfg(target_os = "windows")]
pub mod liquid_glass;

#[cfg(target_os = "windows")]
pub mod renderer;

#[cfg(target_os = "windows")]
pub mod window;

pub use anim::Spring;
pub use layout::{
    Align, Axis, DrawCmd, GlassAppearance, HitRegion, Insets, LayoutResult, Rect, TextAlign,
    TextStyle, UiNode,
};
