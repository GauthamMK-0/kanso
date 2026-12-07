//! Lightweight Win32 DirectComposition overlay window (`WS_EX_NOREDIRECTIONBITMAP`),
//! native Win32 popup menus, named-mutex single-instance guard, and system tray host.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateBitmap, CreateRectRgn, DeleteObject, RGN_OR, ScreenToClient, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CW_USEDEFAULT, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetClientRect,
    GetCursorPos, GetWindowLongPtrW, GWL_EXSTYLE, GWLP_USERDATA, HICON, HMENU, HTCLIENT,
    HTTRANSPARENT, ICONINFO, IDC_ARROW, LoadCursorW, MF_CHECKED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT, RegisterClassExW,
    RegisterWindowMessageW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER,
    SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenuEx, TranslateMessage,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_APP, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCHITTEST, WM_QUIT, WM_RBUTTONUP, WM_SIZE, WM_USER, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result as WinResult};

use crate::layout::Rect;

/// Custom Win32 message posted by background threads to wake the UI event loop cleanly.
pub const WM_KANSO_WAKE: u32 = WM_APP + 1;
const WM_KANSO_TRAY: u32 = WM_USER + 42;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TRAY_UID: u32 = 1;

/// Kernel named-mutex guard ensuring only one instance of a Kanso process runs at a time.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire a named local Win32 mutex. Returns `None` if another instance already owns it.
    #[must_use]
    pub fn acquire(name: &str) -> Option<Self> {
        let wide: Vec<u16> = format!("{name}\0").encode_utf16().collect();
        // SAFETY: Creating a named local mutex and checking `ERROR_ALREADY_EXISTS` atomically.
        unsafe {
            let Ok(handle) = CreateMutexW(None, false, PCWSTR(wide.as_ptr())) else {
                return None;
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Self { handle })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // SAFETY: Closing our owned mutex handle on process exit.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// User-facing events delivered by [`OverlayWindow::wait_for_events`] / [`OverlayWindow::poll_events`].
#[derive(Clone, Debug)]
pub enum OverlayEvent {
    MouseMove { x_pt: f32, y_pt: f32 },
    MouseLeave,
    LeftDown { x_pt: f32, y_pt: f32 },
    LeftUp { x_pt: f32, y_pt: f32 },
    /// Mouse capture was lost externally (Alt+Tab, Win key, UAC, or `WM_CANCELMODE`).
    CaptureLost,
    RightClick {
        x_pt: f32,
        y_pt: f32,
        screen_x: i32,
        screen_y: i32,
    },
    TrayRightClick { screen_x: i32, screen_y: i32 },
    TrayLeftClick,
    /// Monitor resolution, work area, or DPI scale changed.
    DisplayChanged,
    /// `explorer.exe` restarted and broadcast `"TaskbarCreated"`.
    TaskbarCreated,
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
    taskbar_created_msg: u32,
    interactive_rects: Vec<Rect>,
    tracking_leave: bool,
    events: Vec<OverlayEvent>,
}

type PxRect = (i32, i32, i32, i32);

/// Borderless, per-pixel transparent DirectComposition overlay window with cross-process region click-through.
pub struct OverlayWindow {
    hwnd: HWND,
    shared: Box<RefCell<WindowShared>>,
    tray_icon: Option<HICON>,
    tray_tooltip: String,
    visible: Cell<bool>,
    click_through: Cell<bool>,
    last_region_px: RefCell<Option<Vec<PxRect>>>,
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
        let tb_msg_name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();

        // SAFETY: Registering our window class and creating a DirectComposition-backed popup HWND.
        unsafe {
            let taskbar_created_msg = RegisterWindowMessageW(PCWSTR(tb_msg_name.as_ptr()));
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
                taskbar_created_msg,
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

            let tooltip = "Kanso Taskbar (Right-click for options)".to_owned();
            let mut win = Self {
                hwnd,
                shared,
                tray_icon: None,
                tray_tooltip: tooltip,
                visible: Cell::new(true),
                click_through: Cell::new(false),
                last_region_px: RefCell::new(None),
            };
            win.install_tray_icon();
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

    /// Updates clickable logical rectangles so transparent gaps between islands remain
    /// click-through across all Windows processes.
    pub fn set_interactive_rects(&self, rects: Vec<Rect>) {
        let allow_input = !rects.is_empty();
        let visual = rects.clone();
        self.set_interactive_regions(rects, &visual, allow_input);
    }

    /// Updates both exact hit-test rects (for `WM_NCHITTEST`) and the cross-process Win32
    /// window region (`SetWindowRgn`) / `WS_EX_TRANSPARENT` state.
    ///
    /// - When `allow_input` is `false` (or `region_rects` is empty, e.g. during spring slide
    ///   animation or collapse), enables `WS_EX_TRANSPARENT` and clears `SetWindowRgn` so the
    ///   overlay never blocks clicks to other apps and never visually clips slide transitions.
    /// - When `allow_input` is `true`, clears `WS_EX_TRANSPARENT` and clips the HWND region to
    ///   the union of `region_rects` (in physical pixels) so transparent headroom above the bar
    ///   and gaps between Split Islands / Floating Dock pass clicks cleanly to other processes.
    pub fn set_interactive_regions(
        &self,
        interactive_rects: Vec<Rect>,
        region_rects: &[Rect],
        allow_input: bool,
    ) {
        let scale = {
            let mut st = self.shared.borrow_mut();
            st.interactive_rects = interactive_rects;
            st.scale
        };

        if !allow_input || region_rects.is_empty() {
            self.apply_click_through_style(true);
            self.apply_window_region(None);
            return;
        }

        self.apply_click_through_style(false);
        let px_rects: Vec<PxRect> = region_rects
            .iter()
            .filter_map(|r| {
                let x1 = (r.x * scale).floor() as i32;
                let y1 = (r.y * scale).floor() as i32;
                let x2 = ((r.x + r.w) * scale).ceil() as i32;
                let y2 = ((r.y + r.h) * scale).ceil() as i32;
                if x2 > x1 && y2 > y1 {
                    Some((x1.max(0), y1.max(0), x2.max(1), y2.max(1)))
                } else {
                    None
                }
            })
            .collect();

        if px_rects.is_empty() {
            self.apply_click_through_style(true);
            self.apply_window_region(None);
        } else {
            self.apply_window_region(Some(px_rects));
        }
    }

    fn apply_click_through_style(&self, transparent: bool) {
        if self.click_through.get() == transparent {
            return;
        }
        // SAFETY: Toggling `WS_EX_TRANSPARENT` on our own overlay HWND for cross-process click-through.
        unsafe {
            let cur = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            let next = if transparent { cur | flag } else { cur & !flag };
            if next != cur {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
            }
        }
        self.click_through.set(transparent);
    }

    fn apply_window_region(&self, px_rects: Option<Vec<PxRect>>) {
        if *self.last_region_px.borrow() == px_rects {
            return;
        }
        // SAFETY: Building a GDI HRGN union of physical rectangles and handing ownership to
        // `SetWindowRgn` (which owns the HRGN on non-zero return).
        unsafe {
            match px_rects {
                None => {
                    let _ = SetWindowRgn(self.hwnd, None, false);
                }
                Some(ref rects) => {
                    let Some(&(x1, y1, x2, y2)) = rects.first() else {
                        let _ = SetWindowRgn(self.hwnd, None, false);
                        *self.last_region_px.borrow_mut() = None;
                        return;
                    };
                    let combined = CreateRectRgn(x1, y1, x2, y2);
                    if combined.is_invalid() {
                        return;
                    }
                    for &(rx1, ry1, rx2, ry2) in &rects[1..] {
                        let part = CreateRectRgn(rx1, ry1, rx2, ry2);
                        if !part.is_invalid() {
                            let _ = CombineRgn(Some(combined), Some(combined), Some(part), RGN_OR);
                            let _ = DeleteObject(part.into());
                        }
                    }
                    if SetWindowRgn(self.hwnd, Some(combined), false) == 0 {
                        let _ = DeleteObject(combined.into());
                        return;
                    }
                }
            }
        }
        *self.last_region_px.borrow_mut() = px_rects;
    }

    /// Shows or hides the overlay window without activating it (used for auto-hide collapse
    /// and clean edge recapture).
    pub fn set_visible(&self, visible: bool) {
        if self.visible.get() == visible {
            return;
        }
        // SAFETY: Updating visibility of our own popup HWND without stealing focus.
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
        self.visible.set(visible);
    }

    /// Repositions and resizes the overlay window in physical screen pixels without stealing focus.
    pub fn set_bounds(&self, x_px: i32, y_px: i32, width_px: i32, height_px: i32, scale: f32) {
        self.shared.borrow_mut().scale = scale.max(1.0);
        // SAFETY: Updating our own popup HWND position with `SWP_NOACTIVATE` (preserving visibility).
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND(-1isize as *mut _)), // HWND_TOPMOST
                x_px,
                y_px,
                width_px.max(1),
                height_px.max(1),
                SWP_NOACTIVATE,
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

    /// Re-installs the system tray icon (called after `explorer.exe` broadcasts `TaskbarCreated`).
    pub fn reinstall_tray_icon(&mut self) {
        self.remove_tray_icon();
        self.install_tray_icon();
    }

    /// Blocks efficiently via `MsgWaitForMultipleObjectsEx` until a Win32 message arrives
    /// (or `timeout_ms` elapses when `Some`), then drains all queued [`OverlayEvent`]s.
    pub fn wait_for_events(&self, timeout_ms: Option<u32>) -> Vec<OverlayEvent> {
        let initial = self.poll_events();
        if !initial.is_empty() {
            return initial;
        }
        // SAFETY: Sleeping the UI thread in the OS kernel until any message arrives (0% idle CPU).
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(
                None,
                timeout_ms.unwrap_or(INFINITE),
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
        self.poll_events()
    }

    /// Drains all pending Win32 messages without blocking and returns high-level [`OverlayEvent`]s.
    pub fn poll_events(&self) -> Vec<OverlayEvent> {
        // SAFETY: Standard Win32 non-blocking message pump on the UI thread.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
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

    fn install_tray_icon(&mut self) {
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
            for (dst, src) in nid.szTip.iter_mut().zip(self.tray_tooltip.encode_utf16()) {
                *dst = src;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                self.tray_icon = Some(hicon);
            } else {
                let _ = DestroyIcon(hicon);
            }
        }
    }

    fn remove_tray_icon(&mut self) {
        // SAFETY: Removing our tray icon and freeing its `HICON` handle.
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
        }
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        self.remove_tray_icon();
        // SAFETY: Clearing userdata pointer and destroying our HWND on exit.
        unsafe {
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
    // SAFETY: Never hold a `RefCell` borrow across any Win32 API call that could re-enter `wnd_proc`.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WindowShared>;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let shared = &*ptr;

        let tb_created = shared.borrow().taskbar_created_msg;
        if tb_created != 0 && msg == tb_created {
            shared.borrow_mut().events.push(OverlayEvent::TaskbarCreated);
            return LRESULT(0);
        }

        match msg {
            WM_NCHITTEST => {
                let (sx, sy) = lparam_xy(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut pt);
                let hit = {
                    let st = shared.borrow();
                    let x_pt = pt.x as f32 / st.scale;
                    let y_pt = pt.y as f32 / st.scale;
                    st.interactive_rects.iter().any(|r| r.contains(x_pt, y_pt))
                };
                if hit {
                    LRESULT(HTCLIENT as isize)
                } else {
                    LRESULT(HTTRANSPARENT as isize)
                }
            }
            WM_MOUSEMOVE => {
                let (cx, cy) = lparam_xy(lparam);
                let need_track = {
                    let mut st = shared.borrow_mut();
                    let x_pt = cx as f32 / st.scale;
                    let y_pt = cy as f32 / st.scale;
                    st.events.push(OverlayEvent::MouseMove { x_pt, y_pt });
                    if !st.tracking_leave {
                        st.tracking_leave = true;
                        true
                    } else {
                        false
                    }
                };
                // Drop `RefCell` borrow BEFORE calling `TrackMouseEvent` to prevent re-entrant panics.
                if need_track {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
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
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                shared.borrow_mut().events.push(OverlayEvent::CaptureLost);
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
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                shared.borrow_mut().events.push(OverlayEvent::DisplayChanged);
                LRESULT(0)
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    shared.borrow_mut().events.push(OverlayEvent::Quit);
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

/// High-level events emitted by a standard desktop [`AppWindow`] (such as Kanso Studio).
#[derive(Clone, Debug)]
pub enum AppWindowEvent {
    MouseMove { x_pt: f32, y_pt: f32 },
    MouseLeave,
    LeftDown { x_pt: f32, y_pt: f32 },
    LeftUp { x_pt: f32, y_pt: f32 },
    CaptureLost,
    DpiChanged { scale: f32 },
    Resized { width_px: u32, height_px: u32 },
    CloseRequested,
}

struct AppWindowShared {
    scale: f32,
    tracking_leave: bool,
    events: Vec<AppWindowEvent>,
}

/// Standard resizable DirectComposition desktop window used for on-demand **Kanso Studio**.
///
/// Dropping `AppWindow` destroys its HWND without quitting the host daemon, allowing Studio
/// to consume 0 MB of RAM when closed.
pub struct AppWindow {
    hwnd: HWND,
    shared: Box<RefCell<AppWindowShared>>,
}

impl AppWindow {
    /// Opens a centered-or-default resizable desktop window sized to `(width_pt, height_pt)`.
    pub fn new(
        title: &str,
        width_pt: f32,
        height_pt: f32,
        scale: f32,
        dark_titlebar: bool,
    ) -> WinResult<Self> {
        let class_name: Vec<u16> = "KansoStudioWindowClass\0".encode_utf16().collect();
        let title_w: Vec<u16> = format!("{title}\0").encode_utf16().collect();
        let scale = scale.max(1.0);
        let width_px = (width_pt * scale).round() as i32;
        let height_px = (height_pt * scale).round() as i32;

        // SAFETY: Registering our Studio window class and creating a DirectComposition window.
        unsafe {
            let hinstance = GetModuleHandleW(None)?;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(app_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width_px.max(640),
                height_px.max(480),
                None,
                None,
                Some(hinstance.into()),
                None,
            )?;

            let shared = Box::new(RefCell::new(AppWindowShared {
                scale,
                tracking_leave: false,
                events: Vec::new(),
            }));
            let shared_ptr: *const RefCell<AppWindowShared> = &*shared;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared_ptr as isize);

            let win = Self { hwnd, shared };
            win.set_dark_titlebar(dark_titlebar);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            Ok(win)
        }
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Brings the Studio window to the foreground.
    pub fn focus(&self) {
        // SAFETY: Showing and focusing our own Studio HWND.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    /// Toggles Windows 11 dark/light immersive titlebar chrome on the Studio window.
    pub fn set_dark_titlebar(&self, dark: bool) {
        let val: i32 = i32::from(dark);
        // SAFETY: Setting `DWMWA_USE_IMMERSIVE_DARK_MODE` on our own HWND.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const val).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    /// Returns the current client area `(width_px, height_px)` in physical pixels.
    #[must_use]
    pub fn client_size_px(&self) -> (u32, u32) {
        let mut rc = RECT::default();
        // SAFETY: Querying client rect of our own HWND.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        (
            (rc.right - rc.left).max(1) as u32,
            (rc.bottom - rc.top).max(1) as u32,
        )
    }

    /// Drains queued [`AppWindowEvent`]s collected by the thread's Win32 message pump.
    pub fn take_events(&self) -> Vec<AppWindowEvent> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }
}

impl Drop for AppWindow {
    fn drop(&mut self) {
        // SAFETY: Clearing userdata pointer and destroying Studio HWND without posting `WM_QUIT`.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn app_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Never hold a `RefCell` borrow across Win32 calls that can synchronously re-enter.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppWindowShared>;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let shared = &*ptr;

        match msg {
            WM_MOUSEMOVE => {
                let (cx, cy) = lparam_xy(lparam);
                let need_track = {
                    let mut st = shared.borrow_mut();
                    let x_pt = cx as f32 / st.scale;
                    let y_pt = cy as f32 / st.scale;
                    st.events.push(AppWindowEvent::MouseMove { x_pt, y_pt });
                    if !st.tracking_leave {
                        st.tracking_leave = true;
                        true
                    } else {
                        false
                    }
                };
                if need_track {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let mut st = shared.borrow_mut();
                st.tracking_leave = false;
                st.events.push(AppWindowEvent::MouseLeave);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (cx, cy) = lparam_xy(lparam);
                SetCapture(hwnd);
                let mut st = shared.borrow_mut();
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(AppWindowEvent::LeftDown { x_pt, y_pt });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (cx, cy) = lparam_xy(lparam);
                let _ = ReleaseCapture();
                let mut st = shared.borrow_mut();
                let x_pt = cx as f32 / st.scale;
                let y_pt = cy as f32 / st.scale;
                st.events.push(AppWindowEvent::LeftUp { x_pt, y_pt });
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                shared.borrow_mut().events.push(AppWindowEvent::CaptureLost);
                LRESULT(0)
            }
            WM_SIZE => {
                let (w, h) = lparam_xy(lparam);
                if w > 0 && h > 0 {
                    shared.borrow_mut().events.push(AppWindowEvent::Resized {
                        width_px: w as u32,
                        height_px: h as u32,
                    });
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                let scale = (new_dpi / 96.0).max(1.0);
                {
                    let mut st = shared.borrow_mut();
                    st.scale = scale;
                    st.events.push(AppWindowEvent::DpiChanged { scale });
                }
                if lparam.0 != 0 {
                    let suggested = *(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        (suggested.right - suggested.left).max(1),
                        (suggested.bottom - suggested.top).max(1),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                shared
                    .borrow_mut()
                    .events
                    .push(AppWindowEvent::CloseRequested);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
