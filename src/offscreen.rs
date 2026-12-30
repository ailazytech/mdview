//! 開發用：不開視窗，把畫面畫成 PNG，並可以先下一串操作（`--render`）。
//!
//! ```text
//! mdview --render out.png [--size 1000x720] [--scale 1] [--dark] [--open a.md]… [--aa] [--zoom 1.5]
//!     [--lang zh-TW|en|ja|ko]（沒給就跟系統）
//!     之後一串操作依序執行：--wait ms  --key down|pagedown|pageup|home|end|space|esc  --ctrl 字元|tab  --ctrl-shift 字元
//!     --scroll x,y,dy  --click x,y  --drag x,y,x2,y2  --drag-hold x,y,x2,y2  --zoom-wheel dy  --split-act n  --tab-act 分頁,動作  --window n
//!     --move-over n,x,y（把現在這個視窗拖到第 n 個視窗的 x,y 上、不放開）  --shot 另一張.png
//! ```
//! 事件測試也用這裡的 [`Harness`]（不開真視窗）。

use std::rc::Rc;
use std::sync::Mutex;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use crate::AppWindow;

type Queued = Box<dyn FnOnce() + Send>;
static QUEUE: Mutex<Vec<Queued>> = Mutex::new(Vec::new());
pub static CLIPBOARD: Mutex<String> = Mutex::new(String::new());

struct Proxy;
impl slint::platform::EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> { Ok(()) }
    fn invoke_from_event_loop(&self, event: Queued) -> Result<(), slint::EventLoopError> { QUEUE.lock().unwrap().push(event); Ok(()) }
}
/// 第一個視窗用事先建好的那個，之後每開一個視窗就多一個；`windows` 是建過的全部（照順序）
struct Offscreen { first: Rc<MinimalSoftwareWindow>, windows: Windows }
type Windows = Rc<std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>>;
impl Platform for Offscreen {
    fn set_clipboard_text(&self, text: &str, clipboard: slint::platform::Clipboard) {
        if clipboard == slint::platform::Clipboard::DefaultClipboard { *CLIPBOARD.lock().unwrap() = text.to_string(); }
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let mut windows = self.windows.borrow_mut();
        let w = if windows.is_empty() { self.first.clone() } else { MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer) };
        windows.push(w.clone());
        Ok(w)
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> { Some(Box::new(Proxy)) }
}

/// `window`、`ui`、`ctl` 是現在操作的視窗（[`Harness::focus`] 換）
pub struct Harness { pub window: Rc<MinimalSoftwareWindow>, pub ui: AppWindow, pub ctl: Rc<crate::app::Ctl>, pub size: (u32, u32), scale: f32, windows: Windows }

impl Harness {
    pub fn new(w: u32, h: u32, scale: f32, dir: std::path::PathBuf, files: Vec<std::path::PathBuf>) -> Result<Self, String> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let windows = Windows::default();
        slint::platform::set_platform(Box::new(Offscreen { first: window.clone(), windows: windows.clone() })).map_err(|e| e.to_string())?;
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(slint::PhysicalSize::new((w as f32 * scale) as u32, (h as f32 * scale) as u32));
        let ui = AppWindow::new().map_err(|e| e.to_string())?;
        let ctl = crate::app::setup(&ui, dir, files);
        ui.show().map_err(|e| e.to_string())?;
        let mut me = Self { window, ui, ctl, size: ((w as f32 * scale) as u32, (h as f32 * scale) as u32), scale, windows };
        me.full_frame();
        crate::startup::first_frame_done();
        me.wait(50);
        Ok(me)
    }

    /// 改成操作 `ctl` 那個視窗（程式開的新視窗第一次操作時給它大小）
    pub fn focus(&mut self, ctl: &Rc<crate::app::Ctl>) {
        let ui = ctl.ui().expect("視窗還在");
        let window = self.windows.borrow().iter().find(|w| std::ptr::eq(w.window(), ui.window())).expect("視窗的畫布").clone();
        self.ui = ui;
        self.ctl = ctl.clone();
        self.window = window;
        self.fit(&self.window.clone());
        crate::windows::touch(ctl);
        self.full_frame();
    }

    fn fit(&self, w: &MinimalSoftwareWindow) {
        let size = slint::PhysicalSize::new(self.size.0, self.size.1);
        if w.size() != size {
            w.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: self.scale });
            w.set_size(size);
        }
    }

    /// 跑計時器、背景工作最多 `ms` 毫秒
    pub fn wait(&mut self, ms: u64) {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            let jobs: Vec<Queued> = std::mem::take(&mut *QUEUE.lock().unwrap());
            for j in jobs { j(); }
            slint::platform::update_timers_and_animations();
            let windows = self.windows.borrow().clone();
            for w in &windows {
                self.fit(w);
                w.draw_if_needed(|r| { let mut buf = vec![PremultipliedRgbaColor::default(); (self.size.0 * self.size.1) as usize]; r.render(&mut buf, self.size.0 as usize); });
            }
            if std::time::Instant::now() >= until { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub fn full_frame(&mut self) {
        let mut buf = vec![PremultipliedRgbaColor::default(); (self.size.0 * self.size.1) as usize];
        slint::platform::update_timers_and_animations();
        self.window.request_redraw();
        self.window.draw_if_needed(|r| { r.render(&mut buf, self.size.0 as usize); });
    }

    pub fn png(&mut self, path: &str) -> Result<(), String> {
        let (w, h) = self.size;
        let mut buf = vec![PremultipliedRgbaColor::default(); (w * h) as usize];
        self.window.request_redraw();
        self.window.draw_if_needed(|r| { r.render(&mut buf, w as usize); });
        let mut raw = Vec::with_capacity(buf.len() * 4);
        for p in &buf { raw.extend_from_slice(&[p.red, p.green, p.blue, 255]); }
        image::RgbaImage::from_raw(w, h, raw).ok_or("size")?.save(path).map_err(|e| e.to_string())
    }

    pub fn press(&mut self, text: impl Into<slint::SharedString>) {
        let t: slint::SharedString = text.into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
        self.window.dispatch_event(WindowEvent::KeyReleased { text: t });
        self.wait(400);
    }
    /// 打一個字（不等那麼久）
    pub fn type_text(&mut self, c: char) {
        let t: slint::SharedString = c.to_string().into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
        self.window.dispatch_event(WindowEvent::KeyReleased { text: t });
        self.wait(40);
    }
    pub fn chord(&mut self, shift: bool, text: impl Into<slint::SharedString>) {
        let ctrl: slint::SharedString = Key::Control.into();
        self.window.dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
        let sh: slint::SharedString = Key::Shift.into();
        if shift { self.window.dispatch_event(WindowEvent::KeyPressed { text: sh.clone() }); }
        self.press(text);
        if shift { self.window.dispatch_event(WindowEvent::KeyReleased { text: sh }); }
        self.window.dispatch_event(WindowEvent::KeyReleased { text: ctrl });
        self.wait(20);
    }
    pub fn hover(&mut self, x: f32, y: f32) {
        self.ui.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
        self.wait(50);
    }

    pub fn click(&mut self, x: f32, y: f32) { self.press_button(x, y, PointerEventButton::Left) }

    pub fn press_button(&mut self, x: f32, y: f32, button: PointerEventButton) {
        let position = LogicalPosition::new(x, y);
        self.feed(WindowEvent::PointerMoved { position }, false);
        self.feed(WindowEvent::PointerPressed { position, button }, false);
        self.feed(WindowEvent::PointerReleased { position, button }, false);
        self.wait(30);
    }
    /// 和真的視窗一樣：框選先看這個事件，沒吃掉才給介面
    fn feed(&mut self, event: WindowEvent, shift: bool) { crate::select::feed(&self.ctl, &self.ui, event, shift); }
    #[cfg(test)]
    pub fn shift_click(&mut self, x: f32, y: f32) {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        self.feed(WindowEvent::PointerMoved { position }, true);
        self.feed(WindowEvent::PointerPressed { position, button }, true);
        self.feed(WindowEvent::PointerReleased { position, button }, true);
        self.wait(30);
    }
    /// 連點 `n` 下
    #[cfg(test)]
    pub fn multi_click(&mut self, x: f32, y: f32, n: usize) {
        self.wait(600);
        for _ in 0..n { self.click(x, y); }
    }
    pub fn drag(&mut self, x: f32, y: f32, to_x: f32, to_y: f32) {
        let (from, to) = (LogicalPosition::new(x, y), LogicalPosition::new(to_x, to_y));
        self.feed(WindowEvent::PointerMoved { position: from }, false);
        self.feed(WindowEvent::PointerPressed { position: from, button: PointerEventButton::Left }, false);
        self.wait(10);
        self.feed(WindowEvent::PointerMoved { position: to }, false);
        self.wait(10);
        self.feed(WindowEvent::PointerReleased { position: to, button: PointerEventButton::Left }, false);
        self.wait(30);
    }
    /// 按住左鍵分幾步拖到 (`to_x`, `to_y`)，不放開
    pub fn drag_hold(&mut self, x: f32, y: f32, to_x: f32, to_y: f32) {
        let from = LogicalPosition::new(x, y);
        self.feed(WindowEvent::PointerMoved { position: from }, false);
        self.feed(WindowEvent::PointerPressed { position: from, button: PointerEventButton::Left }, false);
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            self.feed(WindowEvent::PointerMoved { position: LogicalPosition::new(x + (to_x - x) * t, y + (to_y - y) * t) }, false);
            self.wait(10);
        }
    }
    /// 放開 `drag_hold` 按著的左鍵
    #[cfg(test)]
    pub fn release_at(&mut self, x: f32, y: f32) {
        self.feed(WindowEvent::PointerReleased { position: LogicalPosition::new(x, y), button: PointerEventButton::Left }, false);
        self.wait(100);
    }
    pub fn scroll(&mut self, x: f32, y: f32, dy: f32) {
        let position = LogicalPosition::new(x, y);
        self.window.dispatch_event(WindowEvent::PointerMoved { position });
        self.window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy });
        self.wait(30);
    }
}

fn key_text(name: &str) -> Option<slint::SharedString> {
    Some(match name {
        "esc" => Key::Escape.into(), "down" => Key::DownArrow.into(), "up" => Key::UpArrow.into(),
        "pagedown" => Key::PageDown.into(), "pageup" => Key::PageUp.into(), "home" => Key::Home.into(), "end" => Key::End.into(),
        "tab" => Key::Tab.into(), "space" => " ".into(), "f7" => Key::F7.into(), "enter" => Key::Return.into(),
        s if s.chars().count() == 1 => s.into(),
        _ => return None,
    })
}

fn nums(s: Option<&String>) -> Vec<f32> { s.map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default() }

pub fn render(args: &[String]) -> Result<(), String> {
    let out = args.first().ok_or("用法：--render out.png [選項]")?.clone();
    let val = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let (w, h) = val("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().ok(), b.parse().ok()))).and_then(|(a, b)| Some((a?, b?))).unwrap_or((1000u32, 720u32));
    let scale: f32 = val("--scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if let Some(l) = val("--lang") { std::env::set_var("MDVIEW_LANG", l); }
    let dir = crate::state::data_dir();
    let mut opens = Vec::new();
    let mut i = 0;
    while i < args.len() { if args[i] == "--open" { if let Some(p) = args.get(i + 1) { opens.push(std::path::PathBuf::from(p)); } } i += 1; }
    let mut hn = Harness::new(w, h, scale, dir, opens)?;
    crate::diagram::warm_up();
    if args.iter().any(|a| a == "--dark") { hn.ui.global::<crate::Theme>().set_choice(1); hn.ctl.save_settings(); }
    if args.iter().any(|a| a == "--light") { hn.ui.global::<crate::Theme>().set_choice(0); hn.ctl.save_settings(); }
    if let Some(z) = val("--zoom").and_then(|s| s.parse().ok()) { hn.ui.set_zoom(z); }
    // 只有 Windows 才有的設定項目也畫出來（看版面用）
    if args.iter().any(|a| a == "--windows-ui") { hn.ui.set_is_windows(true); }
    if args.iter().any(|a| a == "--aa") { hn.ui.set_settings_open(true); }
    hn.wait(val("--settle").and_then(|s| s.parse().ok()).unwrap_or(2500));
    let mut i = 0;
    while i < args.len() {
        let next = args.get(i + 1);
        match args[i].as_str() {
            "--wait" => hn.wait(next.and_then(|s| s.parse().ok()).unwrap_or(100)),
            "--key" => if let Some(t) = next.and_then(|n| key_text(n)) { hn.press(t) },
            "--ctrl" => if let Some(t) = next.and_then(|n| key_text(n)) { hn.chord(false, t) },
            "--ctrl-shift" => if let Some(t) = next { hn.chord(true, t) },
            "--click" => { let n = nums(next); if n.len() == 2 { hn.click(n[0], n[1]) } }
            "--scroll" => { let n = nums(next); if n.len() == 3 { hn.scroll(n[0], n[1], n[2]) } }
            "--drag" => { let n = nums(next); if n.len() == 4 { hn.drag(n[0], n[1], n[2], n[3]) } }
            "--hover" => { let n = nums(next); if n.len() == 2 { hn.hover(n[0], n[1]) } }
            "--right-click" => { let n = nums(next); if n.len() == 2 { hn.press_button(n[0], n[1], PointerEventButton::Right) } }
            // 打開搜尋列並打字（一個字一個按鍵）
            "--find" => if let Some(t) = next { hn.chord(false, "f"); for c in t.chars() { hn.type_text(c) } hn.wait(300) },
            "--find-next" => for _ in 0..next.and_then(|s| s.parse().ok()).unwrap_or(1) { hn.ctl.find_act(0, 1); hn.wait(150) },
            "--find-only" => { hn.ctl.find_act(0, 5); hn.wait(200) }
            // 量測：每打一個字到標好、畫完
            "--bench-find" => if let Some(t) = next {
                hn.chord(false, "f");
                let mut q = String::new();
                for c in t.chars() {
                    q.push(c);
                    hn.ui.set_find_text(q.as_str().into());
                    let t = std::time::Instant::now();
                    hn.ctl.find_act(0, 6);
                    let first = t.elapsed();
                    hn.full_frame();
                    let drawn = t.elapsed();
                    while hn.ctl.find[0].borrow().busy { hn.wait(0) }
                    eprintln!("find {q:?}: 第一批 {:.1} ms、畫完 {:.1} ms、全部 {:.1} ms，{} 個", first.as_secs_f64() * 1000.0, drawn.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0, hn.ctl.find[0].borrow().hits.len());
                    hn.wait(60);
                }
                for _ in 0..5 { let t = std::time::Instant::now(); hn.ctl.find_act(0, 1); hn.full_frame(); eprintln!("下一個到畫完 {:.1} ms", t.elapsed().as_secs_f64() * 1000.0); hn.wait(80) }
            },
            // 左右分割：同介面的 split-act、tab-act（分頁,動作）
            "--split-act" => { hn.ctl.split_act(next.and_then(|s| s.parse().ok()).unwrap_or(5)); hn.wait(400) }
            "--tab-act" => { let n = nums(next); if n.len() == 2 { hn.ctl.tab_act(n[0] as i32, n[1] as i32); hn.wait(400) } }
            // 按住左鍵拖到一半（不放開，截圖看拖曳中的樣子）
            "--drag-hold" => { let n = nums(next); if n.len() == 4 { hn.drag_hold(n[0], n[1], n[2], n[3]) } }
            // 之後的操作和截圖換到第幾個視窗（照開啟順序，0 是第一個）
            "--window" => if let Some(c) = next.and_then(|s| s.parse::<usize>().ok()).and_then(|i| crate::windows::all().get(i).cloned()) { hn.focus(&c); hn.wait(400) },
            // 整個視窗被拖到別的視窗上面（離屏視窗沒有位置：擺一個假的螢幕，目標在原點、拖著的蓋在游標下）
            "--move-over" => { let n = nums(next); if n.len() == 3 { if let Some(target) = crate::windows::all().get(n[0] as usize).cloned() {
                let (s, w, h) = (hn.scale, hn.size.0 as i32, hn.size.1 as i32);
                let point = ((n[1] * s) as i32, (n[2] * s) as i32);
                let seen = |id, x, y| crate::windows::Seen { id: Some(id), rect: crate::state::Rect { x, y, w, h }, scale: s };
                crate::windows::pretend_screen(Some(vec![seen(hn.ctl.id, point.0 - (80.0 * s) as i32, point.1 - (18.0 * s) as i32), seen(target.id, 0, 0)]));
                hn.ctl.window_moving(point);
                hn.wait(100)
            } } }
            "--maximized" => { hn.ui.set_maximized_now(true); hn.wait(30) }
            "--zoom-wheel" => { hn.ui.invoke_zoom_wheel(next.and_then(|s| s.parse().ok()).unwrap_or(1.0)); hn.wait(30) }
            // 量測框選：拖曳中每次移動到畫完、拖到邊緣自動捲、全選、複製（介面卡多久、多久放進剪貼簿）
            "--bench-select" => {
                let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
                let report = |name: &str, mut v: Vec<f64>| { v.sort_by(f64::total_cmp); eprintln!("{name}: 中位 {:.1} ms、最大 {:.1} ms", v[v.len() / 2], v[v.len() - 1]); };
                let (w, h) = (hn.size.0 as f32 / hn.scale, hn.size.1 as f32 / hn.scale);
                hn.drag_hold(60.0, 90.0, 70.0, 100.0);
                let frames = (0..60).map(|i| {
                    let position = slint::LogicalPosition::new(80.0 + i as f32 * 6.0, 100.0 + (i as f32 * 11.0) % (h - 160.0));
                    let t = std::time::Instant::now();
                    crate::select::feed(&hn.ctl, &hn.ui, slint::platform::WindowEvent::PointerMoved { position }, false);
                    hn.full_frame();
                    ms(t)
                }).collect();
                report("拖曳每格", frames);
                crate::select::feed(&hn.ctl, &hn.ui, slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(w / 2.0, h + 40.0) }, false);
                let frames = (0..60).map(|_| { let t = std::time::Instant::now(); hn.ctl.auto_scroll(); hn.full_frame(); ms(t) }).collect();
                report("自動捲動每格", frames);
                hn.ctl.released();
                let t = std::time::Instant::now();
                hn.ctl.select_all(0);
                eprintln!("全選 {:.1} ms", ms(t));
                let t = std::time::Instant::now();
                hn.full_frame();
                eprintln!("全選後畫一格 {:.1} ms", ms(t));
                for (name, op) in [("複製", 1), ("複製 Markdown 原文", 2)] {
                    CLIPBOARD.lock().unwrap().clear();
                    let t = std::time::Instant::now();
                    if !hn.ctl.select_act(0, op) { continue; }
                    let blocked = ms(t);
                    while CLIPBOARD.lock().unwrap().is_empty() && ms(t) < 20_000.0 { hn.wait(1) }
                    eprintln!("{name}：介面卡 {blocked:.1} ms、進剪貼簿 {:.1} ms、{} 位元組", ms(t), CLIPBOARD.lock().unwrap().len());
                }
            }
            // 量測：開檔到畫完、之後每次切分頁（含重新解析與整個畫面重畫）
            "--bench-switch" => for round in 0..next.and_then(|s| s.parse().ok()).unwrap_or(10) {
                let n = slint::Model::row_count(&hn.ui.get_tabs()) as i32;
                let t = std::time::Instant::now();
                hn.ctl.switch((hn.ui.get_active() + 1) % n.max(1));
                let load = t.elapsed();
                hn.full_frame();
                eprintln!("switch {round}: load {:.1} ms, load+frame {:.1} ms", load.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0);
                hn.wait(100);
            },
            "--shot" => if let Some(p) = next { hn.png(p)? },
            // 量測：JSON 解析完後全部展開、全部收合各花多久（含重畫一次）
            "--bench-json" => {
                let rss = || std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmRSS:").map(|v| v.trim().to_string()))).unwrap_or_default();
                while !hn.ui.get_json_error().is_empty() || slint::Model::row_count(&*hn.ctl.json[0]) == 0 { hn.wait(20) }
                eprintln!("loaded: rows {} rss {}", slint::Model::row_count(&*hn.ctl.json[0]), rss());
                for (name, op) in [("全部展開", 3), ("全部收合", 4), ("全部展開", 3)] {
                    let t = std::time::Instant::now();
                    hn.ctl.json_act(0, op, 0);
                    hn.full_frame();
                    eprintln!("{name}: {:.1} ms rows {} rss {}", t.elapsed().as_secs_f64() * 1000.0, slint::Model::row_count(&*hn.ctl.json[0]), rss());
                }
                for round in 0..3 { let t = std::time::Instant::now(); hn.press(Key::End); hn.press(Key::Home); eprintln!("end/home {round}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0 - 800.0); }
            }
            _ => {}
        }
        i += 1;
    }
    hn.png(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 離屏事件：Ctrl＋滾輪縮放、PageDown、分頁切換、Ctrl+W、主題切換。Slint 平台一個行程只能設一次，所以全放在同一個測試
    #[test]
    fn events() {
        let dir = std::env::temp_dir().join(format!("mdview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.md"), dir.join("b.md"));
        let long: String = (0..200).map(|i| format!("## 標題 {i}\n\n段落文字 {i}\n\n")).collect();
        std::fs::write(&a, &long).unwrap();
        std::fs::write(&b, "# B\n").unwrap();
        let mut hn = Harness::new(800, 600, 1.0, dir.join("data"), vec![a.clone(), b.clone()]).unwrap();
        hn.wait(300);
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), 2);
        assert_eq!(hn.ui.get_active(), 1, "最後開的分頁在前面");
        // 分頁切換：Ctrl+Tab 回到第一個，Ctrl+Shift+Tab 再回來
        hn.chord(false, Key::Tab);
        assert_eq!(hn.ui.get_active(), 0);
        hn.chord(true, Key::Tab);
        assert_eq!(hn.ui.get_active(), 1);
        hn.chord(false, Key::Tab);
        // PageDown 會捲、Home 回頂
        assert_eq!(hn.ui.get_scroll_y(), 0.0);
        hn.press(Key::PageDown);
        assert!(hn.ui.get_scroll_y() < -100.0, "PageDown 沒捲：{}", hn.ui.get_scroll_y());
        hn.press(Key::Home);
        assert_eq!(hn.ui.get_scroll_y(), 0.0);
        // 縮放
        hn.ui.invoke_zoom_wheel(1.0);
        assert!((hn.ui.get_zoom() - 1.1).abs() < 1e-4);
        hn.chord(false, "0");
        assert!((hn.ui.get_zoom() - 1.0).abs() < 1e-4);
        // 閱讀設定面板：標題列按鈕開、步進器和兩段切換有作用、點外面和 Esc 都能關
        hn.click(800.0 - 192.0, 18.0);
        assert!(hn.ui.get_settings_open(), "開面板");
        let size = hn.ui.global::<crate::Theme>().get_reading_size();
        hn.click(634.0, 203.0);
        assert_eq!(hn.ui.global::<crate::Theme>().get_reading_size(), size + 1.0, "字級加一");
        hn.click(586.0, 167.0);
        assert!(!hn.ui.global::<crate::Theme>().get_use_serif(), "切到無襯線");
        assert!(hn.ui.get_settings_open(), "點面板裡面不關");
        hn.click(100.0, 400.0);
        assert!(!hn.ui.get_settings_open(), "點外面關");
        hn.click(800.0 - 192.0, 18.0);
        hn.press(Key::Escape);
        assert!(!hn.ui.get_settings_open(), "Esc 關");
        // 主題切換
        let before = hn.ui.global::<crate::Theme>().get_dark();
        hn.chord(true, "L");
        assert_ne!(hn.ui.global::<crate::Theme>().get_dark(), before);
        // 切換分頁時前一頁的捲動位置會記住：捲到下面、切走、切回來
        hn.press(Key::End);
        let y = hn.ui.get_scroll_y();
        assert!(y < -1000.0);
        hn.chord(false, Key::Tab);
        hn.wait(100);
        hn.chord(false, Key::Tab);
        hn.wait(300);
        assert!((hn.ui.get_scroll_y() - y).abs() < 2.0, "切回來沒回到原位：{} ≠ {}", hn.ui.get_scroll_y(), y);
        // 點分頁切換、點 × 關閉（座標：第一個分頁在左上角）
        let was = hn.ui.get_active();
        hn.click(80.0, 18.0);
        assert_eq!(hn.ui.get_active(), 0, "點第一個分頁（原本 {was}）");
        // Ctrl+W 關掉目前分頁、Ctrl+Shift+T 重開
        hn.chord(false, "w");
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), 1);
        hn.chord(true, "T");
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), 2);
        // 重開的分頁排在最後，且是目前分頁（a.md）
        assert_eq!(hn.ui.get_active(), 1);
        // 外部改檔：自動重新載入、保持捲動位置
        hn.press(Key::End);
        let y = hn.ui.get_scroll_y();
        let mut text = long.clone(); text.push_str("\n新增的最後一段\n");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&a, text).unwrap();
        assert!(hn.ctl.check_reload());
        hn.wait(300);
        assert!(hn.ui.get_scroll_y() < y + 5.0 && hn.ui.get_scroll_y() < -1000.0, "重新載入後捲動位置跑掉：{}", hn.ui.get_scroll_y());
        // 自己畫的標題列：最小化、放大／還原、關閉（800 寬，按鈕各 46）
        hn.click(800.0 - 115.0, 18.0);
        assert!(hn.ui.window().is_minimized(), "最小化");
        hn.ui.window().set_minimized(false);
        hn.click(800.0 - 69.0, 18.0);
        assert!(hn.ui.window().is_maximized() && hn.ui.get_maximized_now(), "放大");
        hn.click(800.0 - 69.0, 18.0);
        assert!(!hn.ui.window().is_maximized() && !hn.ui.get_maximized_now(), "還原");
        // 「＋」在分頁後面；點分頁的 × 關掉
        let n = slint::Model::row_count(&hn.ui.get_tabs());
        hn.click(36.0 + 204.0 * n as f32 - 14.0, 18.0);
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), n - 1, "× 關閉分頁");
        hn.chord(true, "T");
        hn.click(800.0 - 23.0, 18.0);
        hn.wait(100);
        assert!(hn.ctl.st.borrow().hidden, "關閉鈕走到關視窗的回呼");
        hn.ctl.reveal(Vec::new());
        hn.wait(300);
        // 長文件分段載入：第一個畫面只有前面一段，之後補滿
        let big = dir.join("big.md");
        let text: String = (0..3000).map(|i| format!("## 大 {i}\n\n段落 {i}\n\n")).collect();
        std::fs::write(&big, &text).unwrap();
        hn.ctl.open_paths(vec![big.clone()]);
        let head = slint::Model::row_count(&hn.ui.get_blocks());
        assert!(head > 10 && head < 2000, "第一段 {head}");
        hn.wait(800);
        assert!(!crate::loader::pending(hn.ctl.slot(0)));
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), 6000);
        // 捲到很下面、切走再切回來：位置還在
        hn.press(Key::End);
        hn.press(Key::PageUp);
        let y = hn.ui.get_scroll_y();
        assert!(y < -20000.0, "{y}");
        hn.chord(false, Key::Tab);
        hn.chord(true, Key::Tab);
        hn.wait(500);
        assert!((hn.ui.get_scroll_y() - y).abs() < -y * 0.01, "長文件切回來：{} ≠ {y}", hn.ui.get_scroll_y());
        // 關視窗留在背景：目前分頁的內容留著，叫出來不用重讀
        assert!(hn.ctl.close_window());
        hn.ui.hide().unwrap();
        hn.wait(100);
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), 6000);
        hn.ctl.save_session();
        hn.ctl.reveal(Vec::new());
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), 6000, "叫出來當下就有內容");
        hn.wait(800);
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), 6000);
        assert!(hn.ui.get_scroll_y() < -20000.0, "叫回來位置：{}", hn.ui.get_scroll_y());
        // 藏著的時候交來新檔案
        assert!(hn.ctl.close_window());
        hn.ui.hide().unwrap();
        hn.wait(100);
        hn.ctl.reveal(vec![b.clone()]);
        hn.wait(200);
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), 1);
        hn.ctl.close(hn.ui.get_active());
        hn.ctl.open_paths(vec![b.clone()]);
        hn.ctl.close(hn.ui.get_active());
        hn.ctl.save_session();
        let s: crate::state::Session = crate::state::load(&dir.join("data/session.json"));
        assert_eq!(s.tabs.len(), 2);
        json_events(&mut hn, &dir);
        search_events(&mut hn, &dir);
        split_events(&mut hn, &dir);
        count_events(&mut hn, &dir);
        select_events(&mut hn, &dir);
        json_select_events(&mut hn, &dir);
        language_events(&mut hn, &dir);
        window_events(&mut hn, &dir);
        drag_back_events(&mut hn, &dir);
        tab_bar_events(&mut hn, &dir);
        takeover_events(&mut hn, &dir);
    }

    /// 比較新的建置啟動：常駐的收到請求先存工作階段再結束；新的照紀錄還原、開帶來的檔案。放最後（它把視窗全換掉）
    fn takeover_events(hn: &mut Harness, dir: &std::path::Path) {
        use crate::handover::Build;
        use crate::instance::{self, Instance};
        use crate::windows;
        let data = hn.ctl.shared.dir.clone();
        for c in windows::all().into_iter().filter(|c| c.id != hn.ctl.id) { windows::remove(c.id); }
        let (kept, new) = (dir.join("t-kept.md"), dir.join("t-new.md"));
        std::fs::write(&kept, "# kept\n").unwrap();
        std::fs::write(&new, "# new\n").unwrap();
        hn.ctl.open_paths(vec![kept.clone()]);
        let before = names(&hn.ctl);

        let Instance::Primary(mut guard) = instance::acquire(&data, &[], false) else { panic!("應該是主執行個體") };
        let old = Build { built: 0, ..Build::this() };
        instance::listen(guard.listener.take(), old, |_| panic!("要接手，不是交檔"), || instance::on_ui_thread(windows::quit));
        let _ = std::fs::remove_file(data.join("session.json"));
        let (d, files) = (data.clone(), vec![new.clone()]);
        let starting = std::thread::spawn(move || instance::acquire_as(&d, &files, false, &Build::this, &|_, _| Err("不該從外面結束".into())));
        // 常駐端：處理結束的請求（存好紀錄），結束時放鎖
        for _ in 0..100 { if data.join("session.json").exists() { break; } hn.wait(20); }
        assert!(data.join("session.json").exists(), "結束前存了工作階段");
        drop(guard);
        let Instance::Primary(guard) = starting.join().unwrap() else { panic!("應該接手") };
        assert_eq!(guard.replaced, Some(Some(env!("CARGO_PKG_VERSION").to_string())));

        windows::remove(hn.ctl.id);
        let ui = AppWindow::new().unwrap();
        let ctl = crate::app::setup(&ui, data, vec![new.clone()]);
        ctl.announce_takeover(guard.replaced.clone().unwrap());
        let mut want = before;
        want.push("t-new.md".into());
        assert_eq!(names(&ctl), want, "紀錄裡的分頁加上帶來的檔案");
        assert_eq!(shown(&ctl), "t-new.md");
        assert!(ui.get_status().contains("已換成新版") && ui.get_status().contains(env!("CARGO_PKG_VERSION")), "{}", ui.get_status());
        ctl.announce_takeover(None);
        assert_eq!(ui.get_status(), "已換成新版（舊版已結束）");
    }

    fn names(c: &crate::app::Ctl) -> Vec<String> {
        c.st.borrow().tabs.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }
    fn shown(c: &crate::app::Ctl) -> String {
        let at = c.st.borrow().active;
        at.map(|i| names(c)[i].clone()).unwrap_or_default()
    }
    /// 分頁很多：縮到一個下限就改成捲動、滑過顯示完整檔名、一次關掉其他／左邊／右邊
    fn tab_bar_events(hn: &mut Harness, dir: &std::path::Path) {
        let ctl = crate::windows::recent().unwrap();
        hn.focus(&ctl);
        close_all(hn);
        let files: Vec<_> = (0..20).map(|i| { let p = dir.join(format!("第{i}份很長的檔名.md")); std::fs::write(&p, format!("# {i}\n")).unwrap(); p }).collect();
        let name = |i: usize| format!("第{i}份很長的檔名.md");
        hn.ctl.open_paths(files.clone());
        hn.wait(300);
        assert_eq!(hn.ui.get_tab_step(), 92.0, "不會再縮");
        let step = 92.0;
        let room = 800.0 - 36.0 - 206.0 - 32.0 - 48.0;
        assert_eq!(hn.ui.get_active(), 19);
        assert!((hn.ui.get_tab_offset() - (20.0 * step - room)).abs() < 1.0, "最後一個捲進來：{}", hn.ui.get_tab_offset());
        // 滾輪捲回最左邊，點到的是看到的那個
        hn.scroll(200.0, 18.0, 5000.0);
        assert_eq!(hn.ui.get_tab_offset(), 0.0);
        hn.scroll(200.0, 18.0, -step);
        assert_eq!(hn.ui.get_tab_offset(), step);
        hn.click(36.0 + step + 20.0, 18.0);
        hn.wait(100);
        assert_eq!(hn.ui.get_active(), 2);
        // 滑過停一下：完整檔名；滑到隔壁直接換；離開就收掉
        hn.hover(36.0 + 20.0, 18.0);
        assert!(!hn.ui.get_tab_tip());
        hn.wait(600);
        assert!(hn.ui.get_tab_tip());
        assert_eq!(hn.ui.get_hover_file(), name(1).as_str());
        for i in [2, 3, 2, 1] {
            hn.hover(36.0 + (i - 1) as f32 * step + 20.0, 18.0);
            hn.wait(50);
            assert_eq!((hn.ui.get_hover_file().as_str(), hn.ui.get_tab_tip()), (name(i).as_str(), true));
        }
        hn.hover(300.0, 300.0);
        hn.wait(50);
        assert!(!hn.ui.get_tab_tip() && hn.ui.get_hover_file().is_empty());

        // 左邊、右邊：目前的分頁還在就不動；全部救得回來
        hn.ctl.tab_act(1, 8);
        hn.wait(100);
        assert_eq!((names(&hn.ctl).len(), shown(&hn.ctl)), (19, name(2)));
        hn.ctl.tab_act(5, 9);
        hn.wait(100);
        assert_eq!((names(&hn.ctl), shown(&hn.ctl)), ((1..=6).map(name).collect(), name(2)));
        assert!(hn.ui.get_tab_offset() <= 6.0 * step - room + 1.0, "不會停在空白的地方：{}", hn.ui.get_tab_offset());
        for _ in 0..13 { hn.ctl.reopen(); }
        assert_eq!(names(&hn.ctl), (1..20).map(name).collect::<Vec<_>>(), "照原本的順序回來");
        // 目前的分頁在要關的那邊：換到點的那個
        hn.ctl.tab_act(3, 9);
        hn.wait(100);
        assert_eq!((names(&hn.ctl), shown(&hn.ctl)), ((1..=4).map(name).collect(), name(4)));
        // 左右分割：一欄的分頁要關、另一欄留著
        hn.ctl.switch(0);
        hn.ctl.open_split(Some(2), crate::columns::RIGHT);
        hn.wait(100);
        assert_eq!(shown(&hn.ctl), name(3));
        hn.ctl.tab_act(1, 9);
        hn.wait(100);
        assert_eq!((names(&hn.ctl), shown(&hn.ctl), hn.ui.get_split()), (vec![name(1), name(2)], name(1), false));
        // 兩欄都留著就不收
        hn.ctl.reopen();
        hn.ctl.switch(1);
        hn.ctl.open_split(Some(2), crate::columns::RIGHT);
        hn.ctl.tab_act(1, 8);
        hn.wait(100);
        assert_eq!((names(&hn.ctl), hn.ui.get_split()), (vec![name(2), name(3)], true));
        // 從選單點「關閉其他分頁」
        // 按在 × 上也開得出來（窄分頁上它佔了一大塊）
        hn.hover(36.0 + 20.0, 18.0);
        hn.press_button(36.0 + 200.0 - 14.0, 18.0, slint::platform::PointerEventButton::Right);
        hn.wait(50);
        assert!(hn.ui.get_menu_open());
        // 選單：4 內距、五項加一條線（9）、再一條線和「關閉」
        hn.click(36.0 + 200.0 + 40.0, 18.0 + 4.0 + 5.0 * 28.0 + 9.0 + 9.0 + 28.0 + 14.0);
        hn.wait(100);
        assert_eq!((names(&hn.ctl), hn.ui.get_split(), hn.ui.get_menu_open()), (vec![name(2)], false, false));
    }

    /// 分頁列上第 `i` 個分頁的左半部（避開 ×）
    fn tab_x(hn: &Harness, i: usize) -> f32 { 36.0 + i as f32 * hn.ui.get_tab_step() + 40.0 }

    /// 多視窗：分頁搬到新視窗、拖曳排序和拖出去、設定共用、交檔、紀錄存讀、關視窗和常駐
    fn window_events(hn: &mut Harness, dir: &std::path::Path) {
        use crate::windows;
        while slint::Model::row_count(&hn.ui.get_tabs()) > 0 { hn.ctl.close(0); }
        let first = hn.ctl.clone();
        let md = dir.join("w-long.md");
        std::fs::write(&md, (0..200).map(|i| format!("## 視窗 {i}\n\n段落 {i}\n\n")).collect::<String>()).unwrap();
        let json = dir.join("w.json");
        std::fs::write(&json, r#"{"alpha":{"x":1,"y":2},"beta":{"needle":[1,2,3]},"gamma":"needle"}"#).unwrap();
        let other = dir.join("w-other.md");
        std::fs::write(&other, "# other\n").unwrap();
        hn.ctl.open_paths(vec![md.clone(), json.clone(), other.clone()]);
        hn.wait(300);
        assert_eq!(windows::all().len(), 1);

        // 右鍵「在新視窗開啟」：JSON 的展開狀態、搜尋字帶過去
        hn.ctl.switch(1);
        hn.wait(300);
        hn.ctl.json_act(0, 0, 1);
        hn.wait(50);
        let rows = |c: &crate::app::Ctl| slint::Model::row_count(&*c.json[0]);
        let collapsed = rows(&hn.ctl);
        hn.chord(false, "f");
        for c in "needle".chars() { hn.type_text(c) }
        hn.wait(300);
        let count = hn.ui.get_find_count();
        let collapsed_after_find = rows(&hn.ctl);
        assert!(collapsed <= collapsed_after_find);
        hn.ctl.tab_act(1, 5);
        hn.wait(500);
        assert_eq!(windows::all().len(), 2);
        let second = windows::recent().unwrap();
        assert_ne!(second.id, first.id, "新視窗是最後用過的");
        assert_eq!(names(&first), ["w-long.md", "w-other.md"]);
        assert_eq!(names(&second), ["w.json"]);
        assert_eq!(shown(&second), "w.json");
        assert!(!first.find[0].borrow().open, "原視窗那一欄的搜尋列收掉");
        hn.focus(&second);
        hn.wait(300);
        assert_eq!(rows(&second), collapsed_after_find, "收合狀態");
        assert!(hn.ui.get_find_open());
        assert_eq!((hn.ui.get_find_text().as_str(), hn.ui.get_find_count()), ("needle", count));
        // 只有一個分頁：不能再拿出去，拖它是移動視窗
        second.tab_act(0, 5);
        hn.wait(100);
        assert_eq!(windows::all().len(), 2);
        let x = tab_x(hn, 0);
        hn.drag_hold(x, 18.0, x + 50.0, 300.0);
        hn.release_at(x + 50.0, 300.0);
        assert_eq!((windows::all().len(), names(&second).len()), (2, 1));

        // Markdown 的捲動位置帶過去
        hn.focus(&first);
        first.switch(0);
        hn.wait(500);
        hn.press(Key::PageDown);
        hn.press(Key::PageDown);
        let y = hn.ui.get_scroll_y();
        assert!(y < -500.0, "{y}");
        first.tab_act(0, 5);
        hn.wait(500);
        let third = windows::recent().unwrap();
        assert_eq!((names(&first), names(&third)), (vec!["w-other.md".to_string()], vec!["w-long.md".to_string()]));
        assert_eq!(shown(&first), "w-other.md");
        hn.focus(&third);
        hn.wait(500);
        assert!((hn.ui.get_scroll_y() - y).abs() < 2.0, "{} ≠ {y}", hn.ui.get_scroll_y());

        // 交檔進最後用過的視窗
        let extra: Vec<_> = ["w-1.md", "w-2.md"].iter().map(|n| { let p = dir.join(n); std::fs::write(&p, "x\n").unwrap(); p }).collect();
        hn.focus(&second);
        windows::reveal(vec![extra[0].clone()]);
        hn.wait(200);
        assert_eq!(names(&second), ["w.json", "w-1.md"]);
        hn.focus(&first);
        windows::reveal(vec![extra[1].clone()]);
        hn.wait(200);
        assert_eq!(names(&first), ["w-other.md", "w-2.md"]);
        assert_eq!(names(&third), ["w-long.md"]);

        // 拖曳重新排序：目前分頁跟著它自己走
        first.open_paths(vec![md.clone()]);
        hn.wait(300);
        assert_eq!(names(&first), ["w-other.md", "w-2.md", "w-long.md"]);
        let (x0, x2) = (tab_x(hn, 0), tab_x(hn, 2));
        hn.drag_hold(x0, 18.0, x2, 20.0);
        assert_eq!((hn.ui.get_drag_tab(), hn.ui.get_drag_to(), hn.ui.get_drag_out()), (0, 2, false));
        hn.release_at(x2, 20.0);
        assert_eq!(names(&first), ["w-2.md", "w-long.md", "w-other.md"]);
        assert_eq!((shown(&first).as_str(), hn.ui.get_drag_tab(), windows::all().len()), ("w-long.md", -1, 3));
        // 拖得不夠遠：不開新視窗，順序不變
        hn.drag_hold(x0, 18.0, x0, 60.0);
        assert_eq!((hn.ui.get_drag_tab(), hn.ui.get_drag_out()), (0, false));
        hn.release_at(x0, 60.0);
        assert_eq!((windows::all().len(), names(&first).len()), (3, 3));
        // 手抖一兩個像素還是點
        hn.drag_hold(x0, 18.0, x0 + 3.0, 19.0);
        hn.release_at(x0 + 3.0, 19.0);
        assert_eq!(shown(&first), "w-2.md");
        // 夠遠：開新視窗
        hn.drag_hold(x0, 18.0, x0 + 20.0, 700.0);
        assert!(hn.ui.get_drag_out() && !hn.ui.get_drag_hint().is_empty());
        hn.release_at(x0 + 20.0, 700.0);
        hn.wait(300);
        assert_eq!(windows::all().len(), 4);
        let fourth = windows::recent().unwrap();
        assert_eq!((names(&first), names(&fourth)), (vec!["w-long.md".to_string(), "w-other.md".to_string()], vec!["w-2.md".to_string()]));
        assert!(!hn.ui.get_drag_out() && hn.ui.get_drag_tab() == -1);
        // 併進別的視窗；原視窗至少兩個分頁才會從分頁列拖出去
        windows::move_into(&first, 1, &fourth, 0);
        hn.wait(300);
        assert_eq!((names(&first), names(&fourth)), (vec!["w-long.md".to_string()], vec!["w-other.md".to_string(), "w-2.md".to_string()]));
        assert_eq!(shown(&fourth), "w-other.md");
        // 右欄的分頁拿出去：原視窗回單欄
        fourth.tab_act(1, 1);
        hn.wait(300);
        assert!(fourth.st.borrow().split);
        fourth.tab_act(1, 5);
        hn.wait(300);
        assert!(!fourth.st.borrow().split);
        let fifth = windows::recent().unwrap();
        assert_eq!((names(&fourth), names(&fifth)), (vec!["w-other.md".to_string()], vec!["w-2.md".to_string()]));

        // 閱讀設定、語言：一個視窗改，全部跟著
        hn.focus(&first);
        hn.ui.global::<crate::Theme>().set_choice(1);
        hn.ui.set_zoom(1.5);
        first.save_settings();
        for c in windows::all() { let ui = c.ui().unwrap(); assert_eq!((ui.global::<crate::Theme>().get_choice(), ui.get_zoom()), (1, 1.5)); }
        first.pick_language(1);
        hn.wait(200);
        for c in windows::all() { assert_eq!(c.ui().unwrap().get_language(), 1); }
        first.pick_language(0);
        hn.ui.global::<crate::Theme>().set_choice(0);
        hn.ui.set_zoom(1.0);
        first.save_settings();

        // 關一個視窗只丟它自己
        assert!(fifth.close_window());
        hn.wait(100);
        assert!(windows::get(fifth.id).is_none());
        assert_eq!(windows::all().len(), 4);

        // 紀錄：每個視窗一份，最後用過的在最前面；照紀錄把其他視窗開回來
        hn.focus(&second);
        hn.focus(&first);
        first.save_session();
        let file: crate::state::SessionFile = crate::state::load(&dir.join("data/session.json"));
        let tabs = |s: &crate::state::Session| s.tabs.iter().map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(tabs(&file.first), names(&first));
        assert_eq!(file.more.len(), 3);
        assert_eq!(tabs(&file.more[0]), names(&second));
        assert!(file.first.window.is_some() && file.more.iter().all(|s| s.window.is_some()));
        let closing: Vec<usize> = windows::all().iter().map(|c| c.id).filter(|&id| id != first.id).collect();
        for id in closing { windows::remove(id); }
        assert_eq!(windows::all().len(), 1);
        *first.shared.pending.borrow_mut() = file.more.clone();
        windows::open_pending(&first.shared.clone(), first.id);
        hn.wait(500);
        assert_eq!(windows::all().len(), 4);
        assert_eq!(windows::recent().unwrap().id, first.id);
        let again: Vec<_> = windows::by_recency().iter().skip(1).map(|c| names(c)).collect();
        assert_eq!(again, file.more.iter().map(tabs).collect::<Vec<_>>());

        // 關到剩一個：常駐藏起來；再叫出來分頁還在
        let others: Vec<_> = windows::all().into_iter().filter(|c| c.id != first.id).collect();
        // 連著關（工作列「關閉所有視窗」）：中間不等事件處理
        for c in others { assert!(c.close_window()); }
        assert_eq!(windows::all().len(), 1);
        let kept = names(&first);
        assert!(first.close_window());
        hn.ui.hide().unwrap();
        hn.wait(100);
        assert!(first.st.borrow().hidden && windows::all().len() == 1);
        windows::reveal(Vec::new());
        hn.wait(300);
        assert!(!first.st.borrow().hidden);
        assert_eq!(names(&first), kept);
        assert!(slint::Model::row_count(&hn.ui.get_blocks()) > 0);
    }

    /// 拖出去的視窗（只有一個分頁）整個拖回來：游標在看得到的分頁列上放開就併進去、原視窗關掉；
    /// 來回一趟捲動、JSON 展開、搜尋字都在
    fn drag_back_events(hn: &mut Harness, dir: &std::path::Path) {
        use crate::state::Rect;
        use crate::windows::{self, Seen};
        let a = windows::recent().unwrap();
        for c in windows::all() { if c.id != a.id { windows::remove(c.id); } }
        hn.focus(&a);
        while slint::Model::row_count(&hn.ui.get_tabs()) > 0 { a.close(0); }
        let files: Vec<_> = ["b-1.md", "b.json", "b-3.md"].iter().map(|n| dir.join(n)).collect();
        std::fs::write(&files[0], (0..200).map(|i| format!("## 回來 {i}\n\n段落 {i}\n\n")).collect::<String>()).unwrap();
        std::fs::write(&files[1], r#"{"alpha":{"x":1,"y":2},"beta":{"needle":[1,2,3]},"gamma":"needle"}"#).unwrap();
        std::fs::write(&files[2], "# three\n").unwrap();
        a.open_paths(files.clone());
        hn.wait(300);
        a.switch(1);
        hn.wait(300);
        a.json_act(0, 0, 1);
        hn.chord(false, "f");
        for c in "needle".chars() { hn.type_text(c) }
        hn.wait(300);
        let rows = |c: &crate::app::Ctl| slint::Model::row_count(&*c.json[0]);
        let before = (rows(&a), hn.ui.get_find_count());

        a.tab_act(1, 5);
        hn.wait(500);
        let b = windows::recent().unwrap();
        assert_eq!((names(&a), names(&b)), (vec!["b-1.md".to_string(), "b-3.md".to_string()], vec!["b.json".to_string()]));
        hn.focus(&b);
        hn.wait(300);
        let step = a.ui().unwrap().get_tab_step();
        // 假的螢幕：A 在 (0,0)，B 拖著走、蓋在游標下面
        let seen = |id: Option<usize>, x, y, w, h| Seen { id, rect: Rect { x, y, w, h }, scale: 1.0 };
        let place = |p: (i32, i32), covered: Option<Seen>| {
            let mut v = vec![seen(Some(b.id), p.0 - 80, p.1 - 18, 800, 600)];
            v.extend(covered);
            v.push(seen(Some(a.id), 0, 0, 800, 600));
            windows::pretend_screen(Some(v));
        };
        // 插在兩個分頁中間
        let on_bar = ((36.0 + step * 1.1) as i32, 18);
        let at = |c: &crate::app::Ctl| c.ui().unwrap().get_drop_at();
        place(on_bar, None);
        assert!(b.window_moving(on_bar));
        assert_eq!((at(&a), at(&b), hn.ui.get_drag_hint().is_empty()), (1, -1, false));
        // 離開分頁列、被別的程式蓋住：標示收掉，放開只是移動
        for (p, covered) in [((on_bar.0, 200), None), ((2000, 18), None), (on_bar, Some(seen(None, 0, 0, 500, 400)))] {
            place(p, covered);
            assert!(!b.window_moving(p), "{p:?}");
            assert_eq!((at(&a), hn.ui.get_drag_hint().is_empty()), (-1, true));
            b.window_moved(Some(p));
            hn.wait(100);
            assert_eq!((windows::all().len(), names(&a).len(), names(&b).len()), (2, 2, 1));
        }
        // Esc 取消：停在分頁列上也不併
        place(on_bar, None);
        assert!(b.window_moving(on_bar));
        b.window_moved(None);
        hn.wait(100);
        assert_eq!((windows::all().len(), at(&a)), (2, -1));
        // 放開在分頁列上：併進去、插在標示的位置、B 整個關掉
        assert!(b.window_moving(on_bar));
        b.window_moved(Some(on_bar));
        hn.wait(500);
        assert!(windows::get(b.id).is_none(), "原視窗關掉，不是藏起來");
        assert_eq!(windows::all().len(), 1);
        assert_eq!(names(&a), ["b-1.md", "b.json", "b-3.md"]);
        assert_eq!((shown(&a).as_str(), at(&a)), ("b.json", -1));
        windows::pretend_screen(None);
        hn.focus(&a);
        hn.wait(300);
        assert_eq!((rows(&a), hn.ui.get_find_count()), before, "JSON 展開和搜尋回到 A 還在");
        assert_eq!(hn.ui.get_find_text(), "needle");
        let file: crate::state::SessionFile = crate::state::load(&dir.join("data/session.json"));
        assert_eq!((file.first.tabs.len(), file.more.len()), (3, 0));

        // 捲動位置也走一趟 A→B→A
        a.switch(0);
        hn.wait(500);
        hn.press(Key::PageDown);
        hn.press(Key::PageDown);
        let y = hn.ui.get_scroll_y();
        assert!(y < -500.0, "{y}");
        a.tab_act(0, 5);
        hn.wait(500);
        let c = windows::recent().unwrap();
        hn.focus(&c);
        hn.wait(500);
        let front = (40, 18);
        windows::pretend_screen(Some(vec![seen(Some(c.id), 0, 0, 800, 600), seen(Some(a.id), 0, 0, 800, 600)]));
        c.window_moved(Some(front));
        hn.wait(500);
        assert!(windows::get(c.id).is_none());
        assert_eq!(names(&a), ["b-1.md", "b.json", "b-3.md"]);
        windows::pretend_screen(None);
        hn.focus(&a);
        hn.wait(500);
        assert_eq!(shown(&a), "b-1.md");
        assert!((hn.ui.get_scroll_y() - y).abs() < 2.0, "{} ≠ {y}", hn.ui.get_scroll_y());

        // 多個分頁的視窗：整個移動不會併；把分頁拖出去、經過別的視窗的分頁列時那邊也標出位置
        a.tab_act(2, 5);
        hn.wait(500);
        let d = windows::recent().unwrap();
        hn.focus(&a);
        hn.wait(300);
        let (from, over) = (tab_x(hn, 0), (900.0 + 36.0 + 5.0, 110.0));
        windows::pretend_screen(Some(vec![seen(Some(a.id), 0, 0, 800, 600), seen(Some(d.id), 900, 100, 800, 600)]));
        assert!(!a.window_moving((936, 110)), "兩個分頁的視窗");
        a.window_moved(Some((936, 110)));
        hn.wait(100);
        assert_eq!(windows::all().len(), 2);
        hn.drag_hold(from, 18.0, over.0, over.1);
        assert_eq!((at(&d), at(&a), hn.ui.get_drag_out()), (0, -1, true));
        hn.release_at(over.0, over.1);
        hn.wait(300);
        assert_eq!((at(&d), names(&a), names(&d)), (-1, vec!["b.json".to_string()], vec!["b-1.md".to_string(), "b-3.md".to_string()]));
        windows::pretend_screen(None);
    }

    /// 狀態列字數：md 背景算好出現、選取、改檔重算；JSON 節點數
    /// 閱讀設定裡切語言：馬上換、程式組出來的字也跟著、寫進設定檔
    fn language_events(hn: &mut Harness, dir: &std::path::Path) {
        use crate::i18n::Lang;
        let md = dir.join("lang.md");
        std::fs::write(&md, "word\n").unwrap();
        hn.ctl.open_paths(vec![md]);
        hn.wait(300);
        assert_eq!(hn.ui.get_count(), "共 1 字");
        assert_eq!(hn.ui.get_win_title(), "lang.md - MD 閱讀器");
        hn.click(800.0 - 192.0, 18.0);
        // 語言那排四格：第二格 English
        hn.click(495.0, 94.0);
        hn.wait(300);
        assert_eq!(crate::i18n::current(), Lang::En);
        assert!(hn.ui.get_settings_open(), "切語言面板不關");
        assert_eq!(hn.ui.get_language(), 1);
        assert_eq!(hn.ui.get_count(), "1 word");
        assert_eq!(hn.ui.get_win_title(), "lang.md - MD Viewer");
        let saved: crate::state::Settings = crate::state::load(&dir.join("data").join("settings.json"));
        assert_eq!(saved.language.as_deref(), Some("en"));
        // JSON 的項數、格式錯誤的訊息
        let bad = dir.join("lang.json");
        std::fs::write(&bad, "{\"a\": }").unwrap();
        hn.ctl.open_paths(vec![bad]);
        hn.wait(300);
        assert!(hn.ui.get_json_error().starts_with("Line 1, column 7: expected a value"), "{}", hn.ui.get_json_error());
        for (n, start) in [(2, "1 行 7 列"), (3, "1행 7열"), (0, "第 1 行第 7 欄")] {
            hn.ctl.pick_language(n);
            hn.wait(300);
            assert!(hn.ui.get_json_error().starts_with(start), "{}", hn.ui.get_json_error());
        }
        assert_eq!(crate::i18n::current(), Lang::Zh);
        hn.ui.set_settings_open(false);
    }

    fn count_events(hn: &mut Harness, dir: &std::path::Path) {
        while slint::Model::row_count(&hn.ui.get_tabs()) > 0 { hn.ctl.close(0); }
        hn.wait(50);
        assert_eq!(hn.ui.get_count(), "");
        let md = dir.join("count.md");
        std::fs::write(&md, "one two three\n\n四五\n").unwrap();
        hn.ctl.open_paths(vec![md.clone()]);
        let until = |hn: &mut Harness, want: &str| { for _ in 0..100 { if hn.ui.get_count() == want { break; } hn.wait(20); } assert_eq!(hn.ui.get_count(), want); };
        until(hn, "共 5 字");
        assert_eq!(hn.ui.get_count_values(), "5\n15\n13\n2");
        // 在第一段上拖曳選取，點空白處就取消
        hn.drag(33.0, 68.0, 600.0, 68.0);
        assert_eq!(hn.ui.get_count(), "選取 3 字 / 共 5 字");
        hn.click(300.0, 400.0);
        assert_eq!(hn.ui.get_count(), "共 5 字");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&md, "只剩四個\n").unwrap();
        assert!(hn.ctl.check_reload());
        until(hn, "共 4 字");
        let j = dir.join("count.json");
        std::fs::write(&j, r#"{"a":[1,2,3]}"#).unwrap();
        hn.ctl.open_paths(vec![j]);
        until(hn, "5 個節點 · 13 B");
    }

    /// 剪貼簿的內容。Windows 上放進去的是 CRLF（見 `select::platform_newlines`），這裡換回 LF 再比
    fn clip() -> String { super::CLIPBOARD.lock().unwrap().replace("\r\n", "\n") }
    fn close_all(hn: &mut Harness) { while slint::Model::row_count(&hn.ui.get_tabs()) > 0 { hn.ctl.close(0); } hn.wait(50); }
    /// 第 `c` 欄畫面上某一段的範圍
    fn rect(hn: &Harness, c: usize, item: u32, part: u32) -> (f32, f32, f32, f32) {
        hn.ctl.text_rect(c, item, part).unwrap_or_else(|| panic!("畫面上沒有 {item}/{part}"))
    }
    /// 從 (item, part) 的開頭拖到 (item2, part2) 的結尾
    fn drag_over(hn: &mut Harness, a: (u32, u32), z: (u32, u32)) {
        let (from, to) = (rect(hn, 0, a.0, a.1), rect(hn, 0, z.0, z.1));
        hn.wait(600);
        hn.drag(from.0 + 0.5, from.1 + 8.0, (to.0 + to.2 - 2.0).min(760.0), to.1 + to.3 - 4.0);
    }
    fn copied(hn: &mut Harness) -> String { super::CLIPBOARD.lock().unwrap().clear(); hn.chord(false, "c"); clip() }
    fn copied_source(hn: &mut Harness) -> String { super::CLIPBOARD.lock().unwrap().clear(); hn.chord(true, "C"); clip() }
    fn kind(hn: &Harness, i: usize) -> i32 { slint::Model::row_data(&hn.ui.get_blocks(), i).map_or(-1, |b| b.kind) }

    /// md 的框選、複製、複製 Markdown 原文、原文模式
    fn select_events(hn: &mut Harness, dir: &std::path::Path) {
        close_all(hn);
        let md = dir.join("sel.md");
        let source = "# 標題\n\n**bold** 後面的字。\n\n- 甲項\n- 乙項\n\n```\nlet a = 1;\nlet b = 2;\n```\n\n| 欄一 | 欄二 |\n|---|---|\n| 一 | 二 |\n\n[另一份](sel2.md) 尾。\n";
        std::fs::write(&md, source).unwrap();
        std::fs::write(dir.join("sel2.md"), "# 另一份\n").unwrap();
        hn.ctl.open_paths(vec![md.clone()]);
        hn.wait(300);

        // 段落 → 清單 → 程式碼
        drag_over(hn, (1, 0), (4, 0));
        assert_eq!(copied(hn), "bold 後面的字。\n\n• 甲項\n• 乙項\n\nlet a = 1;\nlet b = 2;");
        assert_eq!(copied_source(hn), "**bold** 後面的字。\n\n- 甲項\n- 乙項\n\n```\nlet a = 1;\nlet b = 2;\n```");
        assert!(hn.ui.get_count().starts_with("選取 "), "{}", hn.ui.get_count());
        let spanning = hn.ui.get_count();
        // Esc 取消；沒有選取時 Ctrl+C 不動剪貼簿
        hn.press(Key::Escape);
        assert_eq!(copied(hn), "");
        assert!(hn.ui.get_count() != spanning && !hn.ui.get_count().starts_with("選取"), "{}", hn.ui.get_count());

        // 雙擊一個詞：原文帶格式符號；三擊整段
        let p = rect(hn, 0, 1, 0);
        hn.multi_click(p.0 + 10.0, p.1 + 8.0, 2);
        assert_eq!(copied(hn), "bold");
        assert_eq!(copied_source(hn), "**bold**");
        assert_eq!(hn.ui.get_count(), "選取 1 字 / 共 27 字");
        hn.multi_click(p.0 + 10.0, p.1 + 8.0, 3);
        assert_eq!(copied(hn), "bold 後面的字。");
        assert_eq!(copied_source(hn), "**bold** 後面的字。");
        // Shift＋點延伸到下面的清單
        let item = rect(hn, 0, 3, 0);
        hn.wait(600);
        hn.click(p.0 + 0.5, p.1 + 8.0);
        hn.shift_click(item.0 + item.2.min(700.0) - 2.0, item.1 + 8.0);
        assert_eq!(copied(hn), "bold 後面的字。\n\n• 甲項\n• 乙項");

        // 表格：同列 Tab、換列換行；原文擴大成整個表格
        drag_over(hn, (5, 0), (5, 3));
        assert_eq!(copied(hn), "欄一\t欄二\n一\t二");
        assert_eq!(copied_source(hn), "| 欄一 | 欄二 |\n|---|---|\n| 一 | 二 |");
        drag_over(hn, (5, 2), (5, 2));
        assert_eq!(copied(hn), "一");
        assert_eq!(copied_source(hn), "| 欄一 | 欄二 |\n|---|---|\n| 一 | 二 |");

        // 全選：複製整份；原文一字不差
        hn.chord(false, "a");
        assert_eq!(copied(hn), "標題\n\nbold 後面的字。\n\n• 甲項\n• 乙項\n\nlet a = 1;\nlet b = 2;\n\n欄一\t欄二\n一\t二\n\n另一份 尾。");
        assert_eq!(copied_source(hn), source);
        assert_eq!(hn.ui.get_count(), "選取 27 字 / 共 27 字");

        // 右鍵：有選取、沒選取
        let h = rect(hn, 0, 0, 0);
        hn.press_button(h.0 + 5.0, h.1 + 5.0, PointerEventButton::Right);
        assert!(hn.ui.get_menu_open());
        assert_eq!(hn.ui.get_menu_selection(), 1);
        hn.press(Key::Escape);
        hn.press(Key::Escape);
        hn.press_button(h.0 + 5.0, h.1 + 5.0, PointerEventButton::Right);
        assert_eq!((hn.ui.get_menu_open(), hn.ui.get_menu_selection()), (true, 0));
        // 第二項：複製整份 Markdown 原文
        super::CLIPBOARD.lock().unwrap().clear();
        hn.click(h.0 + 40.0, h.1 + 5.0 + 46.0);
        assert_eq!(clip(), source);

        // 按著拖過連結是選取、不開連結；原地點一下照樣開
        let link = rect(hn, 0, 6, 0);
        hn.wait(600);
        hn.drag(link.0 + 8.0, link.1 + 8.0, link.0 + 30.0, link.1 + 8.0);
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), 1, "拖曳不能開連結");
        assert!(!copied(hn).is_empty());
        hn.wait(600);
        hn.click(link.0 + 8.0, link.1 + 8.0);
        hn.wait(200);
        assert_eq!(slint::Model::row_count(&hn.ui.get_tabs()), 2, "點連結");

        // 長文件：選取捲出畫面再回來還在
        close_all(hn);
        let long = dir.join("sellong.md");
        let text: String = (0..300).map(|i| format!("段落 {i}\n\n")).collect();
        std::fs::write(&long, &text).unwrap();
        hn.ctl.open_paths(vec![long]);
        hn.wait(500);
        drag_over(hn, (0, 0), (2, 0));
        let first = "段落 0\n\n段落 1\n\n段落 2";
        assert_eq!(copied(hn), first);
        hn.press(Key::End);
        hn.wait(200);
        hn.press(Key::Home);
        hn.wait(200);
        assert_eq!(copied(hn), first);
        // Ctrl+F 帶單行選取
        drag_over(hn, (1, 0), (1, 0));
        hn.chord(false, "f");
        assert_eq!(hn.ui.get_find_text(), "段落 1");
        hn.press(Key::Escape);
        hn.press(Key::Escape);
        // 拖到下緣外會自己捲
        let p = rect(hn, 0, 0, 0);
        hn.wait(600);
        hn.drag_hold(p.0 + 0.5, p.1 + 8.0, p.0 + 200.0, 640.0);
        hn.wait(600);
        assert!(hn.ui.get_scroll_y() < -300.0, "自動捲動：{}", hn.ui.get_scroll_y());
        hn.release_at(p.0 + 200.0, 640.0);
        let got = copied(hn);
        assert!(got.starts_with("段落 0\n\n") && got.contains("段落 20\n\n"), "{}", &got[got.len().saturating_sub(60)..]);

        // 原文模式：Ctrl+U、行號、位置接得上、再切回來
        hn.press(Key::Home);
        hn.press(Key::Escape);
        hn.press(Key::PageDown);
        hn.press(Key::PageDown);
        hn.wait(200);
        let top = hn.ctl.top_item(&hn.ui, 0).unwrap();
        assert!(top > 5);
        hn.chord(false, "u");
        hn.wait(200);
        assert!(hn.ui.get_source_on() && hn.ui.get_can_source());
        assert_eq!(kind(hn, 0), crate::preview::SOURCE);
        assert_eq!(slint::Model::row_count(&hn.ui.get_blocks()), text.lines().count());
        let line = hn.ctl.top_item(&hn.ui, 0).unwrap();
        assert!(line.abs_diff(top * 2) <= 2, "預覽第 {top} 塊 → 原文第 {line} 行");
        // 原文裡框選、複製就是原文
        drag_over(hn, (line as u32 + 2, 0), (line as u32 + 4, 0));
        let got = copied(hn);
        assert_eq!(got.matches('\n').count(), 2, "{got:?}");
        assert!(text.contains(&got));
        hn.chord(false, "a");
        assert_eq!(copied(hn), text.strip_suffix('\n').unwrap(), "最後的換行不算一行");
        // 字數照預覽
        assert!(hn.ui.get_count().contains("共 900 字") || hn.ui.get_count().contains("900"), "{}", hn.ui.get_count());
        hn.press(Key::Escape);
        // 搜尋
        hn.chord(false, "f");
        for ch in "299".chars() { hn.type_text(ch); }
        hn.wait(500);
        hn.press(Key::Return);
        hn.wait(300);
        assert_eq!(hn.ui.get_find_count(), "1/1");
        assert!(hn.ui.get_scroll_y() < -1000.0);
        hn.press(Key::Escape);
        // 工作階段記得
        hn.ctl.save_session();
        let s: crate::state::Session = crate::state::load(&dir.join("data/session.json"));
        assert_eq!(s.tabs[0].raw, 1);
        hn.press(Key::Home);
        hn.wait(100);
        hn.chord(false, "u");
        hn.wait(200);
        assert!(!hn.ui.get_source_on() && kind(hn, 0) == crate::preview::PARAGRAPH);
        // 分頁右鍵「在右側開原文」
        hn.ctl.tab_act(0, 2);
        hn.wait(300);
        assert!(hn.ui.get_split());
        assert_eq!(slint::Model::row_data(&hn.ui.get_r_blocks(), 0).unwrap().kind, crate::preview::SOURCE);
        assert_eq!(kind(hn, 0), crate::preview::PARAGRAPH);
        // 兩欄各自選取，Ctrl+C 複製有焦點的那一欄
        let (l, r) = (rect(hn, 0, 0, 0), rect(hn, 1, 2, 0));
        hn.wait(600);
        hn.multi_click(l.0 + 5.0, l.1 + 8.0, 3);
        assert_eq!(copied(hn), "段落 0");
        hn.multi_click(r.0 + 5.0, r.1 + 8.0, 3);
        assert_eq!(copied(hn), "段落 1");
        hn.click(l.0 + 700.0_f32.min(l.2 - 2.0).min(300.0), 500.0);
        hn.ctl.split_act(5);
        hn.wait(100);
    }

    /// JSON 原文和樹的框選
    fn json_select_events(hn: &mut Harness, dir: &std::path::Path) {
        close_all(hn);
        let long = "長".repeat(150);
        let text = format!("{{\"a\":{{\"x\":1,\"y\":[1,2,3]}},\"b\":\"hello world\",\"c\":true,\"long\":\"{long}\"}}\n");
        let j = dir.join("sel.json");
        std::fs::write(&j, &text).unwrap();
        hn.ctl.open_paths(vec![j]);
        hn.wait(300);
        let rows = |hn: &Harness| slint::Model::row_count(&*hn.ctl.json[0]);
        let value = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap_or_else(|e| panic!("{e}: {s}"));
        let whole = value(&text);
        // 列：0 { 、1 a、2 x、3 y、4 b、5 c、6 long
        assert_eq!(rows(hn), 7);
        let drag = |hn: &mut Harness, a: (u32, u32), z: (u32, u32)| {
            let (from, to) = (rect(hn, 0, a.0, a.1), rect(hn, 0, z.0, z.1));
            hn.wait(600);
            hn.drag(from.0 + 0.5, from.1 + from.3 / 2.0, (to.0 + to.2 - 1.0).min(760.0), to.1 + to.3 / 2.0);
        };
        // 一列裡的一部分：純文字
        let v = rect(hn, 0, 4, 1);
        hn.wait(600);
        hn.drag(v.0 + 10.0, v.1 + v.3 / 2.0, v.0 + 45.0, v.1 + v.3 / 2.0);
        let part = copied(hn);
        assert!(!part.is_empty() && "\"hello world\"".contains(&part) && part.len() < 10, "{part:?}");
        assert_eq!(rows(hn), 7);
        // 兩個同層屬性
        drag(hn, (4, 0), (5, 1));
        let got = copied(hn);
        assert_eq!(got, "{\n  \"b\": \"hello world\",\n  \"c\": true\n}");
        // 收合的容器開頭列＋下一列：整個容器
        let y = rect(hn, 0, 3, 0);
        assert_eq!(rows(hn), 7);
        drag(hn, (3, 0), (4, 1));
        let got = value(&copied(hn));
        assert_eq!(got, serde_json::json!({ "a": { "y": [1, 2, 3] }, "b": "hello world" }), "跨層");
        // 原地按下放開照樣展開
        hn.wait(600);
        hn.click(y.0 + 2.0, y.1 + y.3 / 2.0);
        assert_eq!(rows(hn), 10);
        // 陣列元素：4、5、6 是 y 的三個元素
        drag(hn, (4, 1), (5, 1));
        let got = copied(hn);
        assert_eq!(value(&got), serde_json::json!([1, 2]), "{got}");
        assert!(got.contains('\n'));
        // 容器開頭列帶整個容器
        drag(hn, (1, 0), (2, 1));
        assert_eq!(value(&copied(hn)), serde_json::json!({ "a": whole["a"] }));
        // 右鍵：跨列選取多「複製」「複製為純文字」
        drag(hn, (7, 0), (8, 1));
        let r = rect(hn, 0, 7, 0);
        hn.press_button(r.0 + 2.0, r.1 + r.3 / 2.0, PointerEventButton::Right);
        assert_eq!((hn.ui.get_menu_open(), hn.ui.get_menu_selection()), (true, 2));
        super::CLIPBOARD.lock().unwrap().clear();
        hn.click(r.0 + 40.0, r.1 + r.3 / 2.0 + 46.0);
        assert_eq!(clip(), "b: \"hello world\"\nc: true");
        // 全選樹：整份
        hn.chord(false, "a");
        assert_eq!(value(&copied(hn)), whole);

        // 原文（照檔案原樣，格式化關）：折行切開的接回去
        hn.ctl.json_act(0, 6, 0);
        hn.wait(200);
        for formatted in [None, Some(())] {
            if formatted.is_some() { hn.ctl.json_act(0, 26, 0); hn.wait(300); }
            hn.chord(false, "a");
            let all = copied(hn);
            if hn.ui.get_json_formatted() {
                assert_eq!(value(&all), whole);
                assert!(all.lines().any(|l| l.contains(&long)), "長字串沒有被折行切開");
            } else {
                assert_eq!(all, text);
            }
            // 跨折行的列拖曳：沒有多出來的換行
            let n = rows(hn) as u32;
            let first = (0..n).find(|&i| hn.ctl.json[0].text_of(i, 0).is_some_and(|t| t.contains("長"))).unwrap();
            drag(hn, (first, 0), (first + 1, 0));
            let got = copied(hn);
            assert!(!got.contains('\n') && got.contains("長長"), "{got:?}");
        }
        close_all(hn);
    }

    /// 左右分割：開關、焦點欄點分頁、分隔線、同步捲動與展開、差異、同一個檔案的樹和原文
    fn split_events(hn: &mut Harness, dir: &std::path::Path) {
        use std::sync::Arc;
        let close_all = |hn: &mut Harness| { while slint::Model::row_count(&hn.ui.get_tabs()) > 0 { hn.ctl.close(0); } hn.wait(50); };
        close_all(hn);
        let write = |name: &str, text: String| { let p = dir.join(name); std::fs::write(&p, text).unwrap(); p };
        let long = write("l1.md", (0..200).map(|i| format!("## 左 {i}\n\n段落 {i}\n\n")).collect());
        let short = write("l2.md", (0..80).map(|i| format!("## 右 {i}\n\n段落 {i}\n\n")).collect());
        hn.ctl.open_paths(vec![long, short]);
        hn.wait(500);
        let shown = |hn: &Harness, i: usize| slint::Model::row_data(&hn.ui.get_tabs(), i).unwrap().shown;
        // 開關：Ctrl+\ 開成兩欄、右欄同一個分頁、焦點在右
        hn.chord(false, "\\");
        assert!(hn.ui.get_split() && hn.ui.get_has_right());
        assert_eq!((hn.ui.get_focus_col(), shown(hn, 0), shown(hn, 1)), (1, 0, 3));
        // 有焦點的那一欄點分頁
        hn.click(80.0, 18.0);
        hn.wait(500);
        assert_eq!((shown(hn, 0), shown(hn, 1)), (2, 1));
        hn.click(100.0, 300.0);
        assert_eq!((hn.ui.get_focus_col(), hn.ui.get_active()), (0, 1), "按左欄就換焦點");
        // md 兩欄照比例同步捲動
        hn.press(Key::End);
        hn.wait(300);
        let max = |content: f32, view: f32| content - view;
        let r = max(hn.ui.get_r_content_height(), hn.ui.get_r_viewport_height());
        assert!(hn.ui.get_scroll_y() < -1000.0 && (-hn.ui.get_r_scroll_y() - r).abs() < r * 0.05, "{} / {r}", hn.ui.get_r_scroll_y());
        hn.ctl.split_act(1);
        let before = hn.ui.get_r_scroll_y();
        hn.press(Key::Home);
        assert_eq!(hn.ui.get_r_scroll_y(), before, "同步關掉就各捲各的");
        hn.ctl.split_act(1);
        // 分隔線：拖、最小 240、雙擊各半、比例會存
        let drag = |hn: &mut Harness, from: f32, to: f32| {
            let at = |x: f32| LogicalPosition::new(x, 300.0);
            hn.window.dispatch_event(WindowEvent::PointerMoved { position: at(from) });
            hn.window.dispatch_event(WindowEvent::PointerPressed { position: at(from), button: PointerEventButton::Left });
            hn.window.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
            hn.window.dispatch_event(WindowEvent::PointerReleased { position: at(to), button: PointerEventButton::Left });
            hn.wait(50);
        };
        drag(hn, 400.0, 500.0);
        assert!((hn.ui.get_col_width() - 500.0).abs() < 3.0, "{}", hn.ui.get_col_width());
        drag(hn, hn.ui.get_col_width(), 790.0);
        assert!((hn.ui.get_col_width() - 560.0).abs() < 3.0, "右欄最小 240：{}", hn.ui.get_col_width());
        drag(hn, hn.ui.get_col_width(), 320.0);
        hn.ctl.save_session();
        let s: crate::state::Session = crate::state::load(&dir.join("data/session.json"));
        assert!(s.split && (s.ratio - 0.4).abs() < 0.01 && s.active == 1 && s.other == 0, "{s:?}");
        hn.wait(600);
        let x = hn.ui.get_col_width();
        hn.click(x, 300.0);
        hn.click(x, 300.0);
        assert!((hn.ui.get_col_width() - 400.0).abs() < 3.0, "雙擊各半：{}", hn.ui.get_col_width());
        // 再按一次回到單欄，留下有焦點那一欄的
        hn.click(600.0, 300.0);
        hn.chord(false, "\\");
        hn.wait(300);
        assert!(!hn.ui.get_split());
        assert_eq!((hn.ui.get_active(), shown(hn, 0)), (0, 0));
        assert_eq!(slint::Model::row_count(&hn.ui.get_r_blocks()), 0, "右欄的內容丟掉");
        close_all(hn);

        // 兩份 JSON：展開同步、差異
        let one = write("o.json", r#"{"a":{"b":1,"c":{"d":2}},"gone":true,"arr":[1,2,3]}"#.into());
        let two = write("t.json", r#"{"a":{"b":9,"c":{"d":2}},"arr":[1,2],"new":0}"#.into());
        hn.ctl.open_paths(vec![two, one]);
        hn.wait(200);
        hn.ctl.tab_act(0, 1);
        hn.wait(300);
        let rows = |hn: &Harness, c: usize| slint::Model::row_count(&*hn.ctl.json[c]);
        let row = |hn: &Harness, c: usize, i: usize| slint::Model::row_data(&*hn.ctl.json[c], i).unwrap();
        assert!(hn.ui.get_split() && hn.ui.get_can_diff());
        assert_eq!((rows(hn, 0), rows(hn, 1)), (9, 8));
        let h = hn.ui.get_json_row_h();
        let y = move |i: usize| 68.0 + h * (i as f32 + 0.5);
        hn.click(150.0, y(3));
        assert_eq!((rows(hn, 0), rows(hn, 1)), (10, 9), "另一欄同一路徑跟著展開");
        hn.ctl.split_act(2);
        hn.wait(100);
        assert!(hn.ui.get_diff_on());
        assert_eq!(hn.ui.get_diff_count(), "4 處");
        assert_eq!((row(hn, 0, 2).tint, row(hn, 1, 2).tint), (2, 2), "值改");
        assert_eq!(row(hn, 0, 5).tint, 4, "只有左邊");
        assert_eq!(row(hn, 1, 8).tint, 3, "只有右邊");
        hn.press(Key::F7);
        assert_eq!(hn.ui.get_diff_count(), "1/4");
        assert_eq!((hn.ui.get_json_current(), hn.ui.get_r_json_current()), (2, 2));
        hn.press(Key::F7);
        assert_eq!((hn.ui.get_diff_count().as_str(), hn.ui.get_json_current()), ("2/4", 5));
        hn.click(150.0, y(1));
        assert!(row(hn, 0, 1).dot && row(hn, 1, 1).dot, "收合的節點裡有差異");
        hn.ctl.split_act(2);
        assert_eq!(row(hn, 0, 1).tint, 0);
        close_all(hn);
        assert!(!hn.ui.get_split(), "分頁關光回到單欄");

        // 同一個壓成一行的 JSON：左樹右原文，共用一次解析
        let line = write("line.json", r#"{"name":"x","items":[{"id":1},{"id":2}]}"#.into());
        hn.ctl.open_paths(vec![line]);
        hn.wait(200);
        hn.ctl.json_act(0, 25, 0);
        hn.wait(300);
        assert!(hn.ui.get_split() && hn.ui.get_r_json_raw() && !hn.ui.get_json_raw() && hn.ui.get_r_json_formatted());
        assert!(Arc::ptr_eq(&hn.ctl.json[0].tree().unwrap(), &hn.ctl.json[1].tree().unwrap()), "只解析一次");
        assert_eq!((rows(hn, 0), rows(hn, 1)), (5, 11));
        assert_eq!((row(hn, 1, 0).num.as_str(), row(hn, 1, 10).num.as_str()), ("1", "11"));
        assert_eq!(row(hn, 1, 7).value.trim(), r#""id": 2"#);
        // 樹點節點 → 原文標出範圍
        hn.click(150.0, y(4));
        let marked = |hn: &Harness| (0..rows(hn, 1)).filter(|&i| row(hn, 1, i).tint == 1).collect::<Vec<_>>();
        assert_eq!(marked(hn), [6, 7, 8]);
        // 原文點一下 → 樹展開到那裡並選起來
        hn.click(520.0, y(4));
        hn.wait(100);
        let cur = hn.ui.get_json_current() as usize;
        assert_eq!((row(hn, 0, cur).key.as_str(), row(hn, 0, cur).value.as_str()), ("id", "1"));
        assert_eq!(marked(hn), [4]);
        // 兩邊的搜尋各自獨立
        hn.ctl.find_act(1, 0);
        hn.ui.set_r_find_text("id".into());
        hn.ctl.find_act(1, 6);
        hn.wait(200);
        assert_eq!(hn.ui.get_r_find_count(), "1/2");
        assert!(!hn.ui.get_find_open());
        hn.ctl.find_act(1, 3);
        // 原樣
        hn.ctl.json_act(1, 26, 0);
        assert_eq!((rows(hn, 1), hn.ui.get_r_json_formatted()), (1, false));
        // 關掉右欄的分頁回到單欄
        hn.ctl.close(0);
        assert!(!hn.ui.get_split());
        close_all(hn);

        // 大檔背景解析中就分割：右欄等左欄的結果
        let big = write("shared.json", format!("[{}0]", "123456789,".repeat(200_000)));
        hn.ctl.open_paths(vec![big]);
        hn.ctl.split_act(5);
        for _ in 0..200 { if hn.ctl.json[0].loaded() && hn.ctl.json[1].loaded() { break; } hn.wait(50); }
        assert!(Arc::ptr_eq(&hn.ctl.json[0].tree().unwrap(), &hn.ctl.json[1].tree().unwrap()));
        hn.ctl.json_act(1, 6, 0);
        for _ in 0..200 { if hn.ui.get_r_json_raw() { break; } hn.wait(50); }
        assert_eq!(rows(hn, 1), 200_003);
        close_all(hn);
    }

    /// 搜尋：打字就搜、計數與循環、標示與還原、捲到命中、分頁各記各的字、JSON 收合中的命中與只顯示命中
    fn search_events(hn: &mut Harness, dir: &std::path::Path) {
        let md = dir.join("find.md");
        let mut text = String::from("# 搜尋 Needle\n\n**粗**體在這裡\n\n| 欄 | b |\n|---|---|\n| needle | 2 |\n\n```\nlet NEEDLE = 1;\n```\n\n");
        for i in 0..150 { text.push_str(&format!("填充段落 {i}\n\n")); }
        text.push_str("最後的 needle\n\n");
        for i in 0..40 { text.push_str(&format!("後面 {i}\n\n")); }
        std::fs::write(&md, text).unwrap();
        hn.ctl.open_paths(vec![md.clone()]);
        hn.wait(500);
        let count = |hn: &Harness| hn.ui.get_find_count().to_string();
        let block = |hn: &Harness, i: usize| slint::Model::row_data(&hn.ui.get_blocks(), i).unwrap();
        let plain = block(hn, 0).rich;
        hn.chord(false, "f");
        assert!(hn.ui.get_find_open());
        for c in "needle".chars() { hn.type_text(c); }
        hn.wait(200);
        assert_eq!(count(hn), "1/4", "不分大小寫：標題、表格、程式碼、最後一段");
        assert_ne!(block(hn, 0).rich, plain, "命中的區塊有標示");
        assert!(block(hn, 3).rich != slint::StyledText::from_plain_text(&block(hn, 3).text), "程式碼區塊");
        hn.press(Key::Return);
        hn.press(Key::Return);
        hn.press(Key::Return);
        assert_eq!(count(hn), "4/4");
        assert!(hn.ui.get_scroll_y() < -1000.0, "捲到後面的命中：{}", hn.ui.get_scroll_y());
        hn.press(Key::Return);
        assert_eq!(count(hn), "1/4", "最後一個再下一個回到第一個");
        assert!(hn.ui.get_scroll_y() > -100.0, "{}", hn.ui.get_scroll_y());
        hn.press(Key::F3);
        assert_eq!(count(hn), "2/4");
        let shift: slint::SharedString = Key::Shift.into();
        hn.window.dispatch_event(WindowEvent::KeyPressed { text: shift.clone() });
        hn.press(Key::Return);
        hn.press(Key::F3);
        hn.window.dispatch_event(WindowEvent::KeyReleased { text: shift });
        assert_eq!(count(hn), "4/4");
        // 區分大小寫
        hn.ctl.find_act(0, 4);
        hn.wait(100);
        assert_eq!(count(hn), "1/2");
        hn.ctl.find_act(0, 4);
        // 跨行內格式
        hn.chord(false, "a");
        for c in "粗體".chars() { hn.type_text(c); }
        hn.wait(100);
        assert_eq!(count(hn), "1/1");
        assert_eq!(block(hn, 0).rich, plain, "換了搜尋字，舊的標示拿掉");
        // 檔案改了：重搜
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let more = format!("{}\n又一個粗體\n", std::fs::read_to_string(&md).unwrap());
        std::fs::write(&md, more).unwrap();
        assert!(hn.ctl.check_reload());
        hn.wait(500);
        assert_eq!(count(hn), "1/2");
        hn.press(Key::Escape);
        assert!(!hn.ui.get_find_open());
        assert_eq!(block(hn, 0).rich, plain);
        // 關掉之後按鍵回到內文；切分頁各記各的搜尋字
        hn.press(Key::End);
        assert!(hn.ui.get_scroll_y() < -1000.0);
        let j = dir.join("find.json");
        std::fs::write(&j, r#"{"a":{"b":{"c":{"target":"x"}}},"list":[1,2,{"k":"a TARGET here"}],"z":0}"#).unwrap();
        hn.ctl.open_paths(vec![j]);
        hn.wait(200);
        let rows = |hn: &Harness| slint::Model::row_count(&*hn.ctl.json[0]);
        let row = |hn: &Harness, i: usize| slint::Model::row_data(&*hn.ctl.json[0], i).unwrap();
        let before = rows(hn);
        hn.chord(false, "f");
        assert_eq!(hn.ui.get_find_text(), "", "新分頁沒有搜尋字");
        for c in "target".chars() { hn.type_text(c); }
        hn.wait(200);
        assert_eq!(count(hn), "1/2");
        assert!(rows(hn) > before, "收合裡的命中自動展開");
        let cur = hn.ui.get_json_current() as usize;
        assert!(row(hn, cur).key_hit && row(hn, cur).key == "target", "{:?}", row(hn, cur).key);
        hn.press(Key::Return);
        assert_eq!(count(hn), "2/2");
        let cur = hn.ui.get_json_current() as usize;
        assert!(row(hn, cur).value_hit, "值也標");
        hn.ctl.find_act(0, 5);
        hn.wait(200);
        assert_eq!(rows(hn), 8, "只剩兩個命中和它們的上層");
        assert_eq!(count(hn), "1/2");
        hn.ctl.find_act(0, 5);
        hn.wait(200);
        assert_eq!(rows(hn), 11);
        hn.press(Key::Escape);
        assert!((0..rows(hn)).all(|i| !row(hn, i).key_hit && !row(hn, i).value_hit));
        // 原本的 md 分頁記得自己的字
        hn.chord(true, Key::Tab);
        hn.wait(200);
        hn.chord(false, "f");
        assert_eq!(hn.ui.get_find_text(), "粗體");
        hn.press(Key::Escape);
    }

    /// JSON 分頁：點列收合展開、鍵盤、右鍵選單複製、Alt＋點、切分頁和改檔保留展開、原文、錯誤、大檔背景解析
    fn json_events(hn: &mut Harness, dir: &std::path::Path) {
        let j = dir.join("d.json");
        std::fs::write(&j, r#"{"a":{"b":{"c":1}},"list":[10,20],"s":"x\"y"}"#).unwrap();
        hn.ctl.open_paths(vec![j.clone()]);
        hn.wait(200);
        let rows = |hn: &Harness| slint::Model::row_count(&*hn.ctl.json[0]);
        let h = hn.ui.get_json_row_h();
        let y = move |i: usize| 68.0 + h * (i as f32 + 0.5);
        assert!(hn.ui.get_is_json());
        assert_eq!(rows(hn), 7, "預設展開兩層");
        hn.click(300.0, y(3));
        assert_eq!((rows(hn), hn.ui.get_json_current()), (5, 3), "點列收合");
        hn.click(300.0, y(3));
        assert_eq!(rows(hn), 7);
        hn.press(Key::DownArrow);
        assert_eq!(hn.ui.get_json_current(), 4);
        hn.press(Key::LeftArrow);
        assert_eq!(hn.ui.get_json_current(), 3, "← 回父節點");
        hn.press(Key::LeftArrow);
        assert_eq!(rows(hn), 5);
        hn.press(Key::RightArrow);
        assert_eq!(rows(hn), 7);
        hn.press(Key::Return);
        assert_eq!(rows(hn), 5);
        hn.press(Key::Return);
        hn.chord(false, "c");
        assert_eq!(clip(), "[\n  10,\n  20\n]");
        let raw = super::CLIPBOARD.lock().unwrap().clone();
        assert_eq!(raw.contains("\r\n"), cfg!(windows), "Windows 的剪貼簿用 CRLF：{raw:?}");
        hn.chord(true, "C");
        assert_eq!(clip(), "$.list");
        // 右鍵選單：複製值、複製整個節點
        hn.press_button(200.0, y(6), PointerEventButton::Right);
        assert!(hn.ui.get_menu_open());
        hn.click(240.0, y(6) + 46.0);
        assert!(!hn.ui.get_menu_open());
        assert_eq!(clip(), "x\"y");
        hn.press_button(200.0, y(3), PointerEventButton::Right);
        hn.click(240.0, y(3) + 74.0);
        assert_eq!(clip(), "\"list\": [\n  10,\n  20\n]");
        hn.press_button(200.0, y(3), PointerEventButton::Right);
        hn.press(Key::Escape);
        assert!(!hn.ui.get_menu_open());
        // Alt＋點：連子節點
        let alt: slint::SharedString = Key::Alt.into();
        hn.window.dispatch_event(WindowEvent::KeyPressed { text: alt.clone() });
        hn.click(300.0, y(1));
        assert_eq!(rows(hn), 6);
        hn.click(300.0, y(1));
        hn.window.dispatch_event(WindowEvent::KeyReleased { text: alt });
        assert_eq!(rows(hn), 8);
        // 切走再切回來、改檔重新載入：展開狀態還在
        hn.chord(false, Key::Tab);
        assert!(!hn.ui.get_is_json());
        assert_eq!(rows(hn), 0, "不在畫面上的不留解析結果");
        hn.chord(true, Key::Tab);
        hn.wait(100);
        assert_eq!(rows(hn), 8);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&j, r#"{"new":0,"a":{"b":{"c":1,"d":2}},"list":[10,20],"s":""}"#).unwrap();
        assert!(hn.ctl.check_reload());
        hn.wait(100);
        assert_eq!(rows(hn), 10);
        // 原文、複製全部
        hn.click(712.0, 52.0);
        assert!(hn.ui.get_json_raw(), "原文");
        assert_eq!(rows(hn), 14);
        hn.click(712.0, 52.0);
        assert_eq!(rows(hn), 10);
        hn.click(762.0, 52.0);
        assert!(clip().starts_with("{\n  \"new\": 0,"), "{}", clip());
        // 格式錯誤：顯示行列，改好就回來
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&j, "{\n  \"a\": ,\n}").unwrap();
        assert!(hn.ctl.check_reload());
        assert!(hn.ui.get_json_error().starts_with("第 2 行第 8 欄"), "{}", hn.ui.get_json_error());
        // 大檔：背景解析
        let big = dir.join("big.json");
        std::fs::write(&big, format!("{{\"k\":[{}0]}}", "123456789,".repeat(200_000))).unwrap();
        hn.ctl.open_paths(vec![big]);
        assert!(hn.ui.get_json_parsing() && !hn.ctl.json[0].loaded());
        for _ in 0..100 { if hn.ctl.json[0].loaded() { break; } hn.wait(50); }
        assert_eq!(rows(hn), 200_003);
        assert!(!hn.ui.get_json_parsing() && hn.ui.get_json_error() == "");
        // 捲到底、切走切回來位置還在
        hn.press(Key::End);
        let at = hn.ui.get_json_scroll_y();
        assert!(at < -4_000_000.0, "{at}");
        hn.chord(false, Key::Tab);
        hn.chord(true, Key::Tab);
        for _ in 0..100 { if hn.ctl.json[0].loaded() { break; } hn.wait(50); }
        hn.wait(400);
        assert!((hn.ui.get_json_scroll_y() - at).abs() < 50.0, "{} ≠ {at}", hn.ui.get_json_scroll_y());
    }
}
