use std::time::Duration;

use egui::{Context, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Clone, Copy, Debug)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WinRect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(100)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(100)
    }
}

pub struct WinWindowController {
    hwnd: Option<isize>,
    normal_rect: Option<WinRect>,
    pub maximized: bool,
    pub fullscreen: bool,
    initial_fitted: bool,
}

static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn allow_any_foreground() {
    #[cfg(target_os = "windows")]
    win32::allow_any_foreground();
}

pub fn bring_main_window_to_front_from_bg() {
    #[cfg(target_os = "windows")]
    {
        let h = MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if h != 0 {
            win32::bring_to_front(h);
        }
    }
}

impl WinWindowController {
    pub fn new<H: HasWindowHandle>(handle_src: &H) -> Self {
        let hwnd = extract_hwnd(handle_src);
        if let Some(h) = hwnd {
            MAIN_HWND.store(h, std::sync::atomic::Ordering::Relaxed);
        }
        Self {
            hwnd,
            normal_rect: None,
            maximized: false,
            fullscreen: false,
            initial_fitted: false,
        }
    }

    pub fn ensure_hwnd<H: HasWindowHandle>(&mut self, handle_src: &H) {
        if self.hwnd.is_none() {
            self.hwnd = extract_hwnd(handle_src);
            if let Some(h) = self.hwnd {
                MAIN_HWND.store(h, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub fn hwnd(&self) -> Option<isize> {
        self.hwnd
    }

    pub fn cursor_client_pos(&self, ctx: &Context) -> Option<egui::Pos2> {
        #[cfg(target_os = "windows")]
        if let Some((x, y)) = self.hwnd.and_then(win32::cursor_client_pos) {
            let ppp = ctx.pixels_per_point();
            return Some(egui::pos2(x as f32 / ppp, y as f32 / ppp));
        }
        ctx.input(|i| i.pointer.hover_pos().or(i.pointer.latest_pos()))
    }

    fn sync_resize_guard(&self) {
        #[cfg(target_os = "windows")]
        win32::BLOCK_EDGE_RESIZE.store(
            self.maximized || self.fullscreen,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// Throttles idle (no-button-down) `WM_MOUSEMOVE` events inside the center canvas rect
    /// so hovering/wiggling the mouse over a paused video doesn't force 120-240Hz OpenGL redraws.
    pub fn set_idle_mouse_throttle(
        &mut self,
        enabled: bool,
        left_px: i32,
        top_px: i32,
        right_px: i32,
        bottom_px: i32,
    ) {
        #[cfg(target_os = "windows")]
        {
            if let Some(hwnd) = self.hwnd {
                win32::ensure_idle_mouse_hook(hwnd);
                win32::update_idle_mouse_throttle(enabled, left_px, top_px, right_px, bottom_px);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (enabled, left_px, top_px, right_px, bottom_px);
        }
    }

    /// Fits the initial frameless window comfortably inside the monitor's usable work area
    /// (above the Windows taskbar), regardless of 100% / 125% / 150% / 200% DPI scaling.
    pub fn ensure_initial_fit(&mut self, ctx: &Context) {
        if self.initial_fitted {
            return;
        }
        let Some(hwnd) = self.hwnd else {
            return;
        };
        self.initial_fitted = true;

        #[cfg(target_os = "windows")]
        {
            if let Some((_, work)) = win32::query_monitor_rects(hwnd) {
                let target_w = ((work.width() as f64 * 0.86).round() as i32)
                    .clamp(920.min(work.width()), (work.width() - 32).max(640));
                let target_h = ((work.height() as f64 * 0.84).round() as i32)
                    .clamp(600.min(work.height()), (work.height() - 40).max(480));
                let x = work.left + (work.width() - target_w) / 2;
                // Bias slightly upward so the bottom console sits well clear of the taskbar
                let y = work.top + ((work.height() - target_h) * 35) / 100;
                let fitted = WinRect {
                    left: x,
                    top: y,
                    right: x + target_w,
                    bottom: y + target_h,
                };
                self.normal_rect = Some(fitted);
                let egui_ctx = ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(12));
                    win32::apply_rect(hwnd, fitted, false);
                    egui_ctx.request_repaint();
                });
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (hwnd, ctx);
        }
    }

    pub fn sync_fullscreen(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(applied) = win32::take_resize_result() {
            self.fullscreen = applied;
            self.sync_resize_guard();
        }
    }

    pub fn set_fullscreen(&mut self, ctx: &Context, enable: bool) {
        if self.fullscreen == enable {
            return;
        }

        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            if enable {
                if !self.maximized && !self.fullscreen {
                    if let Some(cur) = win32::get_window_rect(hwnd) {
                        self.normal_rect = Some(cur);
                    }
                }
                if let Some((mon, _)) = win32::query_monitor_rects(hwnd) {
                    if win32::post_resize(hwnd, mon, true) {
                        self.fullscreen = true;
                        self.sync_resize_guard();
                    }
                    ctx.request_repaint();
                    return;
                }
            } else {
                let restore_target = if self.maximized {
                    win32::query_monitor_rects(hwnd).map(|(_, work)| work)
                } else {
                    self.normal_rect.or_else(|| {
                        win32::query_monitor_rects(hwnd).map(|(_, work)| WinRect {
                            left: work.left + work.width() / 12,
                            top: work.top + work.height() / 12,
                            right: work.right - work.width() / 12,
                            bottom: work.bottom - work.height() / 12,
                        })
                    })
                };
                if let Some(rect) = restore_target {
                    if win32::post_resize(hwnd, rect, false) {
                        self.fullscreen = false;
                        self.sync_resize_guard();
                    }
                    ctx.request_repaint();
                    return;
                }
            }
        }

        self.fullscreen = enable;
        self.sync_resize_guard();
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(enable));
    }

    pub fn toggle_fullscreen(&mut self, ctx: &Context) {
        let next = !self.fullscreen;
        self.set_fullscreen(ctx, next);
    }

    pub fn toggle_maximize(&mut self, ctx: &Context) {
        if self.fullscreen {
            self.set_fullscreen(ctx, false);
            return;
        }

        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            if !self.maximized {
                if let Some(cur) = win32::get_window_rect(hwnd) {
                    self.normal_rect = Some(cur);
                }
                if let Some((_, work)) = win32::query_monitor_rects(hwnd) {
                    win32::set_shadow(hwnd, false);
                    self.maximized = win32::apply_rect(hwnd, work, false);
                    self.sync_resize_guard();
                    if !self.maximized {
                        win32::set_shadow(hwnd, true);
                    }
                    ctx.request_repaint();
                    return;
                }
            } else {
                if let Some(rect) = self.normal_rect {
                    if win32::apply_rect(hwnd, rect, false) {
                        self.maximized = false;
                        self.sync_resize_guard();
                        win32::set_shadow(hwnd, true);
                    }
                    ctx.request_repaint();
                    return;
                }
            }
        }

        self.maximized = !self.maximized;
        self.sync_resize_guard();
        ctx.send_viewport_cmd(ViewportCommand::Maximized(self.maximized));
    }

    pub fn minimize(&self, ctx: &Context) {
        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            win32::minimize_async(hwnd);
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }

    /// When dragging from a maximized window, restore to the pre-maximize size anchored
    /// under the mouse cursor (like native Windows snap-restore) and immediately begin moving.
    pub fn restore_for_drag(&mut self, ctx: &Context, cursor_ratio_x: f32) -> bool {
        if !self.maximized {
            return false;
        }
        self.maximized = false;
        self.sync_resize_guard();

        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            let target_size = self.normal_rect.map(|r| (r.width(), r.height())).unwrap_or_else(|| {
                win32::query_monitor_rects(hwnd)
                    .map(|(_, w)| {
                        (
                            ((w.width() as f64 * 0.86).round() as i32).max(880),
                            ((w.height() as f64 * 0.84).round() as i32).max(560),
                        )
                    })
                    .unwrap_or((1240, 740))
            });
            let ratio = cursor_ratio_x.clamp(0.1, 0.9);
            let egui_ctx = ctx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(8));
                let (w, h) = target_size;
                let (cx, cy) = win32::get_cursor_pos().unwrap_or((w / 2, 24));
                let left = cx - ((w as f32) * ratio).round() as i32;
                let top = (cy - 22).max(0);
                let restored = WinRect {
                    left,
                    top,
                    right: left + w,
                    bottom: top + h,
                };
                win32::set_shadow(hwnd, true);
                win32::apply_rect(hwnd, restored, false);
                egui_ctx.request_repaint();
            });
            return true;
        }

        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        true
    }

    pub fn bring_to_front(&self, ctx: &Context) {
        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            let egui_ctx = ctx.clone();
            std::thread::spawn(move || {
                win32::bring_to_front(hwnd);
                egui_ctx.request_repaint();
            });
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
}

fn extract_hwnd<H: HasWindowHandle>(handle_src: &H) -> Option<isize> {
    let wh = handle_src.window_handle().ok()?;
    match wh.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use super::WinRect;

    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const HWND_TOP: isize = 0;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SW_MINIMIZE: i32 = 6;
    const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    const HTCAPTION: usize = 2;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl From<RECT> for WinRect {
        fn from(r: RECT) -> Self {
            Self {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            }
        }
    }

    #[repr(C)]
    struct MONITORINFO {
        cb_size: u32,
        rc_monitor: RECT,
        rc_work: RECT,
        dw_flags: u32,
    }

    #[repr(C)]
    struct MARGINS {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetWindowRect(hwnd: isize, lp_rect: *mut RECT) -> i32;
        fn GetCursorPos(lp_point: *mut POINT) -> i32;
        fn ScreenToClient(hwnd: isize, point: *mut POINT) -> i32;
        fn MonitorFromWindow(hwnd: isize, dw_flags: u32) -> isize;
        fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MONITORINFO) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn ShowWindowAsync(hwnd: isize, n_cmd_show: i32) -> i32;
        fn ReleaseCapture() -> i32;
        fn InvalidateRect(hwnd: isize, rect: *const RECT, erase: i32) -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const MARGINS) -> i32;
    }

    pub fn cursor_client_pos(hwnd: isize) -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt) == 0 || ScreenToClient(hwnd, &mut pt) == 0 {
                return None;
            }
        }
        Some((pt.x, pt.y))
    }

    pub fn get_cursor_pos() -> Option<(i32, i32)> {
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt) != 0 {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }

    pub fn begin_caption_drag(hwnd: isize) {
        unsafe {
            let _ = ReleaseCapture();
            let _ = PostMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
        }
    }

    pub fn get_window_rect(hwnd: isize) -> Option<WinRect> {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r) != 0 {
                Some(r.into())
            } else {
                None
            }
        }
    }

    pub fn query_monitor_rects(hwnd: isize) -> Option<(WinRect, WinRect)> {
        unsafe {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if hmon == 0 {
                return None;
            }
            let mut mi = MONITORINFO {
                cb_size: std::mem::size_of::<MONITORINFO>() as u32,
                rc_monitor: RECT::default(),
                rc_work: RECT::default(),
                dw_flags: 0,
            };
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                Some((mi.rc_monitor.into(), mi.rc_work.into()))
            } else {
                None
            }
        }
    }

    pub fn apply_rect(hwnd: isize, rect: WinRect, top_z: bool) -> bool {
        unsafe {
            let flags = if top_z {
                SWP_SHOWWINDOW
            } else {
                SWP_NOZORDER | SWP_SHOWWINDOW
            };
            SetWindowPos(
                hwnd,
                HWND_TOP,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                flags,
            ) != 0
        }
    }

    const WM_APPLY_FULLSCREEN: u32 = 0x8000 + 0x4C54;

    // The controller and WndProc run on the same UI thread. Coalesce rapid
    // toggles without passing pointers through the window message queue.
    thread_local! {
        static PENDING: std::cell::Cell<Option<(isize, WinRect, bool)>> = const { std::cell::Cell::new(None) };
        static APPLIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static RESULT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    pub fn take_resize_result() -> Option<bool> {
        RESULT.with(|result| result.take())
    }

    pub fn post_resize(hwnd: isize, rect: WinRect, enable: bool) -> bool {
        ensure_idle_mouse_hook(hwnd);
        if IDLE_ORIG_WNDPROC.load(Ordering::Relaxed) == 0 {
            return false;
        }
        PENDING.with(|pending| {
            if pending.get().is_none()
                && unsafe { PostMessageW(hwnd, WM_APPLY_FULLSCREEN, 0, 0) } == 0
            {
                return false;
            }
            pending.set(Some((hwnd, rect, enable)));
            true
        })
    }

    fn apply_pending_resize(hwnd: isize) {
        const HWND_TOPMOST: isize = -1;
        const HWND_NOTOPMOST: isize = -2;
        let Some((target, rect, enable)) = PENDING.with(|pending| pending.take()) else {
            return;
        };
        if target != hwnd {
            return;
        }
        // Avoid an exact monitor match that can trigger WGL direct presentation.
        let height = rect.height() + if enable { 1 } else { 0 };
        let ok = unsafe {
            SetWindowPos(
                hwnd,
                if enable { HWND_TOPMOST } else { HWND_NOTOPMOST },
                rect.left,
                rect.top,
                rect.width(),
                height,
                SWP_SHOWWINDOW,
            ) != 0
        };
        APPLIED.with(|state| {
            if ok {
                state.set(enable);
            }
            RESULT.with(|result| result.set(Some(state.get())));
        });
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }

    pub fn set_shadow(hwnd: isize, enable: bool) {
        unsafe {
            let margins = if enable {
                MARGINS {
                    cx_left_width: 0,
                    cx_right_width: 0,
                    cy_top_height: 0,
                    cy_bottom_height: 1,
                }
            } else {
                MARGINS {
                    cx_left_width: 0,
                    cx_right_width: 0,
                    cy_top_height: 0,
                    cy_bottom_height: 0,
                }
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
    }

    pub fn minimize_async(hwnd: isize) {
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
        }
    }

    pub fn bring_to_front(hwnd: isize) {
        #[link(name = "user32")]
        extern "system" {
            fn IsIconic(hwnd: isize) -> i32;
            fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
            fn GetForegroundWindow() -> isize;
            fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
            fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
            fn BringWindowToTop(hwnd: isize) -> i32;
            fn SetForegroundWindow(hwnd: isize) -> i32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThreadId() -> u32;
        }
        const SW_SHOW: i32 = 5;
        const SW_RESTORE: i32 = 9;
        const HWND_TOPMOST: isize = -1;
        const HWND_NOTOPMOST: isize = -2;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        unsafe {
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let fg = GetForegroundWindow();
            let fg_tid = if fg != 0 {
                GetWindowThreadProcessId(fg, std::ptr::null_mut())
            } else {
                0
            };
            let cur_tid = GetCurrentThreadId();
            let attached = fg_tid != 0 && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, 1) != 0;

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);

            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, 0);
            }
        }
    }

    pub fn allow_any_foreground() {
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
        }
        const ASFW_ANY: u32 = 0xFFFF_FFFF;
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
    }

    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU64, Ordering};

    pub(super) static BLOCK_EDGE_RESIZE: AtomicBool = AtomicBool::new(false);
    static IDLE_ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static IDLE_THROTTLE_ON: AtomicBool = AtomicBool::new(false);
    static IDLE_WAS_SWALLOWED: AtomicBool = AtomicBool::new(false);
    static IDLE_RECT_L: AtomicI32 = AtomicI32::new(0);
    static IDLE_RECT_T: AtomicI32 = AtomicI32::new(0);
    static IDLE_RECT_R: AtomicI32 = AtomicI32::new(0);
    static IDLE_RECT_B: AtomicI32 = AtomicI32::new(0);
    static IDLE_LAST_TOP_MS: AtomicU64 = AtomicU64::new(0);

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
        fn CallWindowProcW(
            prev: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }

    unsafe extern "system" fn idle_mouse_wndproc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        const WM_ERASEBKGND: u32 = 0x0014;
        if msg == WM_ERASEBKGND {
            return 1;
        }
        if msg == WM_APPLY_FULLSCREEN {
            apply_pending_resize(hwnd);
            return 0;
        }

        const WM_MOUSEMOVE: u32 = 0x0200;
        const WM_INPUT: u32 = 0x00FF;
        const WM_LBUTTONDOWN: u32 = 0x0201;
        const WM_LBUTTONDBLCLK: u32 = 0x0203;
        const WM_RBUTTONDOWN: u32 = 0x0204;
        const WM_MBUTTONDOWN: u32 = 0x0207;

        let orig = IDLE_ORIG_WNDPROC.load(Ordering::Relaxed);

        // winit on Windows also wakes its event loop on WM_INPUT (raw mouse motion);
        // swallow it while the pointer is idling inside the center canvas so GPU stays at 0%.
        if msg == WM_INPUT
            && IDLE_THROTTLE_ON.load(Ordering::Relaxed)
            && IDLE_WAS_SWALLOWED.load(Ordering::Relaxed)
        {
            return 0;
        }

        if msg == WM_MOUSEMOVE && wparam == 0 && IDLE_THROTTLE_ON.load(Ordering::Relaxed) {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let l = IDLE_RECT_L.load(Ordering::Relaxed);
            let t = IDLE_RECT_T.load(Ordering::Relaxed);
            let r = IDLE_RECT_R.load(Ordering::Relaxed);
            let b = IDLE_RECT_B.load(Ordering::Relaxed);

            if x >= l && x <= r && y >= t && y <= b {
                // Center canvas: allow 1 entry event so hover/cursor updates, then 0 redraws (0% GPU)
                if IDLE_WAS_SWALLOWED.swap(true, Ordering::Relaxed) {
                    return 0;
                }
            } else {
                IDLE_WAS_SWALLOWED.store(false, Ordering::Relaxed);
                // Top bar (excluding top resize edge): throttle hover to 30Hz (33ms)
                if x >= l && x <= r && y >= 10 && y < t {
                    let now = GetTickCount64();
                    let last = IDLE_LAST_TOP_MS.load(Ordering::Relaxed);
                    if now.saturating_sub(last) < 33 {
                        return 0;
                    }
                    IDLE_LAST_TOP_MS.store(now, Ordering::Relaxed);
                }
            }
        } else if matches!(
            msg,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN
        ) {
            if IDLE_WAS_SWALLOWED.swap(false, Ordering::Relaxed) && orig != 0 {
                // Sync exact pointer coordinates right before click/drag
                let _ = CallWindowProcW(orig, hwnd, WM_MOUSEMOVE, 0, lparam);
            }
        }

        if orig != 0 {
            let result = CallWindowProcW(orig, hwnd, msg, wparam, lparam);
            const WM_NCHITTEST: u32 = 0x0084;
            const HTCLIENT: isize = 1;
            // Manual maximize leaves IsZoomed false. Only override HTLEFT..HTBOTTOMRIGHT.
            if msg == WM_NCHITTEST && (10..=17).contains(&result)
                && BLOCK_EDGE_RESIZE.load(Ordering::Relaxed)
            {
                return HTCLIENT;
            }
            result
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub fn ensure_idle_mouse_hook(hwnd: isize) {
        const GWLP_WNDPROC: i32 = -4;
        if hwnd == 0 || IDLE_ORIG_WNDPROC.load(Ordering::Relaxed) != 0 {
            return;
        }
        unsafe {
            let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, idle_mouse_wndproc as isize);
            if prev != 0 {
                IDLE_ORIG_WNDPROC.store(prev, Ordering::Relaxed);
            }
        }
    }

    pub fn update_idle_mouse_throttle(enabled: bool, l: i32, t: i32, r: i32, b: i32) {
        IDLE_RECT_L.store(l, Ordering::Relaxed);
        IDLE_RECT_T.store(t, Ordering::Relaxed);
        IDLE_RECT_R.store(r, Ordering::Relaxed);
        IDLE_RECT_B.store(b, Ordering::Relaxed);
        IDLE_THROTTLE_ON.store(enabled, Ordering::Relaxed);
    }
}
