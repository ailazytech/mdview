//! 控制器：分頁、開檔、記住上次、自動重新載入、設定、連結。記憶體原則：只有畫面上的分頁（單欄一個、
//! 左右分割兩個）有解析後的內容，其餘分頁只留路徑和捲動位置，切回來再解析。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::columns::{Linked, LEFT, RIGHT};
use crate::i18n::{self, t, Key, Lang};
use crate::state::{self, Link, Session, SessionFile, Settings, TabState, WindowState};
use crate::windows::{self, Shared};
use crate::{AppWindow, Tab, Theme};

pub struct TabRec {
    pub path: PathBuf,
    /// 以下幾項兩欄各記各的（0 左、1 右）
    pub scroll: [f32; 2],
    /// 畫面上的內容是哪個時間的檔案
    pub mtime: [Option<SystemTime>; 2],
    /// JSON 分頁的展開狀態
    pub memory: [Option<crate::json::view::Memory>; 2],
    /// JSON 分頁的模式（`json::TREE`…）
    pub raw: [u8; 2],
    /// 這個分頁上次的搜尋字
    pub query: String,
}

impl TabRec {
    pub fn new(path: PathBuf, scroll: f32) -> Self { Self { path, scroll: [scroll; 2], mtime: [None; 2], memory: [None, None], raw: [0; 2], query: String::new() } }
    /// 兩欄各記的狀態：第 `from` 欄的抄到第 `to` 欄
    pub fn copy_column(&mut self, from: usize, to: usize) {
        self.scroll[to] = self.scroll[from];
        self.memory[to] = self.memory[from].clone();
        self.raw[to] = self.raw[from];
    }
    fn saved(t: TabState) -> Self { Self { scroll: [t.scroll, t.scroll_r], raw: [t.raw, t.raw_r], ..Self::new(t.path, 0.0) } }
    fn state(&self) -> TabState { TabState { path: self.path.clone(), scroll: self.scroll[LEFT], scroll_r: self.scroll[RIGHT], raw: self.raw[LEFT], raw_r: self.raw[RIGHT] } }
}

pub struct St {
    pub tabs: Vec<TabRec>,
    /// 有焦點那一欄的分頁（單欄就是畫面上的分頁）
    pub active: Option<usize>,
    /// 左右分割中：另一欄的分頁、焦點在哪一欄
    pub split: bool,
    pub other: Option<usize>,
    pub focus: usize,
    /// 兩欄連動（同步捲動、展開、樹和原文對應）
    pub linked_sync: bool,
    pub closed: Vec<TabState>,
    /// 下次載入分頁時在狀態列提示一次
    pub notice: String,
    /// 常駐中、視窗藏著（這時畫面是空的，不能拿它的捲動位置）
    pub hidden: bool,
}

impl St {
    /// 第 `c` 欄顯示的分頁
    pub fn tab_of(&self, c: usize) -> Option<usize> {
        if c == self.focus { self.active } else if self.split { self.other } else { None }
    }
}

/// 一個視窗的控制器。全部視窗共用的（設定、分頁紀錄檔）在 [`Shared`]
pub struct Ctl {
    pub id: usize,
    pub shared: Rc<Shared>,
    /// 越大越近用過
    pub used: Cell<u64>,
    /// 最後一次確定可信的視窗位置、大小
    pub geometry: Cell<Option<WindowState>>,
    pub ui: slint::Weak<AppWindow>,
    pub st: RefCell<St>,
    /// 兩欄的 JSON 列（介面的 ListView 直接讀它）
    pub json: [Rc<crate::json::Pane>; 2],
    pub find: [RefCell<crate::search::Finder>; 2],
    /// 框選
    pub select: crate::select::Select,
    pub linked: RefCell<Linked>,
    pub counts: crate::counts::Counts,
}

fn mtime(p: &Path) -> Option<SystemTime> { std::fs::metadata(p).ok().and_then(|m| m.modified().ok()) }

fn canon(p: &Path) -> PathBuf { state::plain_path(std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())) }

/// 記得幾個關掉的分頁（Ctrl+Shift+T）：一次可以關很多個，要都救得回來
const CLOSED_MAX: usize = 100;

pub fn title_of(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }

/// 路徑拆成「資料夾（含結尾分隔線）」和「檔名」，狀態列放不下時省略前者
pub fn split_path(p: &Path) -> (String, String) {
    let full = p.display().to_string();
    let file = title_of(p);
    match full.strip_suffix(&file) { Some(dir) => (dir.to_string(), file), None => (full, String::new()) }
}

/// 程式啟動：讀設定和分頁紀錄，`ui` 是最後用過的那個視窗；其他視窗排在第一個畫面之後
pub fn setup(ui: &AppWindow, dir: PathBuf, files: Vec<PathBuf>) -> Rc<Ctl> {
    let settings: Settings = state::load(&dir.join("settings.json"));
    let file: SessionFile = state::load(&dir.join("session.json"));
    let (mut sessions, missing) = file.restore();
    crate::perf::mark("settings");
    let mut first = sessions.remove(0);
    // 舊格式的紀錄沒有視窗位置：用設定裡記的
    first.window = first.window.or(settings.window);
    let shared = Rc::new(Shared::new(dir, settings, sessions));
    // 只重建要這張圖的那一欄
    crate::diagram::set_on_ready(|owners| { for c in windows::all() { for col in [LEFT, RIGHT] { if owners.contains(&crate::loader::owner(c.slot(col))) { c.load_view(col, true); } } } });
    let ctl = build(ui, shared.clone(), first, true);
    if missing > 0 { ctl.st.borrow_mut().notice = i18n::f(Key::MissingTabs, &[&missing]); }
    let n = files.len();
    ctl.open_paths(files);
    ctl.show_split();
    if n == 0 { ctl.load_all(); }
    // 開檔只換了有焦點的那一欄，另一欄照紀錄開
    else if ctl.st.borrow().split { let o = 1 - ctl.st.borrow().focus; ctl.load_view(o, false); }
    let first = ctl.id;
    crate::startup::after_first_frame(move || windows::open_pending(&shared, first));
    ctl
}

/// 照一份分頁紀錄把一個視窗的控制器建起來、接好介面（還沒載入內容、還沒顯示）。
/// `paper`＝第一個視窗：紙張顏色（全部視窗共用）由它決定
pub fn build(ui: &AppWindow, shared: Rc<Shared>, session: Session, paper: bool) -> Rc<Ctl> {
    let tabs: Vec<TabRec> = session.tabs.into_iter().map(TabRec::saved).collect();
    let split = session.split && !tabs.is_empty();
    let focus = if split { session.focus.min(1) } else { LEFT };
    let (left, right) = ((!tabs.is_empty()).then_some(session.active.min(tabs.len().saturating_sub(1))), split.then(|| session.other.min(tabs.len().saturating_sub(1))));
    let (active, other) = if focus == RIGHT { (right, left) } else { (left, right) };
    let ctl = Rc::new(Ctl {
        id: windows::next_id(),
        shared,
        used: Cell::new(0),
        geometry: Cell::new(session.window),
        ui: ui.as_weak(),
        json: Default::default(),
        find: Default::default(),
        select: Default::default(),
        linked: Default::default(),
        counts: Default::default(),
        st: RefCell::new(St {
            tabs,
            active,
            split,
            other,
            focus,
            linked_sync: session.sync,
            closed: Vec::new(),
            notice: String::new(),
            hidden: false,
        }),
    });
    ui.set_split_ratio(session.ratio.clamp(0.1, 0.9));
    ui.set_sync_on(session.sync);
    ctl.apply_language(ui);
    ctl.apply_settings(ui);
    if paper { ctl.apply_paper(ui); }
    for c in [LEFT, RIGHT] {
        let col = ctl.col(ui, c);
        col.set_blocks(ModelRc::new(crate::blocks::BlockModel::default()));
        col.set_json_rows(ModelRc::from(ctl.json[c].clone()));
    }
    wire(ui, &ctl);
    windows::register(ui, &ctl);
    ctl
}

fn wire(ui: &AppWindow, ctl: &Rc<Ctl>) {
    let c = ctl.clone(); ui.on_open_files(move || c.pick());
    let c = ctl.clone(); ui.on_switch_tab(move |i| { c.switch(i); });
    let c = ctl.clone(); ui.on_close_tab(move |i| c.close(i));
    let c = ctl.clone(); ui.on_reopen_tab(move || c.reopen());
    let c = ctl.clone(); ui.on_json_act(move |col, op, n| c.json_act(col as usize, op, n));
    let c = ctl.clone(); ui.on_raw_click(move |col, row, cell| c.raw_click(col as usize, row, cell));
    let c = ctl.clone(); ui.on_find_act(move |col, op| c.find_act(col as usize, op));
    let c = ctl.clone(); ui.on_select_act(move |col, op| c.select_act(col as usize, op));
    let c = ctl.clone(); ui.on_no_select(move || c.cancel_drag());
    let c = ctl.clone(); ui.on_link(move |col, l| c.link(col as usize, &l));
    let c = ctl.clone(); ui.on_scrolled(move |col| c.scrolled(col as usize));
    let c = ctl.clone(); ui.on_split_act(move |op| c.split_act(op));
    let c = ctl.clone(); ui.on_tab_act(move |tab, op| c.tab_act(tab, op));
    let c = ctl.clone(); ui.on_tab_drag(move |tab, x, y, dx, phase| c.tab_drag(tab, x, y, dx, phase));
    let c = ctl.clone(); ui.on_save_settings(move || c.save_settings());
    let c = ctl.clone(); ui.on_zoom_changed(move || c.save_settings());
    let c = ctl.clone(); ui.on_startup_changed(move || { if let Some(ui) = c.ui() { c.startup_changed(&ui); } });
    let c = ctl.clone(); ui.on_register_shell(move || {
        let m = match crate::shell::register() { Ok(()) => t(Key::Registered).to_string(), Err(e) => i18n::f(Key::RegisterFailed, &[&e]) };
        c.set_status(&m);
    });
    let c = ctl.clone(); ui.on_pick_language(move |n| c.pick_language(n));
    let c = ctl.clone(); ui.on_quit_app(move || c.quit());
    // 紙張顏色全部視窗共用，只有第一個發現的看得到「有變」：它讓每個視窗重畫
    let c = ctl.clone(); ui.on_paper_changed(move || { if let Some(ui) = c.ui() { if c.apply_paper(&ui) { for c in windows::all() { c.reload_view(true); } } } });
}

impl Ctl {
    pub fn ui(&self) -> Option<AppWindow> { self.ui.upgrade() }

    /// 哪個視窗的哪一欄
    pub fn slot(&self, c: usize) -> usize { self.id * 2 + c }

    /// 畫面上的欄全部載入內容
    pub fn load_all(&self) {
        self.show_split();
        self.refresh_tabs();
        self.load_view(LEFT, false);
        if self.st.borrow().split { self.load_view(RIGHT, false); }
    }

    /// 照設定（沒選過就跟系統）決定介面語言：打包好的翻譯、介面字型、視窗標題
    fn apply_language(&self, ui: &AppWindow) {
        let lang = i18n::resolve(self.shared.settings.borrow().language.as_deref());
        i18n::set(lang);
        if let Err(e) = slint::select_bundled_translation(lang.bundle()) { eprintln!("translation: {e}"); }
        let theme = ui.global::<Theme>();
        theme.set_ui_font(i18n::ui_font(lang).into());
        // 工具列按鈕要多寬才放得下，跟著語言
        theme.set_label_scale(match lang { Lang::Zh => 1.0, Lang::En | Lang::Ko => 1.12, Lang::Ja => 1.28 });
        ui.set_language(lang as i32);
        ui.set_win_title(crate::brand::name().into());
    }

    /// 閱讀設定裡選了語言：每個視窗馬上換，畫面上由程式組出來的字重做一遍
    pub fn pick_language(&self, n: i32) {
        let Some(&lang) = usize::try_from(n).ok().and_then(|n| Lang::ALL.get(n)) else { return };
        self.shared.settings.borrow_mut().language = Some(lang.code().to_string());
        self.shared.save_settings();
        if lang == i18n::current() { return; }
        let all = windows::all();
        for c in &all { c.remember_scroll(); }
        crate::diagram::forget_errors();
        for c in &all {
            let Some(ui) = c.ui() else { continue };
            c.apply_language(&ui);
            c.set_status("");
            c.reload_view(true);
            c.show_title();
        }
        crate::tray::relabel();
        std::thread::spawn(crate::shell::rename);
    }

    /// 把共用的設定放到這個視窗上
    pub fn apply_settings(&self, ui: &AppWindow) {
        let s = self.shared.settings.borrow().clone();
        let t = ui.global::<Theme>();
        t.set_choice(s.dark.map_or(-1, i32::from));
        // 各平台的預設字型
        #[cfg(windows)]
        { t.set_sans("Microsoft JhengHei UI".into()); t.set_serif("PMingLiU".into()); t.set_mono("Consolas".into()); }
        #[cfg(target_os = "macos")]
        { t.set_sans("PingFang TC".into()); t.set_serif("Songti TC".into()); t.set_mono("Menlo".into()); }
        t.set_use_serif(s.serif);
        t.set_reading_size(s.font_size.clamp(12.0, 28.0));
        t.set_reading_lh(s.line_height.clamp(1.2, 2.4));
        ui.set_zoom(s.zoom.clamp(0.5, 3.0));
        ui.set_resident(s.resident);
        ui.set_autostart(s.autostart);
        ui.set_is_windows(cfg!(windows));
    }

    /// 紙張顏色換了：流程圖、刪除線、擴充格式跟著；有變回傳 true
    pub fn apply_paper(&self, ui: &AppWindow) -> bool {
        let t = ui.global::<Theme>();
        let (fg, bg, p) = (t.get_fg(), t.get_bg(), t.get_primary());
        let a = crate::formats::set_dark(t.get_dark());
        let b = crate::diagram::set_paper(fg, bg, &[p, fg, t.get_muted_fg()]);
        let c = crate::preview::set_strike_color(fg, bg);
        a || b || c
    }

    /// 這個視窗改了閱讀設定：存起來，其他視窗跟著換
    pub fn save_settings(&self) {
        let Some(ui) = self.ui() else { return };
        {
            let t = ui.global::<Theme>();
            let mut s = self.shared.settings.borrow_mut();
            // 沒按過切換就維持「跟系統」
            s.dark = (t.get_choice() >= 0).then(|| t.get_choice() == 1);
            s.serif = t.get_use_serif();
            s.font_size = t.get_reading_size();
            s.line_height = t.get_reading_lh();
            s.zoom = ui.get_zoom();
        }
        self.shared.save_settings();
        let changed = self.apply_paper(&ui);
        let all = windows::all();
        for c in all.iter().filter(|c| c.id != self.id) { if let Some(ui) = c.ui() { c.apply_settings(&ui); } }
        if changed { for c in &all { c.reload_view(true); } }
    }

    /// 全部視窗的分頁紀錄寫出去
    pub fn save_session(&self) { windows::save_session(&self.shared); }

    /// 這個視窗現在要記的東西
    pub fn session(&self) -> Option<Session> {
        let ui = self.ui()?;
        self.remember_scroll();
        crate::winevents::remember_geometry(&ui, self);
        let st = self.st.borrow();
        Some(Session {
            tabs: st.tabs.iter().map(TabRec::state).collect(),
            active: st.tab_of(LEFT).unwrap_or(0),
            split: st.split,
            other: st.tab_of(RIGHT).unwrap_or(0),
            focus: st.focus,
            ratio: ui.get_split_ratio(),
            sync: st.linked_sync,
            window: self.geometry.get(),
        })
    }

    pub fn remember_scroll(&self) {
        let Some(ui) = self.ui() else { return };
        let mut st = self.st.borrow_mut();
        if st.hidden { return; }
        for c in [LEFT, RIGHT] {
            if let Some(i) = st.tab_of(c) { if let Some(t) = st.tabs.get_mut(i) { t.scroll[c] = -self.col(&ui, c).view_y(); } }
        }
    }

    pub fn pick(&self) {
        let files = rfd::FileDialog::new().set_title(t(Key::OpenDialogTitle)).add_filter(t(Key::FileFilter), &["md", "markdown", "txt", "json"]).pick_files().unwrap_or_default();
        self.open_paths(files);
    }

    pub fn open_paths(&self, files: Vec<PathBuf>) {
        let mut last = None;
        for f in files {
            if !f.is_file() { self.set_status(&i18n::f(Key::NotFound, &[&f.display()])); continue; }
            let f = canon(&f);
            self.remember_scroll();
            let mut st = self.st.borrow_mut();
            let idx = match st.tabs.iter().position(|t| t.path == f) {
                Some(i) => i,
                None => { st.tabs.push(TabRec::new(f, 0.0)); st.tabs.len() - 1 }
            };
            last = Some(idx);
        }
        match last {
            // 要開的就是畫面上這個、檔案也沒改：不用重讀
            Some(i) if self.showing(i) => self.refresh_tabs(),
            Some(i) => self.show(Some(i), false),
            None => self.refresh_tabs(),
        }
    }

    fn showing(&self, i: usize) -> bool {
        let Some(ui) = self.ui() else { return false };
        let st = self.st.borrow();
        let c = st.focus;
        st.active == Some(i) && (self.col(&ui, c).blocks().row_count() > 0 || self.json[c].busy()) && st.tabs.get(i).is_some_and(|t| t.mtime[c].is_some() && t.mtime[c] == mtime(&t.path))
    }

    pub fn switch(&self, i: i32) -> bool {
        if i < 0 || i as usize >= self.st.borrow().tabs.len() || Some(i as usize) == self.st.borrow().active { return false; }
        self.remember_scroll();
        self.show(Some(i as usize), false);
        true
    }

    pub fn close(&self, i: i32) {
        let Ok(i) = usize::try_from(i) else { return };
        let Some(t) = self.remove_tab(i) else { return };
        let mut st = self.st.borrow_mut();
        st.closed.push(t.state());
        if st.closed.len() > CLOSED_MAX { st.closed.remove(0); }
    }

    /// 一次關掉好幾個分頁（右鍵「關閉其他」「關閉左邊／右邊」），留下 `keep`。
    /// 畫面先換到不會關的分頁，不然每關一個就載入一次隔壁那個
    pub fn close_where(&self, keep: usize, gone: impl Fn(usize) -> bool) {
        let (count, split, focus, active, other) = { let st = self.st.borrow(); (st.tabs.len(), st.split, st.focus, st.active, st.other) };
        if keep >= count { return; }
        let going = |t: Option<usize>| t.is_some_and(&gone);
        if split && (going(active) || going(other)) {
            // 回到單欄：留下還在的那一欄
            if going(active) && !going(other) { self.set_focus(1 - focus); }
            self.close_split();
        }
        if going(self.st.borrow().active) { self.switch(keep as i32); }
        // 由右往左關：前面的編號不會變，重開（Ctrl+Shift+T）時由左到右回來
        for i in (0..count).rev().filter(|&i| i != keep && gone(i)) { self.close(i as i32); }
    }

    /// 把分頁從這個視窗拿掉（關掉、搬到別的視窗），回傳它和它帶著的狀態
    pub fn remove_tab(&self, i: usize) -> Option<TabRec> {
        if i >= self.st.borrow().tabs.len() { return None; }
        // 拿掉右欄在看的分頁：回到單欄
        let right = { let st = self.st.borrow(); st.split && st.tab_of(RIGHT) == Some(i) };
        if right { self.set_focus(LEFT); self.close_split(); }
        self.remember_scroll();
        let (t, reload) = {
            let mut st = self.st.borrow_mut();
            let shown: Vec<usize> = [LEFT, RIGHT].into_iter().filter(|&c| st.tab_of(c) == Some(i)).collect();
            let t = st.tabs.remove(i);
            let len = st.tabs.len();
            let moved = |a: Option<usize>| match a {
                _ if len == 0 => None,
                Some(a) if a > i => Some(a - 1),
                Some(a) if a == i => Some(i.min(len - 1)),
                a => a,
            };
            st.active = moved(st.active);
            st.other = moved(st.other);
            (t, shown)
        };
        self.refresh_tabs();
        for c in reload { self.load_view(c, false); }
        Some(t)
    }

    pub fn reopen(&self) {
        let t = self.st.borrow_mut().closed.pop();
        if let Some(t) = t {
            if !t.path.is_file() { return self.set_status(i18n::t(Key::FileGone)); }
            self.remember_scroll();
            let mut st = self.st.borrow_mut();
            st.tabs.push(TabRec::saved(t));
            let n = st.tabs.len() - 1;
            drop(st);
            self.show(Some(n), false);
        }
    }

    /// 剛接手舊版常駐：狀態列說一聲，幾秒後換回平常的內容。`old`＝舊版的版本號（舊協定問不到）
    pub fn announce_takeover(&self, old: Option<String>) {
        let said = match old { Some(v) => i18n::f(Key::Replaced, &[&v]), None => t(Key::ReplacedOld).to_string() };
        self.set_status(&said);
        let id = self.id;
        slint::Timer::single_shot(std::time::Duration::from_secs(6), move || {
            // 期間狀態列換過別的字就不動
            if let Some(c) = windows::get(id) { if c.ui().is_some_and(|ui| ui.get_status() == said.as_str()) { c.show_title(); } }
        });
    }

    pub fn set_status(&self, s: &str) { if let Some(ui) = self.ui() { ui.set_status(s.into()); ui.set_status_file(SharedString::new()); } }

    pub fn refresh_tabs(&self) {
        let Some(ui) = self.ui() else { return };
        // 分頁列整個換掉：拖到一半的就不算了
        self.drag_end(&ui);
        let st = self.st.borrow();
        let v: Vec<Tab> = st.tabs.iter().enumerate().map(|(i, t)| {
            let (dir, _) = split_path(&t.path);
            let shown = if st.split { i32::from(st.tab_of(LEFT) == Some(i)) + 2 * i32::from(st.tab_of(RIGHT) == Some(i)) } else { 0 };
            Tab { title: title_of(&t.path).into(), path: t.path.display().to_string().into(), dir: dir.into(), json: crate::json::is_json(&t.path), shown }
        }).collect();
        ui.invoke_hover_reset();
        ui.set_tabs(ModelRc::new(VecModel::from(v)));
        ui.set_active(st.active.map_or(-1, |a| a as i32));
    }

    /// 視窗標題和狀態列跟著有焦點的那一欄
    pub fn show_title(&self) {
        let Some(ui) = self.ui() else { return };
        self.show_count();
        let path = { let st = self.st.borrow(); st.active.and_then(|i| st.tabs.get(i)).map(|t| t.path.clone()) };
        let notice = std::mem::take(&mut self.st.borrow_mut().notice);
        let Some(path) = path else { return self.set_status(&notice) };
        let (mut dir, mut file) = split_path(&path);
        if let Err(e) = std::fs::metadata(&path) { dir = i18n::f(Key::CannotRead, &[&path.display(), &e]); file.clear(); }
        if !notice.is_empty() { dir = format!("{notice}　{dir}"); }
        ui.set_status(dir.into());
        ui.set_status_file(file.into());
        ui.set_win_title(format!("{} - {}", title_of(&path), crate::brand::name()).into());
    }

    /// 在有焦點的那一欄顯示某個分頁（None＝沒有分頁）。`keep`＝重新載入、捲動位置維持在畫面上的
    pub fn show(&self, idx: Option<usize>, keep: bool) {
        let c = { let mut st = self.st.borrow_mut(); st.active = idx; st.focus };
        self.refresh_tabs();
        self.load_view(c, keep);
    }

    pub fn reload_view(&self, keep: bool) {
        for c in [LEFT, RIGHT] { if self.st.borrow().tab_of(c).is_some() { self.load_view(c, keep); } }
    }

    pub fn load_view(&self, c: usize, keep: bool) { self.load_view_at(c, keep, false) }

    /// `placed`＝捲動位置由呼叫端接手（切換原文模式要對到同一行）
    pub fn load_view_at(&self, c: usize, keep: bool, placed: bool) {
        let Some(ui) = self.ui() else { return };
        self.clear_selection(c);
        let col = self.col(&ui, c);
        // 重新載入時保持畫面上的位置（要在清掉舊內容之前讀）
        let shown_y = -col.view_y();
        self.find_before_load(c, keep);
        self.count_reset(c, keep);
        self.leave_json(c);
        ui.set_menu_open(false);
        self.show_split();
        let (tab, focused) = {
            let st = self.st.borrow();
            (st.tab_of(c).and_then(|i| st.tabs.get(i).map(|t| (i, t.path.clone(), t.scroll[c]))), st.focus == c)
        };
        let Some((i, path, scroll)) = tab else {
            crate::loader::clear(&ui, self.slot(c));
            col.set_is_json(false);
            if focused { self.show_title(); }
            return self.update_diff();
        };
        let keep_y = if keep { shown_y } else { scroll };
        let json = crate::json::is_json(&path);
        col.set_is_json(json);
        let m = mtime(&path);
        if let Some(t) = self.st.borrow_mut().tabs.get_mut(i) { t.mtime[c] = m; }
        if focused { self.show_title(); }
        self.hush(c, 500);
        if json {
            crate::loader::clear(&ui, self.slot(c));
            self.load_json(&ui, c, path, keep_y);
        } else {
            let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let name = title_of(&path);
            if self.st.borrow().tabs.get(i).is_some_and(|t| t.raw[c] != 0) {
                crate::loader::show_source(&ui, self.slot(c), &text);
            } else {
                crate::loader::show(&ui, self.slot(c), crate::loader::Doc { text, root, name }, keep, keep_y);
            }
            self.count_markdown(c, path);
            if !placed { self.restore_scroll(c, keep_y, 0); }
            self.update_diff();
        }
        self.find_after_load(c);
    }

    /// 內容排好版才知道高度：先等排好再設，之後再補設幾次（ListView 的列高是邊捲邊量的，第一次設完位置還會微調）
    pub fn restore_scroll(&self, c: usize, y: f32, tries: u8) {
        let Some(ui) = self.ui() else { return };
        let col = self.col(&ui, c);
        let max = col.max_scroll();
        let waiting = tries < 20 && y > 0.5 && max + 1.0 < y;
        self.hush(c, 200);
        if !waiting { col.set_view_y(-y.min(max).max(0.0)); }
        // tries 20 以上＝補設階段（21、22、23）
        let next = if waiting { tries + 1 } else if tries < 20 { 21 } else { tries + 1 };
        if next > 23 { return; }
        let id = self.id;
        slint::Timer::single_shot(std::time::Duration::from_millis(if waiting { 30 } else { 60 }), move || {
            if let Some(ctl) = windows::get(id) { ctl.restore_scroll(c, y, next); }
        });
    }

    /// 每秒一次、或切回視窗時：畫面上分頁的檔案被改了就重讀，保持捲動位置
    pub fn check_reload(&self) -> bool {
        let changed: Vec<usize> = {
            let st = self.st.borrow();
            if st.hidden { return false; }
            [LEFT, RIGHT].into_iter().filter(|&c| st.tab_of(c).and_then(|i| st.tabs.get(i)).is_some_and(|t| { let m = mtime(&t.path); m.is_some() && m != t.mtime[c] })).collect()
        };
        for &c in &changed { self.load_view(c, true); }
        !changed.is_empty()
    }

    pub fn link(&self, c: usize, url: &str) {
        self.set_focus(c);
        let path = { let st = self.st.borrow(); st.active.map(|i| st.tabs[i].path.clone()) };
        let Some(path) = path else { return };
        match state::resolve_link(&path, url) {
            Link::External(u) => open_external(&u),
            Link::Markdown(p, a) => { self.open_paths(vec![p]); if let Some(a) = a { self.goto_anchor(c, &a); } }
            Link::Anchor(a) => self.goto_anchor(c, &a),
            Link::Unsupported => self.set_status(t(Key::UnsupportedLink)),
        }
    }

    /// 捲到標題：ListView 沒有「第 N 列在哪」，用各區塊的字數估高度
    fn goto_anchor(&self, c: usize, anchor: &str) {
        crate::loader::finish(self.slot(c));
        let Some(ui) = self.ui() else { return };
        let col = self.col(&ui, c);
        let blocks = col.blocks();
        let want = slug(anchor);
        let (mut before, mut total, mut found) = (0.0f32, 0.0f32, None);
        for i in 0..blocks.row_count() {
            let Some(b) = blocks.row_data(i) else { continue };
            let h = block_weight(&b);
            if found.is_none() && b.kind == 1 && slug(&b.plain) == want { found = Some(before); }
            before += h; total += h;
        }
        if let Some(f) = found {
            let max = col.max_scroll();
            col.set_scroll_y(-(max * (f / total.max(1.0))).min(max));
        } else { self.set_status(&i18n::f(Key::HeadingNotFound, &[&anchor])); }
    }
}

fn block_weight(b: &crate::PreviewBlock) -> f32 {
    match b.kind { 1 => 3.0, 2 => 2.0 + b.text.lines().count() as f32, 5 => 0.5, 6 | 8 => 12.0, 7 => 3.0 + b.rows.row_count() as f32 * 1.5, _ => 1.0 + b.plain.chars().count() as f32 / 40.0 }
}

pub fn slug(s: &str) -> String {
    s.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == ' ').map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// 開檔案所在的資料夾（Windows 會選取那個檔案）
pub fn reveal_in_folder(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer 要的是 /select,"路徑"：整個參數被引號包起來它就看不懂
        let _ = std::process::Command::new("explorer").raw_arg(select_arg(&path.display().to_string())).spawn();
    }
    #[cfg(not(windows))]
    if let Some(dir) = path.parent() { open_external(&dir.display().to_string()); }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn select_arg(path: &str) -> String {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path).replace('/', "\\");
    format!("/select,\"{p}\"")
}

pub fn open_external(url: &str) {
    #[cfg(windows)]
    // 不經過 cmd：網址裡的 & 在 cmd 會被當成下一個指令
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn explorer_select_argument() {
        assert_eq!(select_arg(r"\\?\C:\a b\x,y.md"), r#"/select,"C:\a b\x,y.md""#);
        assert_eq!(select_arg("C:/docs/a.md"), r#"/select,"C:\docs\a.md""#);
    }
    #[test] fn slugs() { assert_eq!(slug("Hello World"), "hello-world"); assert_eq!(slug("標題 一"), "標題-一"); }
}
