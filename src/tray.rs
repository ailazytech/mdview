//! 系統匣小圖示（常駐時才有）：左鍵開視窗，右鍵選單「開啟」「結束」。第一個畫面畫完之後才建立。

use std::cell::RefCell;

use crate::i18n::{t, Key};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const OPEN: &str = "open";
const QUIT: &str = "quit";

thread_local! { static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) }; }

fn open() { let _ = slint::invoke_from_event_loop(|| crate::windows::reveal(Vec::new())); }

fn quit() { let _ = slint::invoke_from_event_loop(crate::windows::quit); }

/// 介面語言換了：選單和提示重建
pub fn relabel() {
    if TRAY.with(|t| t.borrow_mut().take()).is_some() { set(true); }
}

/// 只在真的開著視窗的程式裡叫一次（測試、離屏截圖不建系統匣）
pub fn enable(on: bool) {
    ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
    MenuEvent::set_event_handler(Some(|e: MenuEvent| match e.id.0.as_str() { OPEN => open(), QUIT => quit(), _ => {} }));
    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e { open(); }
    }));
    set(on);
}

static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set(on: bool) {
    if !ENABLED.load(std::sync::atomic::Ordering::Relaxed) { return; }
    TRAY.with(|t| {
        if !on { *t.borrow_mut() = None; return; }
        if t.borrow().is_some() { return; }
        match build() {
            Ok(tray) => *t.borrow_mut() = Some(tray),
            Err(e) => eprintln!("{}", crate::i18n::f(Key::TrayFailed, &[&e])),
        }
    });
}

/// Windows：執行檔裡的圖示資源（icon.ico 各尺寸各自畫過），照 DPI 拿 16／20／24／32 那一張，不用縮
#[cfg(windows)]
fn icon() -> Result<Icon, Box<dyn std::error::Error>> {
    let s = crate::winicon::scaled(16);
    Ok(Icon::from_resource(crate::winicon::RESOURCE, Some((s, s)))?)
}

#[cfg(not(windows))]
fn icon() -> Result<Icon, Box<dyn std::error::Error>> {
    let img = image::load_from_memory(include_bytes!("../icon.png"))?.resize(32, 32, image::imageops::FilterType::Triangle).to_rgba8();
    let (w, h) = img.dimensions();
    Ok(Icon::from_rgba(img.into_raw(), w, h)?)
}

fn build() -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    menu.append(&MenuItem::with_id(OPEN, t(Key::TrayOpen), true, None))?;
    menu.append(&MenuItem::with_id(QUIT, t(Key::TrayQuit), true, None))?;
    Ok(TrayIconBuilder::new().with_tooltip(crate::brand::name()).with_icon(icon()?).with_menu(Box::new(menu)).with_menu_on_left_click(false).build()?)
}
