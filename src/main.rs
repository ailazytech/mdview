#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod blocks;
mod brand;
mod chunks;
mod cjk;
mod columns;
mod counts;
mod diagram;
mod formats;
mod handover;
mod i18n;
mod instance;
mod json;
mod loader;
mod offscreen;
mod perf;
mod preview;
mod resident;
mod search;
mod select;
mod shell;
mod source;
mod srcmap;
mod startup;
mod state;
mod takeover;
mod tray;
#[cfg(windows)]
mod winicon;
mod winevents;
mod windows;
mod wordcount;

slint::include_modules!();

/// `StyledText::highlighted` 的參數：位元組範圍和底色
pub type StyledMarks = Vec<(std::ops::Range<usize>, u32)>;

use std::path::PathBuf;
use std::time::Duration;
use slint::ComponentHandle;

fn main() {
    perf::start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--render") {
        if let Err(e) = offscreen::render(&args[1..]) { eprintln!("{e}"); std::process::exit(1); }
        return;
    }
    match args.first().map(String::as_str) {
        Some("--register") => return report(i18n::Key::Register, shell::register),
        Some("--unregister") => return report(i18n::Key::Unregister, shell::unregister),
        _ => {}
    }
    // 背景啟動（登入時）：不開視窗，已經有人在就什麼都不做
    let background = args.iter().any(|a| a == "--background");
    let files: Vec<PathBuf> = args.iter().filter(|a| *a != "--background").map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.into())).collect();
    let dir = state::data_dir();
    // 交路徑的行程在這裡就結束：還沒建任何介面、沒讀設定、沒載字型
    let mut guard = match instance::acquire(&dir, &files, background) {
        instance::Instance::Secondary => return perf::secondary(),
        instance::Instance::Primary(g) => g,
    };
    perf::mark("instance");
    let replaced = guard.replaced.take();
    window_attributes();
    windows::set_native(winevents::install);
    let ui = AppWindow::new().expect("window");
    perf::mark("window");
    let ctl = app::setup(&ui, dir.clone(), files);
    if let Some(old) = replaced { ctl.announce_takeover(old); }
    // 不預先載畫圖字型：沒有流程圖的文件不用付這份記憶體；有的話背景執行緒第一次畫時自己載
    let listener = guard.listener.take();
    let c = ctl.clone();
    startup::after_first_frame(move || later(&c, listener));
    if background {
        ctl.st.borrow_mut().hidden = true;
        slint::Timer::single_shot(Duration::ZERO, || { startup::first_frame_done(); for c in windows::all() { c.release(); } });
    } else {
        ui.show().expect("show");
        winevents::keep_on_screen(&ui, 0);
        // 等不到重畫事件（例如一開就最小化）也要做後面的事
        slint::Timer::single_shot(Duration::from_millis(1500), startup::first_frame_done);
    }
    // 量測用：開起來幾毫秒後當作使用者關了視窗
    if let Some(ms) = std::env::var("MDVIEW_CLOSE_AFTER").ok().and_then(|v| v.parse().ok()) {
        slint::Timer::single_shot(Duration::from_millis(ms), || {
            if let Some(c) = windows::recent() { if c.close_window() { if let Some(ui) = c.ui() { let _ = ui.hide(); } } }
        });
    }
    let _ = slint::run_event_loop_until_quit();
    drop(guard);
}

/// 命令列選項用（開視窗時由 `app::setup` 決定）
fn use_saved_language() {
    let s: state::Settings = state::load(&state::data_dir().join("settings.json"));
    i18n::set(i18n::resolve(s.language.as_deref()));
}

/// 建視窗前要先講好的 Windows 屬性：沒有系統標題列的視窗要另外要陰影；
/// 標題列（Alt+Tab）和工作列的圖示照各自的大小從圖示資源拿
fn window_attributes() {
    #[cfg(windows)]
    {
        use slint::winit_030::winit::dpi::PhysicalSize;
        use slint::winit_030::winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
        use slint::winit_030::winit::window::Icon;
        let r = slint::BackendSelector::new().with_winit_window_attributes_hook(|a| {
            let icon = |base| { let s = winicon::scaled(base); Icon::from_resource(winicon::RESOURCE, Some(PhysicalSize::new(s, s))).ok() };
            a.with_undecorated_shadow(true).with_window_icon(icon(16)).with_taskbar_icon(icon(32))
        }).select();
        if let Err(e) = r { eprintln!("{}", i18n::f(i18n::Key::ShadowFailed, &[&e])); }
    }
}

fn report(what: i18n::Key, run: fn() -> std::io::Result<()>) {
    use_saved_language();
    if let Err(e) = run() { eprintln!("{}", i18n::f(i18n::Key::CommandFailed, &[&i18n::t(what), &e])); std::process::exit(1); }
}

/// 第一個畫面之後才做：接別的行程交來的路徑、檔案監看、系統匣
fn later(ctl: &std::rc::Rc<app::Ctl>, listener: Option<instance::Listener>) {
    instance::listen(listener, handover::Build::this(), |paths| {
        let _ = slint::invoke_from_event_loop(move || windows::reveal(paths));
    }, || instance::on_ui_thread(windows::quit));
    let shared = ctl.shared.clone();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || { for c in windows::all() { c.check_reload(); } windows::save_session(&shared); });
    std::mem::forget(timer);
    tray::enable(ctl.shared.settings.borrow().resident);
    std::thread::spawn(shell::refresh);
}
