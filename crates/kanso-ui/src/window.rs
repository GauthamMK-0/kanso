//! Lightweight Win32 DirectComposition overlay window (`WS_EX_NOREDIRECTIONBITMAP`),
//! native Win32 popup menus, and system tray host.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetWindowLongPtrW,
    GWLP_USERDATA, HICON, HMENU, HTCLIENT, HTTRANSPARENT, ICONINFO, IDC_ARROW, LoadCursorW,
    MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PM_REMOVE, PeekMessageW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenuEx, TranslateMessage,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_APP, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCHITTEST, WM_RBUTTONUP, WM_USER, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, Result as WinResult};

use crate::layout::Rect;

/// Custom Win32 message posted by background threads to wake the UI event loop cleanly.
pub const WM_KANSO_WAKE: u32 = WM_APP + 1;
const WM_KANSO_TRAY: u32 = WM_USER + 42;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TRAY_UID: u32 = 1;

/// User-facing events delivered by [`OverlayWindow::poll_events`].
#[derive(Clone, Debug)]
pub enum OverlayEvent {
    MouseMove { x_pt: f32, y_pt: f32 },
    MouseLeave,
    LeftDown { x_pt: f32, y_pt: f32 },
    LeftUp { x_pt: f32, y_pt: f32 },
    RightClick {
        x_pt: f32,
        y_pt: f32,
        screen_x: i32,
        screen_y: i32,
    },
    TrayRightClick { screen_x: i32, screen_y: i32 },
    TrayLeftClick,
    Wake,
    Quit,
}

/// Declarative item for a native Win32 popup menu.
#[derive(Clone, Debug)]
pub enum MenuItem {
    Action {
        id: u32,
        label: String,
        checked: bool,
    },
    Submenu {
        label: String,
        items: Vec<MenuItem>,
    },
    Separator,
}

struct WindowShared {
    scale: f32,
    interactive_rects: Vec<Rect>,
    tracking_leave: bool,
    events: Vec<OverlayEvent>,
}

/// Borderless, per-pixel transparent DirectComposition overlay window with region click-through.
pub struct OverlayWindow {
    hwnd: HWND,
    shared: Box<RefCell<WindowShared>>,
    tray_icon: Option<HICON>,
}

impl OverlayWindow {
    /// Creates an always-on-top, non-activating click-through-outside-islands overlay window.
    pub fn new(
        title: &str,
        x_px: i32,
        y_px: i32,
        width_px: i32,
        height_px: i32,
        scale: f32,
        exclude_from_capture: bool,
    ) -> WinResult<Self> {
        let class_name: Vec<u16> = "KansoOverlayWindowClass\0".encode_utf16().collect();
        let title_w: Vec<u16> = format!("{title}\0").encode_utf16().collect();

        // SAFETY: Registering our window class and creating a DirectComposition-backed popup HWND.
        unsafe {
            let hinstance = GetModuleHandleW(None)?;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let ex_style = WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;

            let hwnd = CreateWindowExW(
                ex_style,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_POPUP,
                x_px,
                y_px,
                width_px.max(1),
                height_px.max(1),
                None,
                None,
                Some(hinstance.into()),
                None,
            )?;

            let shared = Box::new(RefCell::new(WindowShared {
                scale: scale.max(1.0),
                interactive_rects: Vec::new(),
                tracking_leave: false,
                events: Vec::new(),
            }));
            let shared_ptr: *const RefCell<WindowShared> = &*shared;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared_ptr as isize);

            let affinity = if exclude_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let _ = SetWindowDisplayAffinity(hwnd, affinity);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

            let mut win = Self {
                hwnd,
                shared,
                tray_icon: None,
            };
            win.install_tray_icon("Kanso Taskbar (Right-click for options)");
            Ok(win)
        }
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    #[must_use]
    pub fn hwnd_raw(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// Thread-safe wakeup signal to nudge the UI message loop from worker threads.
    pub fn post_wake(hwnd_raw: isize) {
        if hwnd_raw == 0 {
            return;
        }
        // SAFETY: `PostMessageW` is thread-safe for posting custom `WM_KANSO_WAKE` notifications.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut _)),
                WM_KANSO_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    /// Updates clickable logical rectangles so transparent gaps between islands remain click-through.
    pub fn set_interactive_rects(&self, rects: Vec<Rect>) {
        self.shared.borrow_mut().interactive_rects = rects;
    }

    /// Repositions and resizes the overlay window in physical screen pixels without stealing focus.
    pub fn set_bounds(&self, x_px: i32, y_px: i32, width_px: i32, height_px: i32, scale: f32) {
        self.shared.borrow_mut().scale = scale.max(1.0);
        // SAFETY: Updating our own popup HWND position with `SWP_NOACTIVATE`.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND(-1isize as *mut _)), // HWND_TOPMOST
                x_px,
                y_px,
                width_px.max(1),
                height_px.max(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    /// Toggles `WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE` at runtime.
    pub fn set_exclude_from_capture(&self, exclude: bool) {
        // SAFETY: Updating display affinity on our own HWND.
        unsafe {
            let _ = SetWindowDisplayAffinity(
                self.hwnd,
                if exclude {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                },
            );
        }
    }

    /// Drains all pending Win32 messages and returns high-level [`OverlayEvent`]s.
    pub fn poll_events(&self) -> Vec<OverlayEvent> {
        // SAFETY: Standard Win32 non-blocking message pump on the UI thread.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    self.shared.borrow_mut().events.push(OverlayEvent::Quit);
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::mem::take(&mut self.shared.borrow_mut().events)
    }

    /// Displays a native Win32 popup context menu at `(screen_x, screen_y)` and returns the picked item ID.
    #[must_use]
    pub fn show_popup_menu(&self, items: &[MenuItem], screen_x: i32, screen_y: i32) -> Option<u32> {
        // SAFETY: Building and tracking a temporary Win32 popup menu, then destroying it cleanly.
        unsafe {
            let hmenu = CreatePopupMenu().ok()?;
            populate_menu(hmenu, items);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0,
                screen_x,
                screen_y,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);
            if cmd.0 > 0 { Some(cmd.0 as u32) } else { None }
        }
    }

    fn install_tray_icon(&mut self, tooltip: &str) {
        // SAFETY: Creating a small 16×16 cyan/white Kanso grid tray icon via `Shell_NotifyIconW`.
        unsafe {
            let Some(hicon) = create_kanso_tray_hicon() else {
                return;
            };
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_KANSO_TRAY,
                hIcon: hicon,
                ..Default::default()
            };
            for (dst, src) in nid.szTip.iter_mut().zip(tooltip.encode_utf16()) {
                *dst = src;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                self.tray_icon = Some(hicon);
            } else {
                let _ = DestroyIcon(hicon);
            }
        }
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        // SAFETY: Removing tray icon, clearing userdata pointer, and destroying our HWND on exit.
        unsafe {
            if let Some(hicon) = self.tray_icon.take() {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: TRAY_UID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyIcon(hicon);
            }
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe fn populate_menu(hmenu: HMENU, items: &[MenuItem]) {
    // SAFETY: Caller supplies a valid `HMENU` handle.
    unsafe {
        for item in items {
            match item {
                MenuItem::Separator => {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                MenuItem::Action { id, label, checked } => {
                    let text: Vec<u16> = format!("{label}\0").encode_utf16().collect();
                    let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(hmenu, flags, *id as usize, PCWSTR(text.as_ptr()));
                }
                MenuItem::Submenu { label, items: sub } => {
                    if let Ok(sub_menu) = CreatePopupMenu() {
                        populate_menu(sub_menu, sub);
                        let text: Vec<u16> = format!("{label}\0").encode_utf16().collect();
                        let _ = AppendMenuW(
                            hmenu,
                            MF_POPUP,
                            sub_menu.0 as usize,
                            PCWSTR(text.as_ptr()),
                        );
                    }
                }
            }
        }
    }
}

unsafe fn create_kanso_tray_hicon() -> Option<HICON> {
    // SAFETY: Creates a 16×16 BGRA color bitmap + monochrome mask and converts to an `HICON`.
    unsafe {
        let mut bgra = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16 {
            for x in 0..16 {
                let in_box = (2..=13).contains(&x) && (2..=13).contains(&y);
                let in_grid = ((4..=7).contains(&x) || (9..=12).contains(&x))
                    && ((4..=7).contains(&y) || (9..=12).contains(&y));
                if in_grid {
                    bgra.extend_from_slice(&[255, 250, 245, 255]);
                } else if in_box {
                    bgra.extend_from_slice(&[233, 165, 14, 255]);
                } else {
                    bgra.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        let color_bm = CreateBitmap(16, 16, 1, 32, Some(bgra.as_ptr().cast()));
        if color_bm.is_invalid() {
            return None;
        }
        let mask_bits = [0u8; 32];
        let mask_bm = CreateBitmap(16, 16, 1, 1, Some(mask_bits.as_ptr().cast()));
        if mask_bm.is_invalid() {
            let _ = DeleteObject(color_bm.into());
            return None;
        }
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bm,
            hbmColor: color_bm,
        };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color_bm.into());
        let _ = DeleteObject(mask_bm.into());
        icon
    }
}

#[inline]
fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Standard Win32 window procedure reading our `GWLP_USERDATA` `RefCell<WindowShared>`.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WindowShared>;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let shared = &*ptr;

        match msg {
            WM_NCHITTEST => {
                let (sx, sy) = lparam_xy(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let st = shared.borrow();
                let x_pt = pt.x as f32 / st.scale;
                let y_pt = pt.y as f32 / st.scale;
                if st.interactive_rects.iter().any(|r| r.contains(x_pt, y_pt)) {
                    LRESULT(HTCLIENT as isize)
                } else {
                    LRESULT(HTTRANSPARENT as isize)
                }
            }
            WM_MOUSEMOVE => {
                let (cx, cy) = lparam_xy(lparam);
                let mut st = shared.borrow_mut();
                if !st.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_leave = true;
                }
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(OverlayEvent::MouseMove { x_pt, y_pt });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let mut st = shared.borrow_mut();
                st.tracking_leave = false;
                st.events.push(OverlayEvent::MouseLeave);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (cx, cy) = lparam_xy(lparam);
                SetCapture(hwnd);
                let mut st = shared.borrow_mut();
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(OverlayEvent::LeftDown { x_pt, y_pt });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (cx, cy) = lparam_xy(lparam);
                let _ = ReleaseCapture();
                let mut st = shared.borrow_mut();
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(OverlayEvent::LeftUp { x_pt, y_pt });
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let (cx, cy) = lparam_xy(lparam);
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut st = shared.borrow_mut();
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(OverlayEvent::RightClick {
                    x_pt,
                    y_pt,
                    screen_x: pt.x,
                    screen_y: pt.y,
                });
                LRESULT(0)
            }
            WM_KANSO_TRAY => {
                let mouse_msg = (lparam.0 & 0xFFFF) as u32;
                if mouse_msg == WM_RBUTTONUP {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    shared.borrow_mut().events.push(OverlayEvent::TrayRightClick {
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                } else if mouse_msg == WM_LBUTTONUP {
                    shared.borrow_mut().events.push(OverlayEvent::TrayLeftClick);
                }
                LRESULT(0)
            }
            WM_KANSO_WAKE => {
                shared.borrow_mut().events.push(OverlayEvent::Wake);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
