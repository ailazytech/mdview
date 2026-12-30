//! 左右兩欄：每欄的畫面屬性、焦點、開關分割、同步捲動與展開、JSON 差異。

use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString};

use crate::app::Ctl;
use crate::json::diff::{self, Diff};
use crate::json::tree::Tree;
use crate::{AppWindow, PreviewBlock};

pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;

/// 一欄的畫面屬性（Slint 那邊兩欄各一組，右欄的名字加 r_）
#[derive(Clone, Copy)]
pub struct Col<'a> { pub ui: &'a AppWindow, pub i: usize }

macro_rules! get { ($($name:ident: $ty:ty = $l:ident, $r:ident;)*) => { impl Col<'_> { $(pub fn $name(&self) -> $ty { if self.i == RIGHT { self.ui.$r() } else { self.ui.$l() } })* } }; }
macro_rules! set { ($($name:ident: $ty:ty = $l:ident, $r:ident;)*) => { impl Col<'_> { $(pub fn $name(&self, v: $ty) { if self.i == RIGHT { self.ui.$r(v) } else { self.ui.$l(v) } })* } }; }

get! {
    blocks: ModelRc<PreviewBlock> = get_blocks, get_r_blocks;
    is_json: bool = get_is_json, get_r_is_json;
    json_raw: bool = get_json_raw, get_r_json_raw;
    json_scroll_y: f32 = get_json_scroll_y, get_r_json_scroll_y;
    json_content_height: f32 = get_json_content_height, get_r_json_content_height;
    json_view_h: f32 = get_json_view_h, get_r_json_view_h;
    scroll_y: f32 = get_scroll_y, get_r_scroll_y;
    content_height: f32 = get_content_height, get_r_content_height;
    viewport_height: f32 = get_viewport_height, get_r_viewport_height;
    find_text: SharedString = get_find_text, get_r_find_text;
    width: f32 = get_col_width, get_r_col_width;
}
set! {
    set_blocks: ModelRc<PreviewBlock> = set_blocks, set_r_blocks;
    set_is_json: bool = set_is_json, set_r_is_json;
    set_json_rows: ModelRc<crate::JsonRow> = set_json_rows, set_r_json_rows;
    set_json_current: i32 = set_json_current, set_r_json_current;
    set_json_raw: bool = set_json_raw, set_r_json_raw;
    set_json_formatted: bool = set_json_formatted, set_r_json_formatted;
    set_json_digits: i32 = set_json_digits, set_r_json_digits;
    set_json_parsing: bool = set_json_parsing, set_r_json_parsing;
    set_json_note: SharedString = set_json_note, set_r_json_note;
    set_json_error: SharedString = set_json_error, set_r_json_error;
    set_json_error_before: SharedString = set_json_error_before, set_r_json_error_before;
    set_json_error_at: SharedString = set_json_error_at, set_r_json_error_at;
    set_json_error_after: SharedString = set_json_error_after, set_r_json_error_after;
    set_json_scroll_y: f32 = set_json_scroll_y, set_r_json_scroll_y;
    set_scroll_y: f32 = set_scroll_y, set_r_scroll_y;
    set_find_open: bool = set_find_open, set_r_find_open;
    set_find_text: SharedString = set_find_text, set_r_find_text;
    set_find_count: SharedString = set_find_count, set_r_find_count;
    set_find_case: bool = set_find_case, set_r_find_case;
    set_find_only: bool = set_find_only, set_r_find_only;
}

impl Col<'_> {
    /// 目前顯示中內容的捲動位置（往下捲是負的）
    pub fn view_y(&self) -> f32 { if self.is_json() { self.json_scroll_y() } else { self.scroll_y() } }
    pub fn set_view_y(&self, y: f32) { if self.is_json() { self.set_json_scroll_y(y) } else { self.set_scroll_y(y) } }
    /// 能往下捲多少
    pub fn max_scroll(&self) -> f32 {
        let (content, view) = if self.is_json() { (self.json_content_height(), self.json_view_h()) } else { (self.content_height(), self.viewport_height()) };
        (content - view).max(0.0)
    }
}

/// 同步與差異的狀態
#[derive(Default)]
pub struct Linked {
    /// 這一欄剛被程式捲動（載入、另一欄帶著走），這段時間它的捲動不再帶別人
    quiet: [Option<Instant>; 2],
    /// 算好的差異和它比的兩份
    diff: Option<(Arc<Tree>, Arc<Tree>, Arc<Diff>)>,
    /// 正在背景比較的兩份
    comparing: Option<(usize, usize)>,
    at: Option<usize>,
    pub diff_on: bool,
}

/// 兩份加起來比這個大就丟到背景比
const BIG: usize = 3_000_000;
const ECHO: Duration = Duration::from_millis(150);

fn key(t: &Arc<Tree>) -> usize { Arc::as_ptr(t) as usize }

impl Ctl {
    pub fn col<'a>(&self, ui: &'a AppWindow, i: usize) -> Col<'a> { Col { ui, i } }

    /// 把分割狀態交給畫面
    pub fn show_split(&self) {
        let Some(ui) = self.ui() else { return };
        let st = self.st.borrow();
        ui.set_split(st.split);
        ui.set_focus_col(st.focus as i32);
        ui.set_has_left(st.tab_of(LEFT).is_some());
        ui.set_has_right(st.tab_of(RIGHT).is_some());
        // 狀態列的「原文」：有焦點那一欄是 md 才有
        let md = st.tab_of(st.focus).and_then(|i| st.tabs.get(i)).filter(|t| !crate::json::is_json(&t.path));
        ui.set_can_source(md.is_some());
        ui.set_source_on(md.is_some_and(|t| t.raw[st.focus] != 0));
    }

    /// 滑鼠在內容區按下：那一欄拿焦點（座標是視窗的邏輯座標）
    pub fn pointer_down(&self, x: f32, y: f32) {
        let Some(ui) = self.ui() else { return };
        crate::windows::touch(self);
        if y <= 36.0 || ui.get_viewer_open() || ui.get_menu_open() || ui.get_settings_open() { return; }
        let height = ui.window().size().to_logical(ui.window().scale_factor()).height;
        if y >= height - 24.0 { return; }
        if !self.st.borrow().split { return; }
        self.set_focus(if x > ui.get_col_width() { RIGHT } else { LEFT });
    }

    pub fn set_focus(&self, c: usize) {
        {
            let mut st = self.st.borrow_mut();
            if !st.split || st.focus == c { return; }
            let other = st.other;
            st.other = st.active;
            st.active = other;
            st.focus = c;
        }
        self.counts_focus_changed();
        self.show_split();
        self.refresh_tabs();
        self.show_title();
    }

    /// 開成兩欄。`tab`＝右欄要顯示的分頁（預設和左欄同一個），焦點到 `focus`
    pub fn open_split(&self, tab: Option<usize>, focus: usize) {
        if self.st.borrow().active.is_none() { return; }
        self.remember_scroll();
        let was = self.st.borrow().split;
        self.set_focus(LEFT);
        let right = {
            let mut st = self.st.borrow_mut();
            let Some(left) = st.active else { return };
            let right = tab.unwrap_or(left);
            // 右欄接著左欄現在看的地方
            if !was && right == left {
                if let Some(t) = st.tabs.get_mut(right) { t.scroll[RIGHT] = t.scroll[LEFT]; t.memory[RIGHT] = t.memory[LEFT].clone(); t.raw[RIGHT] = t.raw[LEFT]; }
            }
            st.split = true;
            st.other = Some(right);
            right
        };
        // 左欄同一個分頁的展開狀態先記下來，右欄照著開
        if !was { self.copy_memory(right); }
        self.show_split();
        self.load_view(RIGHT, false);
        self.set_focus(focus);
        self.refresh_tabs();
    }

    /// 右欄要開和左欄同一個 JSON：把左欄現在的展開狀態抄過去
    fn copy_memory(&self, right: usize) {
        let mut st = self.st.borrow_mut();
        if st.active != Some(right) { return; }
        if let Some(m) = self.json[LEFT].memory() { if let Some(t) = st.tabs.get_mut(right) { t.memory[RIGHT] = Some(m); } }
    }

    /// 回到單欄，留下有焦點那一欄的分頁
    pub fn close_split(&self) {
        let Some(ui) = self.ui() else { return };
        if !self.st.borrow().split { return; }
        self.remember_scroll();
        let reload = {
            let mut st = self.st.borrow_mut();
            let keep = st.active;
            let reload = st.focus == RIGHT;
            if reload {
                if let Some(t) = keep.and_then(|i| st.tabs.get_mut(i)) { t.scroll[LEFT] = t.scroll[RIGHT]; t.memory[LEFT] = None; t.raw[LEFT] = t.raw[RIGHT]; }
            }
            st.split = false;
            st.focus = LEFT;
            st.other = None;
            reload
        };
        // 右欄的展開狀態搬到左欄
        let moved = reload.then(|| self.json[RIGHT].memory()).flatten();
        self.clear_column(&ui, RIGHT);
        if reload {
            self.clear_column(&ui, LEFT);
            if let Some(m) = moved { let mut st = self.st.borrow_mut(); if let Some(i) = st.active { if let Some(t) = st.tabs.get_mut(i) { t.memory[LEFT] = Some(m); } } }
        }
        self.show_split();
        self.refresh_tabs();
        if reload { self.load_view(LEFT, false); }
        self.show_title();
        self.update_diff();
    }

    /// 這一欄不放東西了
    pub fn clear_column(&self, ui: &AppWindow, c: usize) {
        self.find_close(c);
        self.clear_selection(c);
        self.leave_json(c);
        self.count_reset(c, false);
        crate::loader::clear(ui, self.slot(c));
        self.col(ui, c).set_is_json(false);
    }

    /// 「原文＋樹」：同一個檔案左邊樹、右邊原文
    pub fn raw_beside(&self, tab: usize) {
        let Some(ui) = self.ui() else { return };
        if tab >= self.st.borrow().tabs.len() { return; }
        self.remember_scroll();
        self.set_focus(LEFT);
        let (reload_left, split) = {
            let mut st = self.st.borrow_mut();
            let reload = st.active != Some(tab) || st.tabs[tab].raw[LEFT] != 0;
            let split = st.split;
            if st.active != Some(tab) { st.tabs[tab].scroll[LEFT] = 0.0; }
            st.active = Some(tab);
            st.tabs[tab].raw = [0, 1];
            st.tabs[tab].scroll[RIGHT] = 0.0;
            st.split = true;
            st.other = Some(tab);
            st.linked_sync = true;
            (reload, split)
        };
        ui.set_sync_on(true);
        self.show_split();
        if split { self.clear_column(&ui, RIGHT); }
        if reload_left {
            // 左欄原本就是這個檔案的原文：換成樹
            if self.col(&ui, LEFT).json_raw() && self.json[LEFT].path_is(&self.st.borrow().tabs[tab].path) { self.leave_raw(LEFT); } else { self.load_view(LEFT, false); }
        }
        self.load_view(RIGHT, false);
        self.refresh_tabs();
    }

    pub fn split_act(&self, op: i32) {
        match op {
            1 => {
                let on = { let mut st = self.st.borrow_mut(); st.linked_sync = !st.linked_sync; st.linked_sync };
                if let Some(ui) = self.ui() { ui.set_sync_on(on); }
                if on { let f = self.st.borrow().focus; self.sync_scroll(f); } else { for p in &self.json { p.unlink(); } }
            }
            2 => {
                { let mut l = self.linked.borrow_mut(); l.diff_on = !l.diff_on; l.at = None; }
                self.update_diff();
            }
            3 => self.diff_step(1),
            4 => self.diff_step(-1),
            5 => if self.st.borrow().split { self.close_split() } else { self.open_split(None, RIGHT) },
            _ => {}
        }
    }

    pub fn tab_act(&self, tab: i32, op: i32) {
        let Ok(tab) = usize::try_from(tab) else { return };
        let Some(path) = self.st.borrow().tabs.get(tab).map(|t| t.path.clone()) else { return };
        let Some(ui) = self.ui() else { return };
        match op {
            0 => ui.set_menu_tab_exists(path.is_file()),
            1 => self.open_split(Some(tab), RIGHT),
            2 => self.raw_beside(tab),
            3 if path.is_file() => crate::app::reveal_in_folder(&path),
            // 等選單自己的事件處理完再開視窗
            5 => { let id = self.id; slint::Timer::single_shot(Duration::ZERO, move || { if let Some(c) = crate::windows::get(id) { crate::windows::move_to_new(&c, tab, None); } }); }
            6 => self.close(tab as i32),
            7 => self.close_where(tab, |i| i != tab),
            8 => self.close_where(tab, |i| i < tab),
            9 => self.close_where(tab, |i| i > tab),
            4 if path.is_file() => {
                self.copy_text(path.display().to_string(), crate::i18n::Key::PathCopied);
            }
            _ => {}
        }
    }

    // ---- 同步捲動 ----

    /// 這一欄接下來一小段時間的捲動是程式造成的
    pub fn hush(&self, c: usize, ms: u64) { self.linked.borrow_mut().quiet[c] = Some(Instant::now() + Duration::from_millis(ms)); }

    /// 第 `c` 欄捲動了
    pub fn scrolled(&self, c: usize) {
        if self.linked.borrow().quiet[c].is_some_and(|t| Instant::now() < t) { return; }
        self.sync_scroll(c);
    }

    /// 另一欄跟著第 `c` 欄：兩邊是不同的 JSON 就捲到同一個路徑，兩邊是 md 就照比例
    fn sync_scroll(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        { let st = self.st.borrow(); if !st.split || !st.linked_sync || st.hidden { return; } }
        let o = 1 - c;
        let (from, to) = (self.col(&ui, c), self.col(&ui, o));
        let y = -from.view_y();
        let target = match (from.is_json(), to.is_json()) {
            (false, false) => {
                let max = from.max_scroll();
                if max <= 0.5 { return; }
                (y / max).clamp(0.0, 1.0) * to.max_scroll()
            }
            (true, true) => {
                let h = ui.get_json_row_h();
                if y < 0.5 { 0.0 } else {
                    let row = (y / h) as usize;
                    let Some(to_row) = self.json[c].matching_row(&self.json[o], row) else { return };
                    (to_row as f32 * h + (y - row as f32 * h)).min(to.max_scroll())
                }
            }
            _ => return,
        };
        if (target + to.view_y()).abs() < 1.0 { return; }
        self.hush(o, ECHO.as_millis() as u64);
        to.set_view_y(-target);
    }

    // ---- JSON 差異 ----

    /// 分割、內容、開關有變：決定要不要比、比好就標上去
    pub fn update_diff(&self) {
        let Some(ui) = self.ui() else { return };
        let split = self.st.borrow().split;
        let pair = if split { self.json[LEFT].tree().zip(self.json[RIGHT].tree()).filter(|(a, b)| !Arc::ptr_eq(a, b)) } else { None };
        ui.set_can_diff(pair.is_some());
        let on = self.linked.borrow().diff_on;
        ui.set_diff_on(on);
        let Some((a, b)) = pair.filter(|_| on) else {
            for p in &self.json { p.set_diff(None); }
            let mut l = self.linked.borrow_mut();
            l.diff = None;
            l.at = None;
            ui.set_diff_count(SharedString::new());
            return;
        };
        let known = self.linked.borrow().diff.as_ref().filter(|d| Arc::ptr_eq(&d.0, &a) && Arc::ptr_eq(&d.1, &b)).map(|d| d.2.clone());
        if let Some(d) = known { return self.apply_diff(a, b, d); }
        if a.text.len() + b.text.len() < BIG {
            let d = Arc::new(diff::compare(&a, &b));
            return self.apply_diff(a, b, d);
        }
        let ids = (key(&a), key(&b));
        if self.linked.borrow().comparing == Some(ids) { return; }
        self.linked.borrow_mut().comparing = Some(ids);
        for p in &self.json { p.set_diff(None); }
        ui.set_diff_count(crate::i18n::t(crate::i18n::Key::Comparing).into());
        let id = self.id;
        std::thread::spawn(move || {
            let d = Arc::new(diff::compare(&a, &b));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(c) = crate::windows::get(id) else { return };
                c.linked.borrow_mut().comparing = None;
                let still = c.json[LEFT].tree().is_some_and(|t| Arc::ptr_eq(&t, &a)) && c.json[RIGHT].tree().is_some_and(|t| Arc::ptr_eq(&t, &b));
                if still { c.linked.borrow_mut().diff = Some((a, b, d)); }
                c.update_diff();
            });
        });
    }

    fn apply_diff(&self, a: Arc<Tree>, b: Arc<Tree>, d: Arc<Diff>) {
        let Some(ui) = self.ui() else { return };
        self.json[LEFT].set_diff(Some((d.clone(), LEFT)));
        self.json[RIGHT].set_diff(Some((d.clone(), RIGHT)));
        let mut l = self.linked.borrow_mut();
        if l.at.is_some_and(|i| i >= d.steps.len()) { l.at = None; }
        let n = d.steps.len();
        ui.set_diff_count(match l.at { Some(i) => format!("{}/{n}", i + 1), None if n == 0 => crate::i18n::t(crate::i18n::Key::Same).to_string(), None => crate::i18n::f(crate::i18n::plural(n, crate::i18n::Key::DiffsOne, crate::i18n::Key::Diffs), &[&n]) }.into());
        l.diff = Some((a, b, d));
    }

    /// 下一個／上一個差異：兩邊都展開到那裡、捲到中間
    pub fn diff_step(&self, dir: i32) {
        let Some(ui) = self.ui() else { return };
        if !self.linked.borrow().diff_on { return; }
        let (step, label) = {
            let mut l = self.linked.borrow_mut();
            let Some(d) = l.diff.as_ref().map(|d| d.2.clone()) else { return };
            let n = d.steps.len() as i64;
            if n == 0 { return; }
            let next = match l.at { Some(i) => (i as i64 + i64::from(dir)).rem_euclid(n), None if dir > 0 => 0, None => n - 1 } as usize;
            l.at = Some(next);
            (d.steps[next], format!("{}/{n}", next + 1))
        };
        ui.set_diff_count(label.into());
        for (c, node) in [(LEFT, step.left), (RIGHT, step.right)] {
            self.hush(c, 400);
            self.json[c].go(self.col(&ui, c), node as usize);
        }
    }
}
