//! Ctrl+F 搜尋：比對、狀態、md 的螢光標示與捲動。JSON 的標示在列要畫的時候才做（見 `json`）。
//! 打字就搜；大檔分批在事件迴圈的空檔做，先顯示前面的結果。

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, SharedString};

use crate::app::Ctl;
use crate::blocks::BlockModel;
use crate::columns::Col;
use crate::{preview, AppWindow, MdCell, PreviewBlock, Theme};

/// 一批最多做這麼久，之後讓介面處理事件
const SLICE: Duration = Duration::from_millis(8);

/// `needle` 在 `hay` 裡不重疊的位置（位元組區間）。`case`＝區分大小寫
pub fn find(hay: &str, needle: &str, case: bool) -> Vec<Range<usize>> {
    if needle.is_empty() || needle.len() > hay.len() * 4 { return Vec::new(); }
    // 沒有大小寫之分的字（中文、數字、符號）直接比
    if case || needle.chars().all(|c| !c.is_lowercase() && !c.is_uppercase()) {
        return hay.match_indices(needle).map(|(i, m)| i..i + m.len()).collect();
    }
    let mut out = Vec::new();
    if needle.is_ascii() {
        // ASCII 的位元組不會出現在其他字的中間
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        let (low, up) = (n[0].to_ascii_lowercase(), n[0].to_ascii_uppercase());
        let mut i = 0;
        while i + n.len() <= h.len() {
            if (h[i] == low || h[i] == up) && h[i..i + n.len()].eq_ignore_ascii_case(n) { out.push(i..i + n.len()); i += n.len(); } else { i += 1; }
        }
        return out;
    }
    let want: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let mut skip = 0;
    for (i, _) in hay.char_indices() {
        if i < skip { continue; }
        let mut w = 0;
        for (j, c) in hay[i..].char_indices() {
            if !c.to_lowercase().all(|l| { let ok = want.get(w) == Some(&l); w += 1; ok }) { break; }
            if w == want.len() { skip = i + j + c.len_utf8(); out.push(i..skip); break; }
        }
    }
    out
}

/// 螢光底色（0xAARRGGBB）：一般的命中淡黃，目前這一個深橘
pub fn color(dark: bool, current: bool) -> u32 {
    match (dark, current) { (false, false) => 0x80F5C534, (false, true) => 0xE0EE8A2A, (true, false) => 0x6ED2A82C, (true, true) => 0xD0C8681C }
}

/// 一個命中。md：第幾塊、塊裡哪裡（0＝整塊的字，1 起＝表格第幾格）、位元組區間。
/// JSON：節點（原文模式是行號）、0 鍵／1 值／2 原文行
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit { pub item: u32, pub part: u32, pub start: u32, pub end: u32 }

#[derive(Default)]
pub struct Finder {
    pub open: bool,
    pub case: bool,
    /// JSON：只顯示命中和它的上層
    pub only: bool,
    pub query: String,
    pub hits: Vec<Hit>,
    pub current: usize,
    /// 掃到第幾塊／第幾個節點
    pub cursor: usize,
    /// 找到第一批就跳過去
    jump: bool,
    /// 重新載入之後要回到第幾個
    keep: Option<usize>,
    /// 標過的區塊、表格格子原本的樣子
    blocks: HashMap<usize, PreviewBlock>,
    cells: HashMap<(usize, u32), MdCell>,
    /// 還沒標的區塊
    apply: VecDeque<usize>,
    generation: u64,
    pub busy: bool,
}

impl Finder {
    fn count_label(&self) -> String {
        if self.query.is_empty() { return String::new(); }
        let more = if self.busy { "…" } else { "" };
        if self.hits.is_empty() { format!("0/0{more}") } else { format!("{}/{}{more}", self.current + 1, self.hits.len()) }
    }

    /// 這一塊的命中（`hits` 照塊號排）
    fn of_block(&self, i: usize) -> Range<usize> {
        let a = self.hits.partition_point(|h| (h.item as usize) < i);
        a..a + self.hits[a..].partition_point(|h| h.item as usize == i)
    }
}

/// 一塊裡要搜的字：(哪裡, 畫面上的字)
fn texts(b: &PreviewBlock, mut f: impl FnMut(u32, &str)) {
    match b.kind {
        preview::TABLE => {
            let mut part = 0;
            for r in b.rows.iter() { for c in r.cells.iter() { part += 1; f(part, &c.rich.raw_text()); } }
        }
        preview::RULE | preview::IMAGE | preview::DIAGRAM => {}
        _ => f(0, &b.rich.raw_text()),
    }
}

fn cell_at(b: &PreviewBlock, part: u32) -> Option<(slint::ModelRc<MdCell>, usize)> {
    let mut left = part.checked_sub(1)? as usize;
    for r in b.rows.iter() {
        if left < r.cells.row_count() { return Some((r.cells, left)); }
        left -= r.cells.row_count();
    }
    None
}

impl Finder {
    /// 重標第 `i` 塊（沒有命中就還原）
    fn paint(&mut self, col: Col, i: usize) {
        let model = col.blocks();
        let Some(rows) = model.as_any().downcast_ref::<BlockModel>() else { return };
        let Some(now) = rows.raw(i) else { return };
        let dark = col.ui.global::<Theme>().get_dark();
        let range = self.of_block(i);
        let marks = |part: u32| -> Vec<(Range<usize>, u32)> {
            range.clone().filter(|&k| self.hits[k].part == part).map(|k| { let h = self.hits[k]; (h.start as usize..h.end as usize, color(dark, k == self.current)) }).collect()
        };
        if now.kind == preview::TABLE {
            let mut parts: Vec<u32> = range.clone().map(|k| self.hits[k].part).collect();
            parts.dedup();
            let painted: Vec<_> = parts.into_iter().map(|p| (p, marks(p))).collect();
            for (part, marks) in painted {
                let Some((cells, c)) = cell_at(&now, part) else { continue };
                let Some(cell) = cells.row_data(c) else { continue };
                let original = self.cells.entry((i, part)).or_insert(cell).clone();
                cells.set_row_data(c, MdCell { rich: original.rich.highlighted(&marks), ..original });
            }
            rows.touch(i);
            return;
        }
        let marks = marks(0);
        if marks.is_empty() { return; }
        let original = self.blocks.entry(i).or_insert(now).clone();
        let rich = original.rich.highlighted(&marks);
        model.set_row_data(i, PreviewBlock { rich, ..original });
    }

    /// 清掉畫面上的標示
    fn unpaint(&mut self, col: Col) {
        let model = col.blocks();
        let rows = model.as_any().downcast_ref::<BlockModel>();
        for ((i, part), cell) in self.cells.drain() {
            let Some(rows) = rows else { continue };
            if let Some((cells, c)) = rows.raw(i).and_then(|b| cell_at(&b, part)) { cells.set_row_data(c, cell); rows.touch(i); }
        }
        for (i, b) in self.blocks.drain() { if i < model.row_count() { model.set_row_data(i, b); } }
        self.apply.clear();
    }
}

/// 估一塊大概多高（捲到命中時用；ListView 的列高要畫了才知道）
fn height(b: &PreviewBlock, width: f32, font: f32, lh: f32, zoom: f32) -> f32 {
    let lines = |s: &str, font: f32, width: f32| (preview::text_em(s) * font / width.max(font)).ceil().max(1.0);
    let pad = 12.0 * zoom;
    match b.kind {
        preview::HEADING => { let f = font / 15.0 * match b.level { 1 => 26.0, 2 => 21.0, 3 => 18.0, _ => 16.0 }; lines(&b.plain, f, width) * f * lh.min(1.3) * 1.15 + pad }
        preview::CODE => b.text.split('\n').map(|l| lines(l, 13.0 * zoom, width - 24.0)).sum::<f32>() * 15.5 * zoom + 24.0 + pad,
        preview::TABLE => b.rows.row_count() as f32 * (font * 1.4 + 14.0 * zoom) + pad,
        preview::SOURCE => lines(&b.plain, 13.0 * zoom, width) * 17.0 * zoom,
        preview::RULE => 1.0 + pad,
        preview::IMAGE | preview::DIAGRAM => { let w = (b.img_w * zoom).min(width); if b.img_w > 0.0 { w * b.img_h / b.img_w + pad } else { font * 1.5 + pad } }
        preview::ITEM => lines(&b.plain, font, width - 28.0 * zoom) * font * lh.min(1.35) * 1.15 + 2.0 * zoom,
        _ => lines(&b.plain, font, width) * font * lh * 1.15 + pad,
    }
}

/// 命中在塊裡大概多下面
fn offset_in(b: &PreviewBlock, hit: Hit, width: f32, font: f32, lh: f32, zoom: f32) -> f32 {
    match b.kind {
        preview::SOURCE => 8.0 * zoom,
        preview::TABLE => {
            let cols = b.cols.row_count().max(1);
            let row = (hit.part.max(1) as usize - 1) / cols;
            (row as f32 + 0.5) * (font * 1.4 + 14.0 * zoom)
        }
        preview::CODE => {
            let head = &b.text[..(hit.start as usize).min(b.text.len())];
            let mut b2 = b.clone();
            b2.text = head.into();
            height(&b2, width, font, lh, zoom) - 24.0 * zoom
        }
        _ => {
            let raw = b.rich.raw_text();
            let head = raw.get(..hit.start as usize).unwrap_or(&raw);
            let mut b2 = b.clone();
            b2.plain = head.into();
            (height(&b2, width, font, lh, zoom) - 12.0 * zoom).max(font * 0.7)
        }
    }
}

/// 把目前這一個捲到畫面中間
fn center(col: Col, hit: Hit) {
    let ui = col.ui;
    let model = col.blocks();
    let i = hit.item as usize;
    let Some(b) = model.row_data(i) else { return };
    let t = ui.global::<Theme>();
    let zoom = ui.get_zoom();
    let (font, lh) = (t.get_reading_size() * zoom, t.get_reading_lh());
    let width = (col.width() - 72.0 * zoom).max(100.0);
    let view = col.viewport_height();
    // 這一塊的頂端要落在畫面頂端下面多少
    let mut above = view / 2.0 - offset_in(&b, hit, width, font, lh, zoom);
    let (mut first, mut cut) = (i, (-above).max(0.0));
    while above > 0.0 && first > 0 {
        first -= 1;
        let h = model.row_data(first).map_or(0.0, |b| height(&b, width, font, lh, zoom));
        if h >= above { cut = h - above; }
        above -= h;
    }
    i_slint_core::model::request_listview_anchor(&model, first, cut as _);
    // 讓清單重排（要求的位置在下一次排版才用）
    col.set_scroll_y(col.scroll_y() - 0.5);
}

/// 搜尋列的狀態
pub struct Carry { pub query: String, pub current: usize, pub case: bool, pub only: bool }

impl Ctl {
    /// 介面來的（第 `c` 欄）：0 Ctrl+F、1 下一個、2 上一個、3 關閉、4 區分大小寫、5 只顯示命中、6 搜尋字改了
    pub fn find_act(&self, c: usize, op: i32) {
        self.set_focus(c);
        match op {
            0 => self.find_open(c),
            1 => self.find_step(c, 1),
            2 => self.find_step(c, -1),
            3 => self.find_close(c),
            4 | 5 => {
                let Some(ui) = self.ui() else { return };
                let (case, only) = { let mut f = self.find[c].borrow_mut(); if op == 4 { f.case = !f.case; } else { f.only = !f.only; } (f.case, f.only) };
                self.col(&ui, c).set_find_case(case);
                self.col(&ui, c).set_find_only(only);
                self.find_restart(c, true);
            }
            6 => {
                let Some(ui) = self.ui() else { return };
                let query = self.col(&ui, c).find_text().to_string();
                if self.find[c].borrow().query == query { return; }
                self.remember_query(c, &query);
                self.find[c].borrow_mut().query = query;
                self.find_restart(c, true);
            }
            _ => {}
        }
    }

    fn remember_query(&self, c: usize, q: &str) {
        let mut st = self.st.borrow_mut();
        if let Some(i) = st.tab_of(c) { if let Some(t) = st.tabs.get_mut(i) { t.query = q.to_string(); } }
    }

    fn find_open(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        if self.st.borrow().tab_of(c).is_none() { return; }
        let selected = self.take_selected_query(c).unwrap_or_default();
        let selected = selected.as_str();
        let was = self.find[c].borrow().open;
        let query = if !selected.is_empty() && !selected.contains('\n') && selected.len() <= 200 { selected.to_string() }
            else if was { self.find[c].borrow().query.clone() }
            else { let st = self.st.borrow(); st.tab_of(c).and_then(|i| st.tabs.get(i)).map(|t| t.query.clone()).unwrap_or_default() };
        let changed = !was || self.find[c].borrow().query != query;
        { let mut f = self.find[c].borrow_mut(); f.open = true; f.query = query.clone(); }
        self.remember_query(c, &query);
        self.col(&ui, c).set_find_text(SharedString::from(query));
        self.col(&ui, c).set_find_open(true);
        ui.invoke_focus_find(c as i32);
        if changed { self.find_restart(c, true); }
    }

    /// 搜尋列開著的話：現在的字、第幾個、區分大小寫、只顯示命中（分頁搬到別的視窗時帶過去）
    pub fn find_state(&self, c: usize) -> Option<Carry> {
        let f = self.find[c].borrow();
        f.open.then(|| Carry { query: f.query.clone(), current: f.current, case: f.case, only: f.only })
    }

    /// 照帶過來的狀態打開搜尋列。不捲到命中處：畫面位置照原本的
    pub fn find_resume(&self, c: usize, carry: Carry) {
        let Some(ui) = self.ui() else { return };
        { let mut f = self.find[c].borrow_mut(); f.open = true; f.query = carry.query.clone(); f.case = carry.case; f.only = carry.only; f.keep = Some(carry.current); }
        let col = self.col(&ui, c);
        col.set_find_case(carry.case);
        col.set_find_only(carry.only);
        col.set_find_text(SharedString::from(carry.query));
        col.set_find_open(true);
        self.find_restart(c, false);
    }

    pub fn find_close(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        if !self.find[c].borrow().open { return; }
        self.find_clear(&ui, c);
        self.find[c].borrow_mut().open = false;
        self.col(&ui, c).set_find_open(false);
        ui.invoke_focus_content();
    }

    /// 拿掉所有標示和結果
    fn find_clear(&self, ui: &AppWindow, c: usize) {
        {
            let mut f = self.find[c].borrow_mut();
            f.generation += 1;
            f.unpaint(self.col(ui, c));
            f.hits.clear();
            f.cursor = 0;
            f.current = 0;
            f.busy = false;
        }
        self.json[c].set_mark(None);
        self.col(ui, c).set_find_count(SharedString::new());
    }

    /// 換內容之前：重新載入（`keep`）把標示拿掉、等新內容好了再搜；換分頁就關掉
    pub fn find_before_load(&self, c: usize, keep: bool) {
        if !self.find[c].borrow().open { return; }
        if !keep { return self.find_close(c); }
        let Some(ui) = self.ui() else { return };
        let at = self.find[c].borrow().current;
        self.find_clear(&ui, c);
        self.find[c].borrow_mut().keep = Some(at);
    }

    pub fn find_after_load(&self, c: usize) {
        if self.find[c].borrow().keep.is_some() { self.find_restart(c, false); }
    }

    /// 重搜一次；`jump`＝找到就跳到第一個
    pub fn find_restart(&self, c: usize, jump: bool) {
        let Some(ui) = self.ui() else { return };
        if !self.find[c].borrow().open { return; }
        let col = self.col(&ui, c);
        let keep = self.find[c].borrow_mut().keep.take();
        self.find_clear(&ui, c);
        let reload = keep.is_some();
        let generation = {
            let mut f = self.find[c].borrow_mut();
            f.keep = keep;
            f.jump = jump;
            f.busy = !f.query.is_empty();
            let mark = (!f.query.is_empty()).then(|| crate::json::Mark { needle: f.query.clone(), case: f.case, current: None, dark: ui.global::<Theme>().get_dark() });
            if col.is_json() { self.json[c].set_mark(mark); }
            f.generation
        };
        if col.is_json() { self.json_filter(&ui, c, false); }
        // 重新載入的大檔要等整份換上去
        if reload && !col.is_json() { return self.find_later(c, generation, 5); }
        self.find_tick(c, generation);
    }

    fn find_later(&self, c: usize, generation: u64, ms: u64) {
        let id = self.id;
        slint::Timer::single_shot(Duration::from_millis(ms), move || { if let Some(ctl) = crate::windows::get(id) { ctl.find_tick(c, generation); } });
    }

    /// 做一批：往下掃、把掃到的標上去
    fn find_tick(&self, c: usize, generation: u64) {
        let Some(ui) = self.ui() else { return };
        let col = self.col(&ui, c);
        let find = &self.find[c];
        if find.borrow().generation != generation { return; }
        if !find.borrow().busy { col.set_find_count(find.borrow().count_label().into()); return; }
        let json = col.is_json();
        let loading = if json { self.json[c].parsing() } else { crate::loader::pending(self.slot(c)) };
        // 重新載入：舊內容還在畫面上
        if loading && (json || find.borrow().keep.is_some()) { return self.find_later(c, generation, 20); }
        let start = Instant::now();
        let done = if json {
            let (case, query) = { let f = find.borrow(); (f.case, f.query.clone()) };
            let mut f = find.borrow_mut();
            let f = &mut *f;
            self.json[c].scan(&query, case, &mut f.cursor, &mut f.hits, start + SLICE)
        } else {
            let mut f = find.borrow_mut();
            let model = col.blocks();
            while f.cursor < model.row_count() && start.elapsed() < SLICE {
                let i = f.cursor;
                f.cursor += 1;
                let Some(b) = model.as_any().downcast_ref::<BlockModel>().and_then(|m| m.raw(i)) else { continue };
                let before = f.hits.len();
                let (query, case) = (std::mem::take(&mut f.query), f.case);
                texts(&b, |part, text| for r in self::find(text, &query, case) { f.hits.push(Hit { item: i as u32, part, start: r.start as u32, end: r.end as u32 }) });
                f.query = query;
                if f.hits.len() > before { f.apply.push_back(i); }
            }
            f.cursor >= model.row_count() && !loading
        };
        // 要回到第幾個（重新載入）要等掃到那裡
        let jump = {
            let mut f = find.borrow_mut();
            let want = f.keep.unwrap_or(0);
            if !f.hits.is_empty() && (f.hits.len() > want || done) && (f.jump || f.keep.is_some()) {
                f.current = want.min(f.hits.len() - 1);
                let scroll = f.jump;
                f.jump = false;
                f.keep = None;
                Some(scroll)
            } else {
                if done { f.keep = None; }
                None
            }
        };
        if json && find.borrow().only && (done || jump.is_some()) { self.json_filter(&ui, c, true); }
        if let Some(scroll) = jump { self.find_show(&ui, c, None, scroll); }
        let more = if json { false } else {
            let mut f = find.borrow_mut();
            while start.elapsed() < SLICE * 2 { let Some(i) = f.apply.pop_front() else { break }; f.paint(col, i); }
            !f.apply.is_empty()
        };
        find.borrow_mut().busy = !done || more;
        col.set_find_count(find.borrow().count_label().into());
        if !done || more { self.find_later(c, generation, if loading { 15 } else { 1 }); }
    }

    fn json_filter(&self, ui: &AppWindow, c: usize, on: bool) {
        let f = self.find[c].borrow();
        let nodes = (on && f.only && !f.query.is_empty()).then(|| f.hits.iter().map(|h| h.item).collect::<Vec<_>>());
        self.json[c].filter(nodes.as_deref());
        self.col(ui, c).set_json_current(self.json[c].current_row());
    }

    /// 把目前這一個標深、（`scroll`）捲到中間。`old`＝原本的那一個
    fn find_show(&self, ui: &AppWindow, c: usize, old: Option<Hit>, scroll: bool) {
        let Some(hit) = ({ let f = self.find[c].borrow(); f.hits.get(f.current).copied() }) else { return };
        let col = self.col(ui, c);
        // 搜尋造成的捲動不帶著另一欄跑（兩邊的搜尋各自獨立）
        if scroll { self.hush(c, 300); }
        if col.is_json() {
            self.json[c].show_hit(col, hit, scroll);
        } else {
            let mut f = self.find[c].borrow_mut();
            if let Some(o) = old { if o.item != hit.item { f.paint(col, o.item as usize); } }
            f.paint(col, hit.item as usize);
            drop(f);
            if scroll { center(col, hit); }
        }
    }

    pub fn find_step(&self, c: usize, dir: i32) {
        let Some(ui) = self.ui() else { return };
        if !self.find[c].borrow().open { return self.find_open(c); }
        let old = {
            let mut f = self.find[c].borrow_mut();
            let n = f.hits.len() as i64;
            if n == 0 { return; }
            let old = f.hits[f.current];
            f.current = (f.current as i64 + i64::from(dir)).rem_euclid(n) as usize;
            old
        };
        self.find_show(&ui, c, Some(old), true);
        self.col(&ui, c).set_find_count(self.find[c].borrow().count_label().into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: &str, n: &str, case: bool) -> Vec<String> { find(h, n, case).into_iter().map(|r| format!("{}@{}", &h[r.clone()], r.start)).collect() }

    #[test] fn matching() {
        assert_eq!(at("Hello hELLo", "hello", false), ["Hello@0", "hELLo@6"]);
        assert_eq!(at("Hello hELLo", "hELLo", true), ["hELLo@6"]);
        assert_eq!(at("中文搜尋，搜尋中文", "搜尋", false), ["搜尋@6", "搜尋@15"]);
        assert_eq!(at("ÉCOLE école", "école", false), ["ÉCOLE@0", "école@7"]);
        assert_eq!(at("aaaa", "aa", false), ["aa@0", "aa@2"]);
        assert_eq!(at("Ab中", "b中", false), ["b中@1"]);
        assert!(find("abc", "", false).is_empty() && find("a", "abcdefgh", false).is_empty());
    }

    #[test] fn searches_rendered_text() {
        let blocks = preview::blocks_live("# 標題\n\n**粗**體 和 [連結](http://example.org/x)\n\n| a | b |\n|---|---|\n| 1 | **格**子 |\n\n```\n程式碼 x\n```\n");
        let hits = |q: &str| { let mut out = Vec::new(); for (i, b) in blocks.iter().enumerate() { texts(b, |p, t| for _ in find(t, q, false) { out.push((i, p)) }); } out };
        assert_eq!(hits("粗體"), [(1, 0)]);
        assert_eq!(hits("**"), []);
        assert_eq!(hits("example"), [], "連結網址不算");
        assert_eq!(hits("格子"), [(2, 4)]);
        assert_eq!(hits("程式碼"), [(3, 0)]);
        assert_eq!(hits("標題"), [(0, 0)]);
        let rich = blocks[1].rich.highlighted(&[(0..6, 0x80ff0000)]);
        assert_eq!(rich.raw_text(), blocks[1].rich.raw_text());
        assert_ne!(rich, blocks[1].rich);
    }
}
