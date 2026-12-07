//! JSON 分頁：解析（`tree`）、展開狀態和列（`view`）、接到介面和分頁（這裡）。
//! 記憶體原則照 md：只有正在顯示的分頁留著解析結果，切走只記展開狀態。

pub mod diff;
pub mod raw;
pub mod select;
pub mod tree;
pub mod view;

use crate::i18n::{self, Key};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use slint::{ComponentHandle, Model, ModelNotify, ModelTracker, SharedString};

use crate::app::Ctl;
use crate::columns::Col;
use crate::search::{self, Hit};
use crate::{AppWindow, JsonRow};
use diff::Diff;
use raw::Layout;
use tree::Tree;
use view::{Change, Doc, Memory};

/// 比這個大的檔案丟到背景執行緒解析，介面先顯示「解析中」
const BACKGROUND: u64 = 1_500_000;
/// 一次增減超過這麼多列就整個重設（ListView 逐列增減太慢）
const RESET: usize = 500;

/// 分頁的 JSON 模式：樹、原文（要不要格式化看檔案）、格式化的原文、原樣的原文
pub const TREE: u8 = 0;
pub const AUTO: u8 = 1;
pub const PRETTY: u8 = 2;
pub const ORIGINAL: u8 = 3;

struct RawView {
    tree: Arc<Tree>,
    layout: Arc<Layout>,
    formatted: bool,
    /// 另一欄選的節點占哪幾列
    range: Option<(usize, usize)>,
}

/// 一欄的 JSON
#[derive(Default)]
pub struct Pane {
    doc: RefCell<Option<Doc>>,
    raw: RefCell<Option<RawView>>,
    path: RefCell<Option<PathBuf>>,
    /// 解析的是哪個時間的檔案
    mtime: Cell<Option<SystemTime>>,
    /// 換了檔案就加一，舊的背景結果丟掉
    generation: Cell<u64>,
    /// 另一欄正在解析同一個檔案：等它好了拿它的；值是要回到的捲動位置
    waiting: Cell<Option<f32>>,
    notify: ModelNotify,
    /// 框選的頭尾和底色
    selection: Cell<Option<(crate::select::Pos, crate::select::Pos, u32)>>,
    mark: RefCell<Option<Mark>>,
    /// 差異標示和自己是哪一邊
    diff: RefCell<Option<(Arc<Diff>, usize)>>,
}

/// 搜尋中：要標什麼、目前這一個是哪個（節點或行號, 0 鍵／1 值／2 原文行）
pub struct Mark { pub needle: String, pub case: bool, pub current: Option<(u32, u32)>, pub dark: bool }

impl Mark {
    /// `text` 裡有命中就回傳標好的字。命中在很後面時從它前面一點開始顯示
    fn styled(&self, text: &str, suffix: &str, at: (u32, u32)) -> Option<slint::StyledText> {
        let hits = search::find(text, &self.needle, self.case);
        let first = hits.first()?.start;
        let skip = if text[..first].chars().count() > FAR { text[..first].char_indices().rev().nth(40).map_or(0, |(i, _)| i) } else { 0 };
        let end = text[skip..].char_indices().nth(view::SHOWN).map_or(text.len(), |(i, _)| skip + i);
        let (head, tail) = (if skip > 0 { "…" } else { "" }, if end < text.len() { "…" } else { "" });
        let shown = format!("{head}{}{tail}{suffix}", &text[skip..end]);
        let color = search::color(self.dark, self.current == Some(at));
        let marks: Vec<_> = hits.iter().filter(|r| r.start >= skip && r.end <= end).map(|r| (r.start - skip + head.len()..r.end - skip + head.len(), color)).collect();
        Some(slint::StyledText::from_plain_text(&shown).highlighted(&marks))
    }
}

/// 值裡的命中超過這麼多字之後，改從它附近開始顯示
const FAR: usize = 60;

impl Model for Pane {
    type Data = JsonRow;
    fn row_count(&self) -> usize {
        if let Some(r) = self.raw.borrow().as_ref() { return r.layout.lines.len(); }
        self.doc.borrow().as_ref().map_or(0, |d| d.rows.len())
    }
    fn row_data(&self, i: usize) -> Option<JsonRow> {
        if i >= self.row_count() { return None; }
        let mark = self.mark.borrow();
        if let Some(r) = self.raw.borrow().as_ref() {
            let line = r.layout.line(&r.tree, i);
            let number = r.layout.lines[i].number;
            let mut row = JsonRow { value: line.into(), kind: -1, num: if number > 0 { number.to_string().into() } else { Default::default() }, ..Default::default() };
            if r.range.is_some_and(|(a, z)| (a..=z).contains(&i)) { row.tint = 1; }
            if let Some(s) = mark.as_ref().and_then(|m| m.styled(line, "", (i as u32, 2))) { row.value_hit = true; row.value_mark = s; }
            self.paint(&mut row, i);
            return Some(row);
        }
        let doc = self.doc.borrow();
        let d = doc.as_ref()?;
        let r = d.row(i);
        let mut row = JsonRow { depth: r.depth.min(10_000) as i32, key: r.key.into(), value: r.value.into(), kind: r.kind as i32, arrow: r.arrow as i32, index: r.index, ..Default::default() };
        let n = d.rows[i] as usize;
        if let Some((diff, side)) = self.diff.borrow().as_ref() {
            let side = if *side == 0 { &diff.left } else { &diff.right };
            row.tint = match side.status.get(n) { Some(&diff::CHANGED) => 2, Some(&diff::ADDED) => 3, Some(&diff::REMOVED) => 4, _ => 0 };
            row.dot = r.arrow == 1 && side.inside.get(n) == Some(&true);
        }
        if let Some(m) = mark.as_ref() {
            if let Some(s) = d.tree.key(n).filter(|_| !row.index).and_then(|k| m.styled(&k, ":", (n as u32, 0))) { row.key_hit = true; row.key_mark = s; }
            if !d.tree.expandable(n) { if let Some(s) = m.styled(d.tree.scalar(n), "", (n as u32, 1)) { row.value_hit = true; row.value_mark = s; } }
        }
        drop(doc);
        self.paint(&mut row, i);
        Some(row)
    }
    fn model_tracker(&self) -> &dyn ModelTracker { &self.notify }
    fn as_any(&self) -> &dyn Any { self }
}

impl Pane {
    fn changed(&self, c: Change) {
        if c.added + c.removed > RESET { return self.notify.reset(); }
        if c.removed > 0 { self.notify.row_removed(c.at, c.removed); }
        if c.added > 0 { self.notify.row_added(c.at, c.added); }
        if c.at > 0 { self.notify.row_changed(c.at - 1); }
    }

    /// 丟掉解析結果；回傳這個檔案的展開狀態好記在分頁上
    pub fn take(&self) -> Option<(PathBuf, Memory)> {
        self.generation.set(self.generation.get() + 1);
        self.waiting.set(None);
        self.selection.set(None);
        let path = self.path.borrow_mut().take();
        let doc = self.doc.borrow_mut().take();
        let had = self.raw.borrow_mut().take().is_some() | doc.is_some();
        self.diff.borrow_mut().take();
        if had { self.notify.reset(); }
        Some((path?, doc?.memory()))
    }

    pub fn memory(&self) -> Option<Memory> { self.doc.borrow().as_ref().map(Doc::memory) }

    pub fn tree(&self) -> Option<Arc<Tree>> { self.doc.borrow().as_ref().map(|d| d.tree.clone()) }

    pub fn path_is(&self, p: &Path) -> bool { self.path.borrow().as_deref() == Some(p) }

    pub fn set_diff(&self, diff: Option<(Arc<Diff>, usize)>) {
        let had = self.diff.borrow().is_some() || diff.is_some();
        *self.diff.borrow_mut() = diff;
        if had && self.raw.borrow().is_none() { self.notify.reset(); }
    }

    /// 拿掉另一欄帶來的標示
    pub fn unlink(&self) {
        let had = self.raw.borrow_mut().as_mut().is_some_and(|r| r.range.take().is_some());
        if had { self.notify.reset(); }
    }

    /// 展開到節點、選起來、捲到中間（原文就標出它的範圍）
    pub fn go(&self, col: Col, node: usize) {
        if self.raw.borrow().is_some() { return self.mark_node(col, node); }
        let (row, opened) = {
            let mut doc = self.doc.borrow_mut();
            let Some(d) = doc.as_mut() else { return };
            if node >= d.tree.len() { return; }
            let opened = d.reveal(node);
            d.current = d.row_near(node);
            (d.current, opened)
        };
        if opened { self.notify.reset(); }
        col.set_json_current(row as i32);
        center_row(col, row, self.row_count());
    }

    /// 原文：把節點的範圍淡淡標出、捲到看得到
    pub fn mark_node(&self, col: Col, node: usize) {
        let row = {
            let mut raw = self.raw.borrow_mut();
            let Some(r) = raw.as_mut() else { return };
            if node >= r.layout.spans.len() { return; }
            let range = r.layout.rows_of(node);
            r.range = Some(range);
            range
        };
        self.notify.reset();
        // 整段放得下就置中，放不下讓開頭在上面三分之一
        let h = col.ui.get_json_row_h();
        let view = col.json_view_h();
        let (a, z) = row;
        let size = (z - a + 1) as f32 * h;
        let y = if size < view * 0.66 { a as f32 * h - (view - size) / 2.0 } else { a as f32 * h - view * 0.2 };
        scroll_to(col, y, self.row_count());
    }

    /// 這一欄第 `row` 列的節點，在另一欄（照路徑）是第幾列
    pub fn matching_row(&self, other: &Pane, row: usize) -> Option<usize> {
        if self.raw.borrow().is_some() || other.raw.borrow().is_some() { return None; }
        let doc = self.doc.borrow();
        let d = doc.as_ref()?;
        let n = *d.rows.get(row)? as usize;
        let theirs = other.doc.borrow();
        let t = theirs.as_ref()?;
        // 同一份（同一個檔案兩欄都是樹）：節點編號就是
        let m = if Arc::ptr_eq(&d.tree, &t.tree) { n } else { d.tree.counterpart(n, &t.tree).0 };
        Some(t.row_near(m))
    }

    /// 開始或結束標示
    pub fn set_mark(&self, mark: Option<Mark>) {
        let had = self.mark.borrow().is_some() || mark.is_some();
        *self.mark.borrow_mut() = mark;
        if had { self.notify.reset(); }
    }

    pub fn parsing(&self) -> bool { self.busy() && self.doc.borrow().is_none() }

    /// 從 `cursor` 往下找命中的鍵和值，做到 `until` 為止；全部掃完回傳 true
    pub fn scan(&self, needle: &str, case: bool, cursor: &mut usize, hits: &mut Vec<Hit>, until: Instant) -> bool {
        let mut push = |item: usize, part: u32| hits.push(Hit { item: item as u32, part, start: 0, end: 0 });
        if let Some(r) = self.raw.borrow().as_ref() {
            while *cursor < r.layout.lines.len() {
                if (*cursor).is_multiple_of(256) && Instant::now() >= until { return false; }
                if !search::find(r.layout.line(&r.tree, *cursor), needle, case).is_empty() { push(*cursor, 2); }
                *cursor += 1;
            }
            return true;
        }
        let doc = self.doc.borrow();
        let Some(d) = doc.as_ref() else { return true };
        let t = &d.tree;
        while *cursor < t.len() {
            if (*cursor).is_multiple_of(256) && Instant::now() >= until { return false; }
            let n = *cursor;
            if t.index(n).is_none() && t.raw_key(n).is_some() {
                let raw = t.raw_key(n).unwrap_or_default();
                // 沒有跳脫的鍵不用另外組字串
                let found = if raw.contains('\\') { t.key(n).is_some_and(|k| !search::find(&k, needle, case).is_empty()) } else { !search::find(&raw[1..raw.len() - 1], needle, case).is_empty() };
                if found { push(n, 0); }
            }
            if !t.expandable(n) && !search::find(t.scalar(n), needle, case).is_empty() { push(n, 1); }
            *cursor += 1;
        }
        true
    }

    /// 只顯示這些節點和它們的上層；`None`＝照平常的展開狀態
    pub fn filter(&self, nodes: Option<&[u32]>) {
        let changed = {
            if self.raw.borrow().is_some() { return; }
            let mut doc = self.doc.borrow_mut();
            let Some(d) = doc.as_mut() else { return };
            if nodes.is_none() && !d.filtered() { false } else { d.set_filter(nodes); true }
        };
        if changed { self.notify.reset(); }
    }

    /// 標出目前這個命中：藏在收合裡的先展開，（`scroll`）捲到中間
    pub fn show_hit(&self, col: Col, hit: Hit, scroll: bool) {
        let old = match self.mark.borrow_mut().as_mut() { Some(m) => m.current.replace((hit.item, hit.part)), None => None };
        let raw = self.raw.borrow().is_some();
        let (row, opened, before) = if raw { (hit.item as usize, false, old.map(|o| o.0 as usize)) } else {
            let mut doc = self.doc.borrow_mut();
            let Some(d) = doc.as_mut() else { return };
            let opened = d.reveal(hit.item as usize);
            let row = d.row_near(hit.item as usize);
            if scroll { d.current = row; }
            (row, opened, old.map(|o| d.row_near(o.0 as usize)))
        };
        if opened { self.notify.reset(); } else {
            if let Some(b) = before { if b < self.row_count() { self.notify.row_changed(b); } }
            if row < self.row_count() { self.notify.row_changed(row); }
        }
        col.set_json_current(self.current_row());
        if scroll { center_row(col, row, self.row_count()); }
    }

    pub fn current_row(&self) -> i32 {
        if self.raw.borrow().is_some() { return -1; }
        self.doc.borrow().as_ref().map_or(-1, |d| d.current as i32)
    }

    /// 正在顯示（或正在解析）某個 JSON
    pub fn busy(&self) -> bool { self.path.borrow().is_some() }

    #[cfg(test)]
    pub fn loaded(&self) -> bool { self.doc.borrow().is_some() }
}

pub fn is_json(p: &Path) -> bool { p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) }

type Parsed = Result<Doc, Result<tree::Error, String>>;

fn read(path: &Path) -> Parsed {
    let bytes = std::fs::read(path).map_err(|e| Err(i18n::f(Key::CannotRead, &[&path.display(), &e])))?;
    let text = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    tree::parse(text).map(Doc::new).map_err(Ok)
}

fn clear_state(col: Col) {
    col.set_json_error(SharedString::new());
    col.set_json_error_before(SharedString::new());
    col.set_json_error_at(SharedString::new());
    col.set_json_error_after(SharedString::new());
    col.set_json_note(SharedString::new());
    col.set_json_raw(false);
    col.set_json_current(-1);
    col.set_json_scroll_y(0.0);
}

impl Ctl {
    /// 這一欄離開目前的 JSON：展開狀態記到分頁上
    pub fn leave_json(&self, c: usize) {
        let was = self.json[c].path.borrow().clone();
        if let Some((path, memory)) = self.json[c].take() {
            if let Some(t) = self.st.borrow_mut().tabs.iter_mut().find(|t| t.path == path) { t.memory[c] = Some(memory); }
        }
        // 另一欄在等這一欄解析：改成它自己解析
        let o = 1 - c;
        if let Some(y) = self.json[o].waiting.get() {
            if was.is_some() && *self.json[o].path.borrow() == was {
                let (Some(ui), Some(p)) = (self.ui(), was) else { return };
                self.load_json(&ui, o, p, y);
            }
        }
    }

    /// `y`＝要回到的捲動位置。另一欄開著同一個檔案就共用它解析好的那份
    pub fn load_json(&self, ui: &AppWindow, c: usize, path: PathBuf, y: f32) {
        let col = self.col(ui, c);
        clear_state(col);
        let pane = &self.json[c];
        pane.waiting.set(None);
        let generation = pane.generation.get();
        let meta = std::fs::metadata(&path).ok();
        let mtime = meta.as_ref().and_then(|m| m.modified().ok());
        *pane.path.borrow_mut() = Some(path.clone());
        pane.mtime.set(mtime);
        let other = &self.json[1 - c];
        if other.path_is(&path) && other.mtime.get() == mtime {
            if let Some(tree) = other.tree() {
                col.set_json_parsing(false);
                return self.finish_json(c, generation, Ok(Doc::shared(tree)), y);
            }
            if other.waiting.get().is_none() && col_parsing(ui, 1 - c) {
                pane.waiting.set(Some(y));
                return col.set_json_parsing(true);
            }
        }
        let big = meta.is_some_and(|m| m.len() > BACKGROUND);
        col.set_json_parsing(big);
        if !big { return self.finish_json(c, generation, read(&path), y); }
        let id = self.id;
        std::thread::spawn(move || {
            let r = read(&path);
            let _ = slint::invoke_from_event_loop(move || { if let Some(ctl) = crate::windows::get(id) { ctl.finish_json(c, generation, r, y); } });
        });
    }

    fn finish_json(&self, c: usize, generation: u64, parsed: Parsed, y: f32) {
        let Some(ui) = self.ui() else { return };
        let pane = &self.json[c];
        if generation != pane.generation.get() { return; }
        let col = self.col(&ui, c);
        col.set_json_parsing(false);
        if parsed.is_err() { self.count_json(c, None); }
        match parsed {
            Ok(mut doc) => {
                let path = pane.path.borrow().clone();
                let mut mode = TREE;
                if let Some(t) = self.st.borrow().tabs.iter().find(|t| Some(&t.path) == path.as_ref()) {
                    if let Some(m) = t.memory[c].as_ref() { doc.restore(m); }
                    mode = t.raw[c];
                }
                let nodes = doc.tree.len();
                let bytes = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(doc.tree.text.len() as u64, |m| m.len());
                *pane.doc.borrow_mut() = Some(doc);
                self.count_json(c, Some((nodes, bytes)));
                pane.notify.reset();
                col.set_json_current(pane.current_row());
                crate::perf::loaded();
                self.hush(c, 500);
                if mode != TREE { self.enter_raw(c, mode, y); }
                // 列高一致、一次就準；回到頂端不用補設（不然會蓋掉使用者剛按的捲動）
                else if y > 0.5 { self.restore_scroll(c, y, 0); }
            }
            Err(Ok(e)) => {
                col.set_json_error(i18n::f(Key::JsonErrorAt, &[&e.line, &e.column, &i18n::t(e.message)]).into());
                let mut chars = e.excerpt.chars();
                let before: String = chars.by_ref().take(e.caret).collect();
                let at = chars.next().map_or(" ".to_string(), String::from);
                col.set_json_error_before(before.into());
                col.set_json_error_at(at.into());
                col.set_json_error_after(chars.collect::<String>().into());
            }
            Err(Err(m)) => col.set_json_error(m.into()),
        }
        let o = 1 - c;
        if let Some(y) = self.json[o].waiting.get() {
            let path = pane.path.borrow().clone();
            if path.is_some() && *self.json[o].path.borrow() == path { if let Some(p) = path { self.load_json(&ui, o, p, y); } }
        }
        self.update_diff();
    }

    /// 這一欄換成原文。格式化大檔在背景做
    fn enter_raw(&self, c: usize, mode: u8, y: f32) {
        let Some(ui) = self.ui() else { return };
        let pane = &self.json[c];
        let Some(tree) = pane.tree() else { return };
        let formatted = match mode { PRETTY => true, ORIGINAL => false, _ => raw::needs_format(&tree.text) };
        let col = self.col(&ui, c);
        let ready = tree.layouts[usize::from(formatted)].get().cloned();
        if ready.is_some() || tree.text.len() as u64 <= BACKGROUND {
            let layout = ready.unwrap_or_else(|| layout(&tree, formatted));
            return self.show_raw(c, tree, layout, formatted, y);
        }
        col.set_json_note(i18n::t(if formatted { Key::Formatting } else { Key::Arranging }).into());
        let (id, generation) = (self.id, pane.generation.get());
        std::thread::spawn(move || {
            let l = layout(&tree, formatted);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ctl) = crate::windows::get(id) else { return };
                if ctl.json[c].generation.get() == generation { ctl.show_raw(c, tree, l, formatted, y); }
            });
        });
    }

    fn show_raw(&self, c: usize, tree: Arc<Tree>, layout: Arc<Layout>, formatted: bool, y: f32) {
        let Some(ui) = self.ui() else { return };
        self.clear_selection(c);
        let col = self.col(&ui, c);
        let pane = &self.json[c];
        let last = layout.lines.iter().rev().find(|l| l.number > 0).map_or(1, |l| l.number);
        col.set_json_digits(last.to_string().len() as i32);
        *pane.raw.borrow_mut() = Some(RawView { tree, layout, formatted, range: None });
        col.set_json_note(SharedString::new());
        col.set_json_raw(true);
        col.set_json_formatted(formatted);
        col.set_json_current(-1);
        pane.notify.reset();
        col.set_json_scroll_y(0.0);
        self.hush(c, 500);
        if y > 0.5 { self.restore_scroll(c, y, 0); }
        self.find_restart(c, true);
    }

    pub fn leave_raw(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        let col = self.col(&ui, c);
        self.clear_selection(c);
        if self.json[c].raw.borrow_mut().take().is_none() { return; }
        col.set_json_raw(false);
        col.set_json_current(self.json[c].current_row());
        self.json[c].notify.reset();
        col.set_json_scroll_y(0.0);
        self.hush(c, 500);
        self.find_restart(c, true);
    }

    fn set_mode(&self, c: usize, mode: u8) {
        {
            let mut st = self.st.borrow_mut();
            if let Some(i) = st.tab_of(c) { if let Some(t) = st.tabs.get_mut(i) { t.raw[c] = mode; } }
        }
        if mode == TREE { self.leave_raw(c) } else { self.enter_raw(c, mode, 0.0) }
    }

    /// 原文裡點了一下：另一欄的樹展開到包住那裡最深的節點
    pub fn raw_click(&self, c: usize, row: i32, cell: f32) {
        let Some(ui) = self.ui() else { return };
        let (tree, node) = {
            let raw = self.json[c].raw.borrow();
            let Some(r) = raw.as_ref() else { return };
            let Ok(row) = usize::try_from(row) else { return };
            if row >= r.layout.lines.len() { return; }
            (r.tree.clone(), r.layout.node_at(&r.tree, r.layout.position(&r.tree, row, cell)))
        };
        if !self.linked_pair(c, &tree) { return; }
        let o = 1 - c;
        // 自己也把範圍標出來（不捲）
        if let Some(r) = self.json[c].raw.borrow_mut().as_mut() { r.range = Some(r.layout.rows_of(node)); }
        self.json[c].notify.reset();
        self.hush(o, 400);
        if self.json[o].raw.borrow().is_none() { self.json[o].go(self.col(&ui, o), node); }
    }

    /// 分割中、連動開著、另一欄是同一份
    fn linked_pair(&self, c: usize, tree: &Arc<Tree>) -> bool {
        { let st = self.st.borrow(); if !st.split || !st.linked_sync { return false; } }
        self.json[1 - c].tree().is_some_and(|t| Arc::ptr_eq(&t, tree))
    }

    /// 樹上選了節點：同一個檔案的原文捲過去
    fn follow_in_raw(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        let Some((tree, node)) = self.json[c].doc.borrow().as_ref().and_then(|d| d.rows.get(d.current).map(|&n| (d.tree.clone(), n as usize))) else { return };
        let o = 1 - c;
        if self.json[o].raw.borrow().is_none() || !self.linked_pair(c, &tree) { return; }
        self.hush(o, 400);
        self.json[o].mark_node(self.col(&ui, o), node);
    }

    /// 展開或收合同步到另一欄的樹（照路徑對）。`all`＝整棵設成某個深度
    fn mirror(&self, c: usize, node: Option<(usize, bool)>, all: Option<usize>) {
        let Some(ui) = self.ui() else { return };
        { let st = self.st.borrow(); if !st.split || !st.linked_sync { return; } }
        let o = 1 - c;
        if self.json[o].raw.borrow().is_some() { return; }
        let changed = {
            let mine = self.json[c].doc.borrow();
            let mut theirs = self.json[o].doc.borrow_mut();
            let (Some(d), Some(t)) = (mine.as_ref(), theirs.as_mut()) else { return };
            match (node, all) {
                (Some((n, deep)), _) => {
                    let (m, exact) = if Arc::ptr_eq(&d.tree, &t.tree) { (n, true) } else { d.tree.counterpart(n, &t.tree) };
                    exact && t.set_node(m, d.is_open(n), deep)
                }
                (None, Some(depth)) => { if t.filtered() { false } else { t.set_depth(depth); true } }
                _ => false,
            }
        };
        if changed {
            self.hush(o, 300);
            self.json[o].notify.reset();
            self.col(&ui, o).set_json_current(self.json[o].current_row());
        }
    }

    /// 工具列、滑鼠、鍵盤、右鍵選單來的動作（編號和 jsonview.slint 一致）
    pub fn json_act(&self, c: usize, op: i32, arg: i32) {
        let Some(ui) = self.ui() else { return };
        self.set_focus(c);
        let col = self.col(&ui, c);
        let pane = &self.json[c];
        let row = arg.max(0) as usize;
        // 展開、收合、鍵盤移動：選取丟掉（右鍵選到、複製不算）
        if matches!(op, 1..=5 | 15..=17 | 20..=24) { self.clear_selection(c); }
        let mut copy: Option<(String, Key)> = None;
        let mut follow = false;
        // 要同步到另一欄的展開動作
        let mut toggled = None;
        let mut depth_all = None;
        let mut picked = false;
        match op {
            // 6 原文、25 原文＋樹、26 格式化／原樣、7 複製全部
            6 => {
                let mode = if pane.raw.borrow().is_some() { TREE } else { AUTO };
                if pane.doc.borrow().is_some() { self.set_mode(c, mode); }
            }
            25 => { let tab = self.st.borrow().tab_of(c); if let Some(t) = tab { self.raw_beside(t); } }
            26 => {
                let now = pane.raw.borrow().as_ref().map(|r| r.formatted);
                if let Some(f) = now { self.set_mode(c, if f { ORIGINAL } else { PRETTY }); }
            }
            7 => copy = pane.doc.borrow().as_ref().map(|d| (d.tree.pretty(0), Key::CopiedAll)),
            _ => {
                if pane.raw.borrow().is_some() { return; }
                let mut guard = pane.doc.borrow_mut();
                let Some(d) = guard.as_mut() else { return };
                let mut change = None;
                let mut rebuilt = false;
                match op {
                    // 1 點列、2 Alt＋點列、8 右鍵選到
                    1 | 2 | 8 => {
                        if row >= d.rows.len() { return; }
                        d.current = row;
                        picked = true;
                        if op != 8 {
                            let n = d.rows[row] as usize;
                            change = d.toggle(row, op == 2);
                            if change.is_some() { toggled = Some((n, op == 2)); }
                        }
                    }
                    3 => { d.expand_all(); rebuilt = true; depth_all = Some(usize::MAX); }
                    4 => { d.set_depth(1); rebuilt = true; depth_all = Some(1); }
                    5 => { d.set_depth(arg.max(0) as usize); rebuilt = true; depth_all = Some(arg.max(0) as usize); }
                    // 11 鍵、12 值、13 整個節點、14 路徑
                    11..=14 => {
                        let n = d.rows[d.current] as usize;
                        let t = &d.tree;
                        let value = || if t.kind(n) == tree::STRING { tree::unescape(t.scalar(n)) } else { t.pretty(n) };
                        copy = match op {
                            11 => t.key(n).map(|k| (k, Key::CopiedKey)),
                            12 => Some((value(), Key::CopiedValue)),
                            13 => Some((match t.raw_key(n) { Some(k) => format!("{k}: {}", t.pretty(n)), None => t.pretty(n) }, Key::CopiedNode)),
                            _ => Some((t.path(n), Key::CopiedPath)),
                        };
                    }
                    // 15 展開／收合目前節點、16 連子節點全部展開、17 全部收合到這一層
                    15 | 24 => { let n = d.rows[d.current] as usize; change = d.toggle(d.current, false); if change.is_some() { toggled = Some((n, false)); } }
                    16 => { let n = d.rows[d.current] as usize; change = d.set_open(d.current, true, true); if change.is_some() { toggled = Some((n, true)); } }
                    17 => { let depth = d.tree.depth(d.rows[d.current] as usize); d.set_depth(depth); rebuilt = true; depth_all = Some(depth); }
                    // 20 上、21 下、22 左、23 右
                    20 => { d.current = d.current.saturating_sub(1); follow = true; }
                    21 => { d.current = (d.current + 1).min(d.rows.len() - 1); follow = true; }
                    22 => {
                        let n = d.rows[d.current] as usize;
                        if d.tree.expandable(n) && d.is_open(n) { change = d.set_open(d.current, false, false); toggled = Some((n, false)); }
                        else if let Some(p) = d.tree.parent(n) { d.current = d.row_near(p); }
                        follow = true;
                    }
                    23 => {
                        let n = d.rows[d.current] as usize;
                        if d.tree.expandable(n) {
                            if d.is_open(n) { d.current += 1; } else { change = d.set_open(d.current, true, false); toggled = Some((n, false)); }
                        }
                        follow = true;
                    }
                    _ => {}
                }
                drop(guard);
                if rebuilt { pane.notify.reset(); }
                if let Some(change) = change { pane.changed(change); }
                col.set_json_current(pane.current_row());
                if toggled.is_some() || depth_all.is_some() { self.mirror(c, toggled, depth_all); }
                if picked || follow { self.follow_in_raw(c); }
            }
        }
        if let Some((text, what)) = copy { self.copy_text(text, what); }
        if follow { reveal_row(col, pane.current_row()); }
    }
}

fn layout(tree: &Tree, formatted: bool) -> Arc<Layout> {
    tree.layouts[usize::from(formatted)].get_or_init(|| Arc::new(if formatted { Layout::formatted(tree) } else { Layout::original(tree) })).clone()
}

fn col_parsing(ui: &AppWindow, c: usize) -> bool { if c == 1 { ui.get_r_json_parsing() } else { ui.get_json_parsing() } }

/// 捲到內容的第 `y` 像素（會夾在能捲的範圍內）
fn scroll_to(col: Col, y: f32, rows: usize) {
    let weak = col.ui.as_weak();
    let c = col.i;
    let set = move |ui: &AppWindow| {
        let col = Col { ui, i: c };
        let y = y.min(rows as f32 * ui.get_json_row_h() - col.json_view_h()).max(0.0);
        col.set_json_scroll_y(-y);
    };
    set(col.ui);
    // 列數剛改的話，清單排好版後再設一次
    slint::Timer::single_shot(std::time::Duration::from_millis(30), move || { if let Some(ui) = weak.upgrade() { set(&ui); } });
}

/// 把第 `row` 列放到畫面中間
fn center_row(col: Col, row: usize, rows: usize) {
    let (h, view) = (col.ui.get_json_row_h(), col.json_view_h());
    scroll_to(col, row as f32 * h + h / 2.0 - view / 2.0, rows);
}

/// 目前列捲進畫面
fn reveal_row(col: Col, row: i32) {
    if row < 0 { return; }
    let (h, view, y) = (col.ui.get_json_row_h(), col.json_view_h(), -col.json_scroll_y());
    let top = row as f32 * h;
    if top < y { col.set_json_scroll_y(-top); } else if top + h > y + view { col.set_json_scroll_y(-(top + h - view)); }
}
