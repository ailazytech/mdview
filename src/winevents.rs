//! winit 視窗事件：拖進檔案、Ctrl＋滾輪縮放、切回視窗時檢查檔案、視窗位置大小記憶、移動整個視窗併進別的視窗（Windows）。

use std::rc::Rc;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use slint::winit_030::winit::monitor::MonitorHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::ComponentHandle;

use crate::app::Ctl;
use crate::state::{self, Rect, WindowState};
use crate::AppWindow;

/// 自己畫的標題列上的動作
pub fn wire_frame(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.on_window_minimize(move || { if let Some(ui) = weak.upgrade() { ui.window().set_minimized(true); } });
    let weak = ui.as_weak();
    ui.on_window_toggle_maximize(move || {
        if let Some(ui) = weak.upgrade() {
            let on = !ui.window().is_maximized();
            ui.window().set_maximized(on);
            ui.set_maximized_now(on);
        }
    });
    // 和系統的關閉鈕走同一條路（on_close_requested）；等按鈕自己的事件處理完
    let weak = ui.as_weak();
    ui.on_window_close(move || {
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() { ui.window().dispatch_event(slint::platform::WindowEvent::CloseRequested); }
        });
    });
    let weak = ui.as_weak();
    ui.on_window_drag(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.window().with_winit_window(|w| { let _ = w.drag_window(); });
        // 系統接手拖曳後收不到放開：讓介面忘掉這次按下
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() { ui.window().dispatch_event(slint::platform::WindowEvent::PointerExited); }
        });
    });
}

/// 把記下來的位置大小放到還沒顯示的視窗上
pub fn apply_geometry(ui: &AppWindow, geometry: Option<WindowState>) {
    let Some(w) = geometry else { return };
    if w.size_ok() { ui.window().set_size(slint::LogicalSize::new(w.width, w.height)); }
    // 以前版本可能把最小化的位置存下來了：那就交給系統放，視窗出來後再檢查
    if w.position_ok() { ui.window().set_position(slint::PhysicalPosition::new(w.x, w.y)); }
    if w.maximized { ui.window().set_maximized(true); ui.set_maximized_now(true); }
}

/// 真的視窗才有的系統事件
pub fn install(ui: &AppWindow, ctl: &Rc<Ctl>) {
    let (c, weak) = (ctl.clone(), ui.as_weak());
    let (mut ctrl, mut shift) = (false, false);
    let mut pointer = (0.0f32, 0.0f32);
    ui.window().on_winit_window_event(move |_, ev| {
        match ev {
            WindowEvent::ModifiersChanged(m) => (ctrl, shift) = (m.state().control_key(), m.state().shift_key()),
            // 左右分割：按在哪一欄，焦點就到那一欄
            // 拖曳框選中：介面不用收移動（不然連結、清單會跟著反應）
            WindowEvent::CursorMoved { position, .. } => {
                pointer = (position.x as f32, position.y as f32);
                if let Some(ui) = weak.upgrade() { let s = ui.window().scale_factor(); if c.pointer_moved(pointer.0 / s, pointer.1 / s) { return EventResult::PreventDefault; } }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                // 拖視窗之前一定先按下：這時才掛，開視窗不用付
                #[cfg(windows)]
                if let Some(ui) = weak.upgrade() { win::watch_move(&ui, c.id); }
                if let Some(ui) = weak.upgrade() { let s = ui.window().scale_factor(); c.press(pointer.0 / s, pointer.1 / s, *button == MouseButton::Left, shift); }
            }
            // 框選完放開：介面不用收（不然算成點了一下）
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if c.released() { return EventResult::PreventDefault; }
            }
            WindowEvent::DroppedFile(p) => { c.open_paths(vec![p.clone()]); }
            WindowEvent::RedrawRequested => crate::startup::redraw(),
            // 用系統的方式（拖到邊緣、Win＋方向鍵）放大還原時，按鈕和拖曳區跟著換
            WindowEvent::Resized(_) => {
                let weak = weak.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() { ui.set_maximized_now(ui.window().is_maximized()); }
                });
            }
            WindowEvent::Focused(true) => { crate::windows::touch(&c); c.check_reload(); }
            // 拖到一半切到別的程式：放開的事件收不到
            WindowEvent::Focused(false) => c.cancel_drag(),
            WindowEvent::MouseWheel { delta, .. } if ctrl => {
                let dy = match delta { MouseScrollDelta::LineDelta(_, y) => *y, MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0 };
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_zoom_wheel(dy);
                }
                return EventResult::PreventDefault;
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// 視窗看不到（拔掉螢幕、存到螢幕外的位置）就搬回來。視窗要建立好才問得到螢幕，還沒好就等一下再試
pub fn keep_on_screen(ui: &AppWindow, tries: u8) {
    let done = ui.window().with_winit_window(|w| {
        // 最小化、放大中的位置由系統管
        if w.is_minimized() == Some(true) || w.is_maximized() { return; }
        let Ok(pos) = w.outer_position() else { return };
        let size = w.outer_size();
        let (screens, primary) = monitors_of(w);
        if let Some((x, y)) = state::place(Rect { x: pos.x, y: pos.y, w: size.width as i32, h: size.height as i32 }, &screens, primary) {
            w.set_outer_position(PhysicalPosition::new(x, y));
        }
    });
    if done.is_none() && tries < 50 {
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(20), move || {
            if let Some(ui) = weak.upgrade() { keep_on_screen(&ui, tries + 1); }
        });
    }
}

fn monitors_of(w: &slint::winit_030::winit::window::Window) -> (Vec<Rect>, usize) {
    let rect = |m: &MonitorHandle| Rect { x: m.position().x, y: m.position().y, w: m.size().width as i32, h: m.size().height as i32 };
    let monitors: Vec<MonitorHandle> = w.available_monitors().collect();
    let primary = w.primary_monitor().and_then(|p| monitors.iter().position(|m| *m == p)).unwrap_or(0);
    (monitors.iter().map(rect).collect(), primary)
}

/// 所有螢幕的範圍和主螢幕是第幾個；問不到（離屏）就是空的
pub fn screens(ui: &AppWindow) -> (Vec<Rect>, usize) { ui.window().with_winit_window(monitors_of).unwrap_or_default() }

/// 把視窗叫到前面：最小化的先還原，看不到的搬回螢幕上
pub fn raise(ui: &AppWindow) {
    ui.window().set_minimized(false);
    ui.window().with_winit_window(|w| {
        w.set_minimized(false);
        restore_and_foreground(w);
        w.focus_window();
    });
    keep_on_screen(ui, 0);
}

#[cfg(windows)]
fn restore_and_foreground(w: &slint::winit_030::winit::window::Window) {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(window: isize) -> i32;
        fn ShowWindow(window: isize, command: i32) -> i32;
        fn SetForegroundWindow(window: isize) -> i32;
    }
    const SW_RESTORE: i32 = 9;
    let Ok(handle) = w.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = h.hwnd.get();
    // SAFETY：hwnd 是這個還活著的視窗的代號，三個函式都沒有指標參數
    unsafe {
        if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn restore_and_foreground(_: &slint::winit_030::winit::window::Window) {}

/// 記下視窗現在的位置大小（最小化、藏著時系統給的是假的，維持原本記的）
pub fn remember_geometry(ui: &AppWindow, ctl: &Ctl) {
    let w = ui.window();
    let scale = w.scale_factor();
    let minimized = w.is_minimized() || w.with_winit_window(|w| w.is_minimized() == Some(true)).unwrap_or(false);
    let now = WindowState { x: w.position().x, y: w.position().y, width: w.size().width as f32 / scale, height: w.size().height as f32 / scale, maximized: w.is_maximized() };
    let hidden = ctl.st.borrow().hidden || !w.is_visible();
    ctl.geometry.set(WindowState::remember(ctl.geometry.get(), now, minimized, hidden));
}

/// 視窗內容區在螢幕上的範圍（實體像素）。放大中的無框視窗外框會超出螢幕，所以用內容區
pub fn client_rect(ui: &AppWindow) -> Rect {
    ui.window().with_winit_window(|w| w.inner_position().ok().map(|p| { let s = w.inner_size(); Rect { x: p.x, y: p.y, w: s.width as i32, h: s.height as i32 } })).flatten()
        .unwrap_or_else(|| { let (p, s) = (ui.window().position(), ui.window().size()); Rect { x: p.x, y: p.y, w: s.width as i32, h: s.height as i32 } })
}

/// 蓋到螢幕座標 `point` 的視窗，由上到下（含別的程式的）。拿不到前後順序的系統回 `None`
#[cfg(not(windows))]
pub fn z_order(_: (i32, i32)) -> Option<Vec<crate::windows::Seen>> { None }

#[cfg(windows)]
pub use win::z_order;

/// 系統接手移動視窗的期間收不到 winit 事件：直接接視窗訊息，拿游標位置和移動結束
#[cfg(windows)]
mod win {
    use std::cell::RefCell;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;
    use slint::ComponentHandle;

    use crate::state::Rect;
    use crate::windows::{self, Seen};
    use crate::AppWindow;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point { x: i32, y: i32 }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Win32Rect { left: i32, top: i32, right: i32, bottom: i32 }
    impl Win32Rect {
        fn rect(self) -> Rect { Rect { x: self.left, y: self.top, w: self.right - self.left, h: self.bottom - self.top } }
        fn has(self, p: (i32, i32)) -> bool { p.0 >= self.left && p.0 < self.right && p.1 >= self.top && p.1 < self.bottom }
    }

    type Proc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;
    type EnumProc = unsafe extern "system" fn(isize, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowLongPtrW(window: isize, index: i32, value: isize) -> isize;
        fn GetWindowLongPtrW(window: isize, index: i32) -> isize;
        fn CallWindowProcW(proc_: isize, window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn GetWindowRect(window: isize, rect: *mut Win32Rect) -> i32;
        fn GetClientRect(window: isize, rect: *mut Win32Rect) -> i32;
        fn ClientToScreen(window: isize, point: *mut Point) -> i32;
        fn EnumWindows(each: EnumProc, lparam: isize) -> i32;
        fn IsWindowVisible(window: isize) -> i32;
        fn IsIconic(window: isize) -> i32;
        fn SetLayeredWindowAttributes(window: isize, key: u32, alpha: u8, flags: u32) -> i32;
        fn RedrawWindow(window: isize, rect: *const Win32Rect, region: isize, flags: u32) -> i32;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(window: isize, attribute: u32, value: *mut core::ffi::c_void, size: u32) -> i32;
    }

    const GWLP_WNDPROC: i32 = -4;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TRANSPARENT: isize = 0x20;
    const WS_EX_LAYERED: isize = 0x80000;
    const LWA_ALPHA: u32 = 2;
    /// RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME
    const REPAINT: u32 = 0x1 | 0x4 | 0x80 | 0x400;
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
    const DWMWA_CLOAKED: u32 = 14;
    const WM_NCDESTROY: u32 = 0x82;
    const WM_MOVING: u32 = 0x216;
    const WM_ENTERSIZEMOVE: u32 = 0x231;
    const WM_EXITSIZEMOVE: u32 = 0x232;
    /// 停在別的分頁列上時，拖著的視窗透明到這個程度：它正好蓋住目標的分頁列，要看得到插入位置
    const FADED: u8 = 100;

    #[derive(Clone, Copy)]
    struct Hook { window: isize, id: usize, old: isize, start: Win32Rect, moved: bool, faded: bool }

    thread_local! {
        static HOOKS: RefCell<Vec<Hook>> = const { RefCell::new(Vec::new()) };
    }

    fn hwnd(ui: &AppWindow) -> Option<isize> {
        ui.window().with_winit_window(|w| match w.window_handle().ok()?.as_raw() { RawWindowHandle::Win32(h) => Some(h.hwnd.get()), _ => None }).flatten()
    }

    /// 借出來改一份再放回去：改的期間不能叫任何會再送視窗訊息的東西
    fn with_hook<R>(window: isize, f: impl FnOnce(&mut Hook) -> R) -> Option<R> {
        HOOKS.with(|h| h.borrow_mut().iter_mut().find(|h| h.window == window).map(f))
    }

    /// 接上這個視窗的訊息（已經接過就不動）
    pub fn watch_move(ui: &AppWindow, id: usize) {
        let Some(window) = hwnd(ui) else { return };
        if with_hook(window, |h| h.id = id).is_some() { return; }
        // SAFETY：window 是這個執行緒上還活著的視窗；wndproc 的簽名正確，原本的處理函式記下來、每個訊息都轉給它
        let old = unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, wndproc as Proc as usize as isize) };
        if old != 0 { HOOKS.with(|h| h.borrow_mut().push(Hook { window, id, old, start: Win32Rect::default(), moved: false, faded: false })); }
    }

    fn cursor() -> Option<(i32, i32)> {
        let mut p = Point::default();
        // SAFETY：指向區域變數
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
    }

    fn window_rect(window: isize) -> Win32Rect {
        let mut r = Win32Rect::default();
        // SAFETY：指向區域變數；視窗代號無效時函式只是失敗
        unsafe { GetWindowRect(window, &mut r) };
        r
    }

    fn fade(window: isize, on: bool) {
        // SAFETY：window 是正在處理訊息的視窗；RedrawWindow 的範圍給空指標＝整個視窗
        unsafe {
            let ex = GetWindowLongPtrW(window, GWL_EXSTYLE);
            if on {
                SetWindowLongPtrW(window, GWL_EXSTYLE, ex | WS_EX_LAYERED);
                SetLayeredWindowAttributes(window, 0, FADED, LWA_ALPHA);
            } else {
                SetLayeredWindowAttributes(window, 0, 255, LWA_ALPHA);
                SetWindowLongPtrW(window, GWL_EXSTYLE, ex & !WS_EX_LAYERED);
                RedrawWindow(window, std::ptr::null(), 0, REPAINT);
            }
        }
    }

    unsafe extern "system" fn wndproc(window: isize, message: u32, wparam: usize, lparam: isize) -> isize {
        let Some(hook) = with_hook(window, |h| *h) else {
            // SAFETY：原樣轉交
            return unsafe { DefWindowProcW(window, message, wparam, lparam) };
        };
        match message {
            WM_ENTERSIZEMOVE => { let start = window_rect(window); with_hook(window, |h| { h.start = start; h.moved = false; }); }
            WM_MOVING => {
                with_hook(window, |h| h.moved = true);
                if let (Some(c), Some(point)) = (windows::get(hook.id), cursor()) {
                    let over = c.window_moving(point);
                    if over != hook.faded { with_hook(window, |h| h.faded = over); fade(window, over); }
                }
            }
            WM_EXITSIZEMOVE => {
                if hook.faded { with_hook(window, |h| h.faded = false); fade(window, false); }
                if let Some(c) = windows::get(hook.id) {
                    if hook.moved {
                        let dropped = windows::move_dropped(true, hook.start.rect(), window_rect(window).rect());
                        c.window_moved(cursor().filter(|_| dropped));
                    }
                }
                with_hook(window, |h| h.moved = false);
            }
            WM_NCDESTROY => {
                HOOKS.with(|h| h.borrow_mut().retain(|h| h.window != window));
                // SAFETY：把原本的處理函式放回去
                unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, hook.old) };
            }
            _ => {}
        }
        // SAFETY：old 是掛上去時拿到的原本處理函式
        unsafe { CallWindowProcW(hook.old, window, message, wparam, lparam) }
    }

    struct Search { point: (i32, i32), ours: Vec<(isize, usize, f32)>, found: Vec<Seen> }

    /// 一個一個視窗（系統照由上到下給）：看得到、蓋到游標的收下來
    unsafe extern "system" fn each(window: isize, lparam: isize) -> i32 {
        // SAFETY：lparam 是 z_order 裡那個活到 EnumWindows 回來的 Search
        let s = unsafe { &mut *(lparam as *mut Search) };
        // SAFETY：只讀視窗屬性，指標都指向大小相符的區域變數
        unsafe {
            // 移動中每動一下就整個問一遍：先用最便宜的篩掉沒蓋到游標的
            if !window_rect(window).has(s.point) || IsWindowVisible(window) == 0 || IsIconic(window) != 0 { return 1; }
            // 滑鼠穿透的覆蓋層、別的虛擬桌面上的視窗：看起來不在那裡
            if GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TRANSPARENT != 0 { return 1; }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4) == 0 && cloaked != 0 { return 1; }
            if let Some(&(_, id, scale)) = s.ours.iter().find(|o| o.0 == window) {
                let (mut r, mut p) = (Win32Rect::default(), Point::default());
                GetClientRect(window, &mut r);
                ClientToScreen(window, &mut p);
                let r = Win32Rect { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom };
                if r.has(s.point) { s.found.push(Seen { id: Some(id), rect: r.rect(), scale }); }
            } else {
                // 有系統外框的視窗，GetWindowRect 含看不見的拖曳邊：先問實際看到的範圍
                let mut r = Win32Rect::default();
                if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut Win32Rect).cast(), 16) != 0 { r = window_rect(window); }
                if r.has(s.point) { s.found.push(Seen { id: None, rect: r.rect(), scale: 1.0 }); }
            }
        }
        1
    }

    pub fn z_order(point: (i32, i32)) -> Option<Vec<Seen>> {
        let ours = windows::all().iter().filter(|c| !c.st.borrow().hidden).filter_map(|c| { let ui = c.ui()?; Some((hwnd(&ui)?, c.id, ui.window().scale_factor())) }).collect();
        let mut s = Search { point, ours, found: Vec::new() };
        // SAFETY：EnumWindows 在回來之前呼叫完 each，s 一直活著
        (unsafe { EnumWindows(each, &mut s as *mut Search as isize) } != 0).then_some(s.found)
    }
}
