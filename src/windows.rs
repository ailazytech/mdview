//! 多個視窗：視窗清單、最後用過的是哪個、開新視窗和拆掉、全部視窗的分頁紀錄、叫出和結束、分頁搬到別的視窗和拖曳。
//! 每個視窗一個 [`AppWindow`] 和一個 [`Ctl`]；閱讀設定、語言這些在 [`Shared`]，全部視窗共用。
//! 背景工作、計時器不留著控制器，只記 [`Ctl::id`]，回來時用 [`get`] 找（視窗可能已經關了）。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::ComponentHandle;

use crate::app::{self, Ctl, TabRec};
use crate::columns::{LEFT, RIGHT};
use crate::i18n::{self, Key};
use crate::search::Carry;
use crate::state::{self, Rect, Session, SessionFile, Settings, WindowState};
use crate::{winevents, AppWindow};

/// 全部視窗共用的東西
pub struct Shared {
    pub dir: PathBuf,
    pub settings: RefCell<Settings>,
    /// 上次寫出去的分頁紀錄
    saved: RefCell<String>,
    /// 紀錄裡還沒開起來的視窗（排在第一個畫面之後）；這段時間存檔要帶著它們
    pub(crate) pending: RefCell<Vec<Session>>,
}

impl Shared {
    pub fn new(dir: PathBuf, settings: Settings, pending: Vec<Session>) -> Self { Self { dir, settings: RefCell::new(settings), saved: RefCell::default(), pending: RefCell::new(pending) } }
    pub fn save_settings(&self) { let _ = state::save(&self.dir.join("settings.json"), &*self.settings.borrow()); }
}

/// 開著的視窗（建立的順序）。`ui` 是讓視窗活著的那一份
struct Open { ui: AppWindow, ctl: Rc<Ctl> }

type Hook = fn(&AppWindow, &Rc<Ctl>);

thread_local! {
    static LIST: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static IDS: Cell<usize> = const { Cell::new(0) };
    static STAMP: Cell<u64> = const { Cell::new(0) };
    /// 真的開視窗的程式另外要接的系統事件（離屏測試、截圖沒有）
    static NATIVE: Cell<Option<Hook>> = const { Cell::new(None) };
}

pub fn set_native(hook: Hook) { NATIVE.with(|n| n.set(Some(hook))); }

pub fn next_id() -> usize { IDS.with(|i| { i.set(i.get() + 1); i.get() }) }

fn stamp() -> u64 { STAMP.with(|s| { s.set(s.get() + 1); s.get() }) }

/// 控制器建好了：收進清單、接上每個視窗都要的東西
pub fn register(ui: &AppWindow, ctl: &Rc<Ctl>) {
    ctl.used.set(stamp());
    LIST.with(|l| l.borrow_mut().push(Open { ui: ui.clone_strong(), ctl: ctl.clone() }));
    crate::diagram::attach(ui);
    winevents::wire_frame(ui);
    winevents::apply_geometry(ui, ctl.geometry.get());
    let c = ctl.clone();
    ui.window().on_close_requested(move || { c.close_window(); slint::CloseRequestResponse::HideWindow });
    if let Some(hook) = NATIVE.with(Cell::get) { hook(ui, ctl); }
}

pub fn all() -> Vec<Rc<Ctl>> { LIST.with(|l| l.borrow().iter().map(|o| o.ctl.clone()).collect()) }

pub fn get(id: usize) -> Option<Rc<Ctl>> { LIST.with(|l| l.borrow().iter().find(|o| o.ctl.id == id).map(|o| o.ctl.clone())) }

/// 最近用過的排前面
pub fn by_recency() -> Vec<Rc<Ctl>> {
    let mut v = all();
    v.sort_by_key(|c| std::cmp::Reverse(c.used.get()));
    v
}

/// 最後用過的視窗：開著的優先；全部藏起來了就是藏起來的裡面最後用過的
pub fn recent() -> Option<Rc<Ctl>> {
    let v = by_recency();
    v.iter().find(|c| !c.st.borrow().hidden).or_else(|| v.first()).cloned()
}

/// 使用者在用這個視窗
pub fn touch(ctl: &Ctl) { if STAMP.with(Cell::get) != ctl.used.get() { ctl.used.set(stamp()); } }

/// 拆掉一個視窗（它的分頁跟著不要了）：清單裡馬上沒有它
pub fn remove(id: usize) {
    let Some(open) = LIST.with(|l| { let mut l = l.borrow_mut(); l.iter().position(|o| o.ctl.id == id).map(|i| l.remove(i)) }) else { return };
    for c in [LEFT, RIGHT] {
        let slot = open.ctl.slot(c);
        crate::loader::cancel(slot);
        crate::diagram::forget_preview(crate::loader::owner(slot));
    }
    open.ctl.save_session();
    mark_drop(None);
    // 現在可能正在這個視窗自己的事件裡：藏起來、丟掉等事件處理完
    slint::Timer::single_shot(Duration::ZERO, move || { let _ = open.ui.hide(); });
}

/// 全部視窗的分頁紀錄寫進 `session.json`（沒變就不寫：每秒的計時器也會叫到這裡，被強制結束時最多丟一秒的捲動位置）
pub fn save_session(shared: &Shared) {
    let mut windows: Vec<Session> = by_recency().iter().filter_map(|c| c.session()).collect();
    if windows.is_empty() { return; }
    windows.extend(shared.pending.borrow().iter().cloned());
    // 最後用過的視窗位置也記在設定裡（舊版讀這個）
    let at = windows[0].window;
    if at.is_some() && shared.settings.borrow().window != at {
        shared.settings.borrow_mut().window = at;
        shared.save_settings();
    }
    let file = SessionFile::new(windows);
    let text = serde_json::to_string(&file).unwrap_or_default();
    if text != *shared.saved.borrow() && state::save(&shared.dir.join("session.json"), &file).is_ok() { *shared.saved.borrow_mut() = text; }
}

/// 開紀錄裡其他的視窗。`first` 已經開著，開完它還是最上面的那個
pub fn open_pending(shared: &Rc<Shared>, first: usize) {
    let pending = std::mem::take(&mut *shared.pending.borrow_mut());
    if pending.is_empty() { return; }
    let count = pending.len() + 1;
    let hidden = get(first).is_some_and(|c| c.st.borrow().hidden);
    // 最久沒用的先開
    for session in pending.into_iter().rev() {
        let ui = match AppWindow::new() { Ok(ui) => ui, Err(e) => { eprintln!("window: {e}"); continue } };
        let ctl = app::build(&ui, shared.clone(), session, false);
        ctl.st.borrow_mut().hidden = hidden;
        ctl.load_all();
        if !hidden { show(&ui); }
    }
    front(first, !hidden);
    // 有些視窗管理員在新視窗出現後才把焦點給它（晚於上面那次）：等一下再確認一次
    if !hidden { slint::Timer::single_shot(Duration::from_millis(400), move || front(first, true)); }
    crate::perf::restored(count);
}

/// 把 `id` 當作最後用過的；`raise`＝也叫到最上面
fn front(id: usize, raise: bool) {
    let Some(c) = get(id) else { return };
    touch(&c);
    if raise { if let Some(ui) = c.ui() { winevents::raise(&ui); } }
}

fn show(ui: &AppWindow) {
    if let Err(e) = ui.show() { eprintln!("window: {e}"); }
    winevents::keep_on_screen(ui, 0);
}

/// 叫出視窗（系統匣、別的行程）。有檔案：開在最後用過的視窗、叫出它；沒有：全部叫出來，最後用過的放最上面
pub fn reveal(files: Vec<PathBuf>) {
    if files.is_empty() {
        for c in by_recency().iter().rev() { c.reveal(Vec::new()); }
    } else if let Some(c) = recent() {
        c.reveal(files);
    }
}

/// 全部結束
pub fn quit() {
    match recent() { Some(c) => c.quit(), None => { let _ = slint::quit_event_loop(); } }
}

// ---- 分頁搬家和拖曳 ----

/// 分頁列的高度、拖出分頁列多遠才算要拿出去
const BAR: f32 = 36.0;
pub const PULL: f32 = 30.0;

/// 拖到視窗座標 (`x`, `y`) 放開算不算拿出分頁列。`width`＝視窗寬
pub fn pulled_out(x: f32, y: f32, width: f32) -> bool { y > BAR + PULL || y < -PULL || x < -PULL || x > width + PULL }

/// 第 `from` 個分頁橫向拖了 `dx`：放開會排到第幾個。`step`＝一個分頁占的寬
pub fn drag_slot(from: usize, count: usize, step: f32, dx: f32) -> usize {
    if count == 0 || step <= 0.0 { return from; }
    (from as f32 + dx / step).round().clamp(0.0, (count - 1) as f32) as usize
}

/// 螢幕上的一個視窗（實體像素，內容區的範圍）。`id`＝是 mdview 的哪個視窗；別的程式是 `None`
#[derive(Clone, Copy, Debug)]
pub struct Seen { pub id: Option<usize>, pub rect: Rect, pub scale: f32 }

thread_local! {
    /// 離屏測試、截圖擺出來的螢幕（由上到下）；離屏視窗沒有位置和前後順序
    static PRETEND: RefCell<Option<Vec<Seen>>> = const { RefCell::new(None) };
}

pub fn pretend_screen(stack: Option<Vec<Seen>>) { PRETEND.with(|p| *p.borrow_mut() = stack); }

/// 游標在 `point`，放開會不會落在別的視窗的分頁列上：是 `stack`（由上到下）裡的第幾個。
/// 只看游標下最上面那個視窗：被別的視窗（不管是誰的）蓋住的部分不算。
/// `src`＝拖東西出來的視窗；`moving`＝整個視窗跟著游標走，它一定蓋在游標下，要略過
pub fn bar_hit(point: (i32, i32), stack: &[Seen], src: usize, moving: bool) -> Option<usize> {
    let inside = |r: Rect, h: i32| point.0 >= r.x && point.0 < r.x + r.w && point.1 >= r.y && point.1 < r.y + h;
    let (i, top) = stack.iter().enumerate().find(|(_, s)| !(moving && s.id == Some(src)) && inside(s.rect, s.rect.h))?;
    (top.id.is_some() && top.id != Some(src) && inside(top.rect, (BAR * top.scale) as i32)).then_some(i)
}

/// 分頁列上橫向位置 `x`（視窗座標）會插在第幾個：過了分頁的一半就插在它後面。`step`＝一個分頁占的寬
pub fn insert_at(x: f32, step: f32, count: usize) -> usize { ((x - BAR) / step.max(1.0)).round().clamp(0.0, count as f32) as usize }

/// 系統移動視窗結束時算不算「放在某處」：真的移動過、而且沒有被取消（Esc 會讓視窗回到原位）
#[cfg_attr(not(windows), allow(dead_code))]
pub fn move_dropped(moved: bool, start: Rect, end: Rect) -> bool { moved && start != end }

/// 游標下的視窗，由上到下。Windows 問系統（含別的程式）；其他系統拿不到前後順序，
/// 當成拖東西的視窗在最上面、其他視窗照最近用過的順序
fn screen(src: usize, point: (i32, i32)) -> Vec<Seen> {
    if let Some(stack) = PRETEND.with(|p| p.borrow().clone()) { return stack; }
    if let Some(stack) = winevents::z_order(point) { return stack; }
    let mut v = by_recency();
    v.sort_by_key(|c| c.id != src);
    v.iter().filter(|c| !c.st.borrow().hidden).filter_map(|c| {
        let ui = c.ui()?;
        (!ui.window().is_minimized()).then(|| Seen { id: Some(c.id), rect: winevents::client_rect(&ui), scale: ui.window().scale_factor() })
    }).collect()
}

/// 視窗座標換成螢幕座標（實體像素）
fn on_screen(ui: &AppWindow, x: f32, y: f32) -> (i32, i32) {
    let (p, scale) = (winevents::client_rect(ui), ui.window().scale_factor());
    (p.x + (x * scale).round() as i32, p.y + (y * scale).round() as i32)
}

/// 放開的位置在哪個別的視窗的分頁列上：那個視窗和要插在第幾個
fn drop_target(src: usize, point: (i32, i32), moving: bool) -> Option<(Rc<Ctl>, usize)> {
    // 只有一個視窗：不用問系統
    if all().len() < 2 { return None; }
    let stack = screen(src, point);
    let seen = stack[bar_hit(point, &stack, src, moving)?];
    let ctl = get(seen.id?)?;
    let ui = ctl.ui()?;
    let count = ctl.st.borrow().tabs.len();
    let at = insert_at((point.0 - seen.rect.x) as f32 / seen.scale, ui.get_tab_step(), count);
    Some((ctl, at))
}

/// 在目標視窗的分頁列上標出會插在哪裡；其他視窗的標示收掉
fn mark_drop(target: Option<(usize, usize)>) {
    for c in all() {
        let Some(ui) = c.ui() else { continue };
        ui.set_drop_at(match target { Some((id, at)) if id == c.id => at as i32, _ => -1 });
    }
}

/// 新視窗開在哪、多大。`at`＝左上角（拖出來放開的地方）；沒給就在原視窗旁邊錯開一點
fn place_new(src: &Ctl, ui: &AppWindow, at: Option<(i32, i32)>) -> WindowState {
    winevents::remember_geometry(ui, src);
    let scale = ui.window().scale_factor();
    let size = ui.window().size();
    // 原視窗放大中：用它還原後的大小
    let (width, height) = match src.geometry.get() {
        Some(g) if g.maximized => (g.width, g.height),
        _ => (size.width as f32 / scale, size.height as f32 / scale),
    };
    let (screens, primary) = winevents::screens(ui);
    let (w, h) = ((width * scale) as i32, (height * scale) as i32);
    let (x, y) = match at {
        // 放開的地方可以讓視窗超出一點（跟瀏覽器一樣），只要標題列還抓得到
        Some((x, y)) => state::place(Rect { x, y, w, h }, &screens, primary).unwrap_or((x, y)),
        None => {
            let (p, step) = (ui.window().position(), (32.0 * scale) as i32);
            state::clamp_into(Rect { x: p.x + step, y: p.y + step, w, h }, &screens, primary)
        }
    };
    WindowState { x, y, width, height, maximized: false }
}

/// 把第 `i` 個分頁搬到新視窗。只有一個分頁就不做
pub fn move_to_new(src: &Rc<Ctl>, i: usize, at: Option<(i32, i32)>) -> Option<Rc<Ctl>> {
    let count = src.st.borrow().tabs.len();
    if count < 2 || i >= count { return None; }
    let from = src.ui()?;
    let session = Session { window: Some(place_new(src, &from, at)), ratio: from.get_split_ratio(), sync: src.st.borrow().linked_sync, ..Session::default() };
    // 視窗開得起來才動分頁
    let ui = match AppWindow::new() { Ok(ui) => ui, Err(e) => { eprintln!("window: {e}"); return None } };
    let (tab, find) = src.detach(i)?;
    let ctl = app::build(&ui, src.shared.clone(), session, false);
    ctl.adopt(0, tab, find);
    show(&ui);
    winevents::raise(&ui);
    ctl.save_session();
    Some(ctl)
}

/// 把 `src` 的第 `i` 個分頁併進 `to`，插在第 `at` 個。那邊已經開著同一個檔案就直接切過去。
/// `src` 沒有分頁了就整個關掉
pub fn move_into(src: &Ctl, i: usize, to: &Ctl, at: usize) {
    let Some((tab, find)) = src.detach(i) else { return };
    let same = to.st.borrow().tabs.iter().position(|t| t.path == tab.path);
    match same {
        Some(n) => { to.switch(n as i32); }
        None => to.adopt(at, tab, find),
    }
    if src.st.borrow().tabs.is_empty() { remove(src.id); }
    touch(to);
    if let Some(ui) = to.ui() { winevents::raise(&ui); }
    to.save_session();
}

impl Ctl {
    /// 把分頁連同畫面上的狀態（捲動、JSON 展開和模式、搜尋列）從這個視窗拿出來。拿出來的狀態放在左欄那一份
    pub fn detach(&self, i: usize) -> Option<(TabRec, Option<Carry>)> {
        self.remember_scroll();
        let (shown, focus, scroll) = {
            let st = self.st.borrow();
            let shown: Vec<usize> = [LEFT, RIGHT].into_iter().filter(|&c| st.tab_of(c) == Some(i)).collect();
            (shown, st.focus, st.tabs.get(i)?.scroll)
        };
        // 兩欄都開著它就帶有焦點的那一欄
        let col = if shown.contains(&focus) { focus } else { shown.first().copied().unwrap_or(LEFT) };
        let find = shown.contains(&col).then(|| self.find_state(col)).flatten();
        for &c in &shown { self.leave_json(c); }
        let mut tab = self.remove_tab(i)?;
        tab.scroll = scroll;
        if col == RIGHT { tab.copy_column(RIGHT, LEFT); }
        tab.mtime = [None; 2];
        Some((tab, find))
    }

    /// 收下別的視窗搬來的分頁，插在第 `at` 個、顯示在有焦點的那一欄
    pub fn adopt(&self, at: usize, mut tab: TabRec, find: Option<Carry>) {
        self.remember_scroll();
        let (at, c) = {
            let mut st = self.st.borrow_mut();
            let at = at.min(st.tabs.len());
            if st.focus == RIGHT { tab.copy_column(LEFT, RIGHT); }
            st.tabs.insert(at, tab);
            let shift = |a: Option<usize>| a.map(|a| if a >= at { a + 1 } else { a });
            st.active = shift(st.active);
            st.other = shift(st.other);
            (at, st.focus)
        };
        self.show_split();
        self.show(Some(at), false);
        if let Some(find) = find {
            // 別處選著的字不要蓋掉帶過來的搜尋字
            i_slint_core::items::take_last_selection();
            self.find_resume(c, find);
        }
    }

    /// 分頁換位置：第 `from` 個排到第 `to` 個
    pub fn reorder(&self, from: usize, to: usize) {
        if from == to { return; }
        self.remember_scroll();
        {
            let mut st = self.st.borrow_mut();
            if from >= st.tabs.len() || to >= st.tabs.len() { return; }
            let tab = st.tabs.remove(from);
            st.tabs.insert(to, tab);
            let moved = |a: Option<usize>| a.map(|a| if a == from { to } else if from < a && a <= to { a - 1 } else if to <= a && a < from { a + 1 } else { a });
            st.active = moved(st.active);
            st.other = moved(st.other);
        }
        self.refresh_tabs();
    }

    /// 分頁列上的拖曳。(`x`, `y`)＝滑鼠在視窗裡的位置（可以在視窗外），`dx`＝離按下處橫向多遠；
    /// `phase`：0 拖著、1 放開、2 取消
    pub fn tab_drag(&self, tab: i32, x: f32, y: f32, dx: f32, phase: i32) {
        let Some(ui) = self.ui() else { return };
        let count = self.st.borrow().tabs.len();
        let Some(from) = usize::try_from(tab).ok().filter(|&i| i < count && count > 1 && phase < 2) else { return self.drag_end(&ui) };
        let width = ui.window().size().width as f32 / ui.window().scale_factor();
        let out = pulled_out(x, y, width);
        let to = if out { from } else { drag_slot(from, count, ui.get_tab_step(), dx) };
        let point = on_screen(&ui, x, y);
        if phase == 0 {
            ui.set_drag_tab(from as i32);
            ui.set_drag_dx(dx);
            ui.set_drag_to(to as i32);
            ui.set_drag_out(out);
            let target = out.then(|| drop_target(self.id, point, false)).flatten();
            mark_drop(target.as_ref().map(|(c, at)| (c.id, *at)));
            let hint = if !out { "" } else if target.is_some() { i18n::t(Key::DragMerge) } else { i18n::t(Key::DragNewWindow) };
            ui.set_drag_hint(hint.into());
            return;
        }
        self.drag_end(&ui);
        // 分頁列會整個換掉，等拖著的那個分頁處理完自己的事件
        let id = self.id;
        let scale = ui.window().scale_factor();
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(c) = get(id) else { return };
            if !out { return c.reorder(from, to); }
            match drop_target(c.id, point, false) {
                Some((target, at)) => move_into(&c, from, &target, at),
                // 視窗左上角在放開處的左上方一點，滑鼠正好落在新視窗的分頁上
                None => { move_to_new(&c, from, Some((point.0 - (80.0 * scale) as i32, point.1 - (18.0 * scale) as i32))); }
            }
        });
    }

    pub fn drag_end(&self, ui: &AppWindow) {
        if ui.get_drag_tab() < 0 { return; }
        mark_drop(None);
        ui.set_drag_tab(-1);
        ui.set_drag_out(false);
        ui.set_drag_hint(Default::default());
    }

    /// 整個視窗被系統移動中，游標在螢幕座標 `point`。只有一個分頁的視窗可以併進別的視窗：
    /// 游標在別的視窗的分頁列上就在那裡標出插入位置。回傳現在放開會不會併過去
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn window_moving(&self, point: (i32, i32)) -> bool {
        let target = (self.st.borrow().tabs.len() == 1).then(|| drop_target(self.id, point, true)).flatten();
        mark_drop(target.as_ref().map(|(c, at)| (c.id, *at)));
        if let Some(ui) = self.ui() { ui.set_drag_hint(if target.is_some() { i18n::t(Key::DragMerge).into() } else { Default::default() }); }
        target.is_some()
    }

    /// 移動結束。`point`＝放開時的游標位置；取消的是 `None`
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn window_moved(&self, point: Option<(i32, i32)>) {
        mark_drop(None);
        if let Some(ui) = self.ui() { ui.set_drag_hint(Default::default()); }
        let Some(point) = point else { return };
        // 現在在系統的視窗訊息裡：換分頁、關視窗等它處理完
        let id = self.id;
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(c) = get(id) else { return };
            if c.st.borrow().tabs.len() != 1 { return; }
            if let Some((target, at)) = drop_target(id, point, true) { move_into(&c, 0, &target, at); }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_distance() {
        // 分頁列裡、離它不到 30px：不拿出去
        for (x, y) in [(100.0, 18.0), (100.0, 36.0), (100.0, 66.0), (100.0, -30.0), (-30.0, 10.0), (830.0, 10.0)] { assert!(!pulled_out(x, y, 800.0), "{x},{y}"); }
        for (x, y) in [(100.0, 67.0), (100.0, 400.0), (100.0, -31.0), (-31.0, 10.0), (831.0, 10.0), (-2000.0, 900.0)] { assert!(pulled_out(x, y, 800.0), "{x},{y}"); }
        // 排序：拖過鄰居的一半才換位置
        assert_eq!(drag_slot(0, 3, 200.0, 99.0), 0);
        assert_eq!(drag_slot(0, 3, 200.0, 101.0), 1);
        assert_eq!(drag_slot(2, 3, 200.0, -390.0), 0);
        assert_eq!(drag_slot(1, 3, 200.0, 5000.0), 2);
        assert_eq!(drag_slot(1, 3, 0.0, 50.0), 1);
    }

    fn seen(id: usize, x: i32, y: i32, w: i32, h: i32, scale: f32) -> Seen { Seen { id: (id > 0).then_some(id), rect: Rect { x, y, w, h }, scale } }

    #[test]
    fn merging_needs_another_tab_bar() {
        // 拖分頁出來：來源（1）在最上面
        let stack = [seen(1, 0, 0, 800, 600, 1.0), seen(2, 900, 100, 800, 600, 1.0), seen(3, 900, 100, 400, 300, 1.5), seen(4, 400, 0, 800, 600, 1.0)];
        let hit = |p| bar_hit(p, &stack, 1, false).and_then(|i| stack[i].id);
        assert_eq!(hit((1000, 120)), Some(2), "重疊時是上面那個");
        assert_eq!(hit((1000, 150)), None, "下面那個分頁列比較高，但這一點看到的是上面那個的內容");
        assert_eq!(hit((1000, 400)), None, "不在分頁列上");
        assert_eq!(hit((500, 10)), None, "還在原本的視窗上面");
        assert_eq!(hit((850, 10)), Some(4));
        assert_eq!(bar_hit((1000, 150), &stack[2..], 1, false), Some(0), "顯示比例大的分頁列比較高");
        assert_eq!(hit((5000, 10)), None);
    }

    #[test]
    fn moving_window_merges_only_on_a_visible_tab_bar() {
        // 整個視窗（1）跟著游標走，一定蓋在游標下面
        let moving = seen(1, 460, 90, 600, 400, 1.0);
        let target = seen(2, 100, 100, 800, 600, 1.0);
        assert_eq!(bar_hit((500, 110), &[moving, target], 1, true), Some(1));
        assert_eq!(bar_hit((500, 140), &[moving, target], 1, true), None, "分頁列下面");
        assert_eq!(bar_hit((50, 110), &[moving, target], 1, true), None, "視窗外面");
        // 別的程式蓋在目標上面：看不到的不算
        let other = seen(0, 450, 0, 300, 300, 1.0);
        assert_eq!(bar_hit((500, 110), &[moving, other, target], 1, true), None);
        assert_eq!(bar_hit((800, 110), &[moving, other, target], 1, true), Some(2), "沒被蓋到的那段照算");
        assert_eq!(bar_hit((500, 110), &[moving, target, other], 1, true), Some(1), "在目標下面的不影響");
    }

    #[test]
    fn insert_position() {
        // 分頁從 36 開始、每個占 200
        for (x, at) in [(0.0, 0), (36.0, 0), (135.0, 0), (137.0, 1), (335.0, 1), (337.0, 2), (5000.0, 3)] { assert_eq!(insert_at(x, 200.0, 3), at, "{x}"); }
        assert_eq!(insert_at(500.0, 200.0, 0), 0);
        assert_eq!(insert_at(500.0, 0.0, 2), 2);
    }

    #[test]
    fn cancelled_move_drops_nothing() {
        let (a, b) = (Rect { x: 0, y: 0, w: 800, h: 600 }, Rect { x: 40, y: 0, w: 800, h: 600 });
        assert!(move_dropped(true, a, b));
        assert!(!move_dropped(true, a, a), "Esc：回到原位");
        assert!(!move_dropped(false, a, b), "只改大小、沒移動");
    }
}
