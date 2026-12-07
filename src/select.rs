//! 框選：滑鼠拖曳、選取狀態、複製。md（含原文模式）、JSON 原文、JSON 樹共用同一套位置 [`Pos`]。
//! 選取記在這裡而不是畫面元件上（ListView 捲出畫面的列會回收）；畫面上的底色由各自的 model 在給列時套上去。

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use i_slint_core::textlayout::sharedparley::{tagged_texts, text_offset_at};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Model};
use unicode_segmentation::UnicodeSegmentation;

use crate::app::Ctl;
use crate::blocks::{self, BlockModel};
use crate::columns::{Col, LEFT, RIGHT};
use crate::i18n::{self, Key};
use crate::{preview, AppWindow, Theme};

/// 可以框選的文字元件用 `max-lines` 標記（`column.slint` 的 `tag`）：左欄從這裡起、右欄加 [`TAG_COL`]
pub const TAG: i32 = 1 << 30;
pub const TAG_COL: i32 = 1 << 29;

/// 一個選取端點。md：第幾塊、塊裡哪一段（表格是第幾格，1 起）、位元組位置。
/// JSON 原文：第幾列、0、位置。JSON 樹：節點編號、0 鍵／1 值、位置
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos { pub item: u32, pub part: u32, pub off: u32 }

/// 選取：從 `a` 按下、拖到 `b`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sel { pub a: Pos, pub b: Pos }

impl Sel {
    pub fn ordered(self) -> (Pos, Pos) { if self.a <= self.b { (self.a, self.b) } else { (self.b, self.a) } }
}

/// 選取 `a`..`z` 蓋到某一段（長 `len`）的哪裡
pub fn covered(a: Pos, z: Pos, item: u32, part: u32, len: usize) -> Option<std::ops::Range<usize>> {
    let here = (item, part);
    if here < (a.item, a.part) || here > (z.item, z.part) { return None; }
    let from = if here == (a.item, a.part) { (a.off as usize).min(len) } else { 0 };
    let to = if here == (z.item, z.part) { (z.off as usize).min(len) } else { len };
    Some(from..to.max(from))
}

/// 位元組位置退到字的邊界
pub fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) { i -= 1; }
    i
}

/// 雙擊選到的詞
fn word_at(text: &str, off: usize) -> (usize, usize) {
    let mut last = (0, 0);
    for (i, w) in text.split_word_bound_indices() {
        last = (i, i + w.len());
        if off < last.1 { break; }
    }
    last
}

/// 三擊選到的一段（換行之間）
fn line_at(text: &str, off: usize) -> (usize, usize) {
    let off = floor(text, off);
    let a = text[..off].rfind('\n').map_or(0, |i| i + 1);
    (a, text[off..].find('\n').map_or(text.len(), |i| off + i))
}

/// Windows 的剪貼簿用 CRLF
pub fn platform_newlines(text: String, windows: bool) -> String {
    if !windows { return text; }
    let mut out = String::with_capacity(text.len() + text.len() / 32);
    let mut last = '\0';
    for c in text.chars() {
        if c == '\n' && last != '\r' { out.push('\r'); }
        out.push(c);
        last = c;
    }
    out
}

/// 這一欄現在可以框選的是什麼
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface { Blocks, Raw, Tree }

struct Drag {
    col: usize,
    /// 按下時選到的範圍（雙擊的詞、三擊的段；一般是同一點）
    from: (Pos, Pos),
    /// 0 逐字、1 逐詞、2 逐段
    unit: u8,
    start: (f32, f32),
    at: (f32, f32),
    selecting: bool,
}

#[derive(Default)]
pub struct Select {
    sel: [Cell<Option<Sel>>; 2],
    drag: RefCell<Option<Drag>>,
    /// 上一次按下：時間、位置、第幾下
    click: Cell<Option<(Instant, f32, f32, u8)>>,
    /// 選好之後還沒按過 Ctrl+F
    fresh: Cell<bool>,
    scroll: slint::Timer,
}

/// 一個畫面上的文字元件
struct Text { rect: (f32, f32, f32, f32), tag: u32, part: u32, item: i_slint_core::item_tree::ItemRc }

/// 內容區的範圍（視窗座標）：左、上、右、下
pub fn area(ui: &AppWindow, c: usize) -> (f32, f32, f32, f32) {
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    let left = Col { ui, i: LEFT }.width();
    let (x0, x1) = match (ui.get_split(), c) { (false, _) => (0.0, size.width), (true, LEFT) => (0.0, left), _ => (left + 1.0, size.width) };
    let toolbar = if (Col { ui, i: c }).is_json() { 32.0 } else { 0.0 };
    (x0, 36.0 + toolbar, x1, size.height - 24.0)
}

/// 視窗座標落在哪一欄的可選取內容上（捲軸、搜尋列、分隔線不算）
fn column_at(ui: &AppWindow, x: f32, y: f32) -> Option<usize> {
    if ui.get_viewer_open() || ui.get_menu_open() || ui.get_settings_open() { return None; }
    let c = if ui.get_split() && x > (Col { ui, i: LEFT }).width() { RIGHT } else { LEFT };
    let (x0, y0, x1, y1) = area(ui, c);
    let edge = if ui.get_split() { 4.0 } else { 0.0 };
    if x < x0 + edge || x > x1 - 14.0 || y < y0 || y >= y1 { return None; }
    let (open, f) = if c == RIGHT { (ui.get_r_find_open(), ui.get_r_find_area()) } else { (ui.get_find_open(), ui.get_find_area()) };
    if open && x >= x0 + f.x && x < x0 + f.x + f.w && y >= 36.0 + f.y && y < 36.0 + f.y + f.h { return None; }
    Some(c)
}

impl Ctl {
    pub fn surface(&self, ui: &AppWindow, c: usize) -> Option<Surface> {
        self.st.borrow().tab_of(c)?;
        let col = self.col(ui, c);
        Some(match (col.is_json(), col.json_raw()) { (false, _) => Surface::Blocks, (true, true) => Surface::Raw, (true, false) => Surface::Tree })
    }

    /// 第 `c` 欄選了什麼（頭、尾）；空的不算
    pub fn selection(&self, c: usize) -> Option<(Pos, Pos)> { self.select.sel[c].get().map(Sel::ordered).filter(|(a, z)| a != z) }

    pub fn set_selection(&self, c: usize, sel: Option<Sel>) {
        let Some(ui) = self.ui() else { return };
        self.select.sel[c].set(sel);
        let range = self.selection(c);
        match self.surface(&ui, c) {
            Some(Surface::Blocks) => {
                let color = ui.global::<Theme>().get_selection().as_argb_encoded();
                if let Some(m) = self.col(&ui, c).blocks().as_any().downcast_ref::<BlockModel>() { m.select(range, color); }
            }
            Some(_) => self.json[c].select(range, ui.global::<Theme>().get_selection().as_argb_encoded()),
            None => {}
        }
    }

    /// 內容換了、列的意思變了：選取丟掉
    pub fn clear_selection(&self, c: usize) {
        if self.select.drag.borrow().as_ref().is_some_and(|d| d.col == c) { self.cancel_drag(); }
        if self.select.sel[c].get().is_some() {
            self.set_selection(c, None);
            self.count_selected();
        }
    }

    pub fn cancel_drag(&self) {
        self.select.scroll.stop();
        self.select.drag.borrow_mut().take();
    }

    fn texts(&self, ui: &AppWindow, c: usize) -> Vec<Text> {
        let base = TAG + c as i32 * TAG_COL;
        let json = self.col(ui, c).is_json();
        let mut out = Vec::new();
        // 表格的格子標記一樣：照順序數第幾格
        let (mut last, mut seen) = (u32::MAX, 0);
        for (tag, rect, item, visible) in tagged_texts(ui.window(), base) {
            if tag - base >= TAG_COL { continue; }
            let tag = (tag - base) as u32;
            seen = if tag == last { seen + 1 } else { 0 };
            last = tag;
            let (x, y, w, h) = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
            if visible && w > 0.5 && h > 0.5 { out.push(Text { rect: (x, y, w, h), tag: if json { tag / 2 } else { tag }, part: if json { tag % 2 } else { seen }, item }); }
        }
        out
    }

    /// 測試用：畫面上第 `item` 個（JSON 是第幾列）第 `part` 段（表格第幾格 0 起、JSON 0 鍵 1 值）的範圍
    #[cfg(test)]
    pub fn text_rect(&self, c: usize, item: u32, part: u32) -> Option<(f32, f32, f32, f32)> {
        self.texts(&self.ui()?, c).into_iter().find(|t| t.tag == item && t.part == part).map(|t| t.rect)
    }

    /// 畫面最上面看得到的那一塊（第幾個）
    pub fn top_item(&self, ui: &AppWindow, c: usize) -> Option<usize> {
        let top = area(ui, c).1;
        self.texts(ui, c).into_iter().filter(|t| t.rect.1 + t.rect.3 > top + 1.0).min_by(|a, b| a.rect.1.total_cmp(&b.rect.1)).map(|t| t.tag as usize)
    }

    /// 一段文字（畫面上的字）
    fn text_of(&self, ui: &AppWindow, c: usize, item: u32, part: u32) -> Option<String> {
        match self.surface(ui, c)? {
            Surface::Blocks => {
                let model = self.col(ui, c).blocks();
                let b = model.as_any().downcast_ref::<BlockModel>()?.raw(item as usize)?;
                blocks::text_of(&b, part)
            }
            _ => self.json[c].text_of(item, part),
        }
    }

    /// 最靠近視窗座標 (x, y) 的位置；第二個值＝就在字上面
    fn hit(&self, ui: &AppWindow, c: usize, x: f32, y: f32) -> Option<(Pos, bool)> {
        let surface = self.surface(ui, c)?;
        let (x0, y0, x1, y1) = area(ui, c);
        let off_by = |from: f32, len: f32, v: f32| (from - v).max(v - from - len).max(0.0);
        let found = self.texts(ui, c).into_iter()
            // 超出內容區的（被裁掉的列）不算
            .filter(|t| t.rect.1 < y1 && t.rect.1 + t.rect.3 > y0 && t.rect.0 < x1 && t.rect.0 + t.rect.2 > x0)
            .min_by(|a, b| {
                let key = |t: &Text| (off_by(t.rect.1, t.rect.3, y), off_by(t.rect.0, t.rect.2, x));
                let (ka, kb) = (key(a), key(b));
                // 重疊時（JSON 標色的鍵給了很寬的框）取起點靠右的那個
                ka.0.total_cmp(&kb.0).then(ka.1.total_cmp(&kb.1)).then(b.rect.0.total_cmp(&a.rect.0))
            })?;
        let (item, part) = match surface {
            // 表格以外的塊只有一段（`part` 0）
            Surface::Blocks => {
                let model = self.col(ui, c).blocks();
                let kind = model.as_any().downcast_ref::<BlockModel>()?.raw(found.tag as usize)?.kind;
                (found.tag, if kind == preview::TABLE { found.part + 1 } else { 0 })
            }
            _ => self.json[c].position(found.tag as usize, found.part)?,
        };
        let text = self.text_of(ui, c, item, part)?;
        let (tx, ty, tw, th) = found.rect;
        let inside = x >= tx && x <= tx + tw && y >= ty && y <= ty + th;
        let off = if y < ty { 0 } else if y > ty + th { text.len() } else {
            let local = i_slint_core::lengths::LogicalPoint::new((x - tx).clamp(0.0, tw - 0.5), (y - ty).clamp(0.5, th - 0.5));
            text_offset_at(&found.item, local).unwrap_or(0)
        };
        Some((Pos { item, part, off: floor(&text, off) as u32 }, inside))
    }

    /// 滑鼠按下（視窗座標）。要在介面處理這個事件之前呼叫
    pub fn press(&self, x: f32, y: f32, left: bool, shift: bool) {
        self.pointer_down(x, y);
        let Some(ui) = self.ui() else { return };
        self.cancel_drag();
        let Some(c) = column_at(&ui, x, y) else { return };
        let Some(surface) = self.surface(&ui, c) else { return };
        if !left { return self.context_menu(c, surface, x, y); }
        // 搜尋框裡打字打到一半：焦點回到內容，Ctrl+C、Ctrl+A 才是給內容的
        ui.invoke_focus_content();
        let now = Instant::now();
        let count = match self.select.click.get() {
            Some((at, px, py, n)) if now.duration_since(at) < Duration::from_millis(500) && (x - px).abs() < 4.0 && (y - py).abs() < 4.0 => n.saturating_add(1),
            _ => 1,
        };
        self.select.click.set(Some((now, x, y, count)));
        let Some((pos, inside)) = self.hit(&ui, c, x, y) else { return self.clear_selection(c) };
        let old = self.select.sel[c].get();
        let mut drag = Drag { col: c, from: (pos, pos), unit: 0, start: (x, y), at: (x, y), selecting: false };
        if shift {
            if let Some(old) = old {
                drag.from = (old.a, old.a);
                drag.selecting = true;
                self.set_selection(c, Some(Sel { a: old.a, b: pos }));
            }
        } else if count >= 2 && inside && !(surface == Surface::Tree && self.json[c].expandable(pos.item)) {
            let unit = if count == 2 { 1 } else { 2 };
            let (a, z) = self.grow(&ui, c, pos, unit);
            drag.from = (a, z);
            drag.unit = unit;
            drag.selecting = true;
            self.set_selection(c, Some(Sel { a, b: z }));
        } else {
            // 點一下：取消選取，記住這一點（接著 Shift＋點從這裡選）
            let had = self.selection(c).is_some();
            self.set_selection(c, Some(Sel { a: pos, b: pos }));
            if had { self.count_selected(); }
        }
        let selecting = drag.selecting;
        *self.select.drag.borrow_mut() = Some(drag);
        if selecting { self.release_grab(); }
    }

    /// 這個位置的詞或段
    fn grow(&self, ui: &AppWindow, c: usize, pos: Pos, unit: u8) -> (Pos, Pos) {
        let Some(text) = self.text_of(ui, c, pos.item, pos.part) else { return (pos, pos) };
        // JSON 樹三擊：整列（鍵和值）
        if unit == 2 && self.surface(ui, c) == Some(Surface::Tree) {
            let len = self.text_of(ui, c, pos.item, 1).map_or(0, |t| t.len());
            return (Pos { part: 0, off: 0, ..pos }, Pos { part: 1, off: len as u32, ..pos });
        }
        let (a, z) = if unit == 1 { word_at(&text, pos.off as usize) } else { line_at(&text, pos.off as usize) };
        (Pos { off: a as u32, ..pos }, Pos { off: z as u32, ..pos })
    }

    /// 開始選取了：讓介面忘掉這次按下（放開才不會算成點連結、點圖片）
    fn release_grab(&self) {
        let id = self.id;
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = crate::windows::get(id).and_then(|c| c.ui()) { ui.window().dispatch_event(WindowEvent::PointerExited); }
        });
    }

    /// 滑鼠移動。回傳 true＝正在框選，介面不用收這個事件
    pub fn pointer_moved(&self, x: f32, y: f32) -> bool {
        let Some(ui) = self.ui() else { return false };
        let began = {
            let mut drag = self.select.drag.borrow_mut();
            let Some(d) = drag.as_mut() else { return false };
            d.at = (x, y);
            let began = !d.selecting && ((x - d.start.0).abs() > 4.0 || (y - d.start.1).abs() > 4.0);
            d.selecting |= began;
            if !d.selecting { return false; }
            began
        };
        if began { self.release_grab(); }
        self.extend(&ui);
        let Some((c, y)) = self.select.drag.borrow().as_ref().map(|d| (d.col, d.at.1)) else { return true };
        let (_, y0, _, y1) = area(&ui, c);
        if y < y0 || y > y1 {
            if !self.select.scroll.running() {
                let id = self.id;
                self.select.scroll.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
                    if let Some(c) = crate::windows::get(id) { c.auto_scroll(); }
                });
            }
        } else {
            self.select.scroll.stop();
        }
        true
    }

    /// 拖到上下邊緣外：離得越遠捲得越快
    pub fn auto_scroll(&self) {
        let Some(ui) = self.ui() else { return };
        let Some((c, y)) = self.select.drag.borrow().as_ref().map(|d| (d.col, d.at.1)) else { return self.select.scroll.stop() };
        let (_, y0, _, y1) = area(&ui, c);
        let out = if y < y0 { y - y0 } else if y > y1 { y - y1 } else { return };
        let step = (out.abs() * 0.6).clamp(4.0, 90.0).copysign(out);
        let col = self.col(&ui, c);
        let to = (col.view_y() - step).min(0.0).max(-col.max_scroll());
        col.set_view_y(to);
        self.extend(&ui);
    }

    /// 選取拉到滑鼠現在的位置
    fn extend(&self, ui: &AppWindow) {
        let Some((c, from, unit, at)) = self.select.drag.borrow().as_ref().map(|d| (d.col, d.from, d.unit, d.at)) else { return };
        let (_, y0, _, y1) = area(ui, c);
        let Some((pos, _)) = self.hit(ui, c, at.0, at.1.clamp(y0 + 1.0, y1 - 1.0)) else { return };
        let (a, z) = if unit == 0 { (pos, pos) } else { self.grow(ui, c, pos, unit) };
        let sel = if pos < from.0 { Sel { a: from.1, b: a } } else { Sel { a: from.0, b: z.max(from.1) } };
        if self.select.sel[c].get() != Some(sel) { self.set_selection(c, Some(sel)); }
    }

    /// 左鍵放開。回傳 true＝剛才在框選，介面不用收這個事件
    pub fn released(&self) -> bool {
        self.select.scroll.stop();
        let Some(drag) = self.select.drag.borrow_mut().take() else { return false };
        if !drag.selecting { return false; }
        self.select.fresh.set(true);
        self.count_selected();
        true
    }

    /// 全選
    pub fn select_all(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        let Some(surface) = self.surface(&ui, c) else { return };
        let all = match surface {
            Surface::Blocks => {
                crate::loader::finish(self.slot(c));
                self.col(&ui, c).blocks().as_any().downcast_ref::<BlockModel>().and_then(BlockModel::everything)
            }
            _ => self.json[c].everything(),
        };
        let Some((a, z)) = all else { return };
        self.set_selection(c, Some(Sel { a, b: z }));
        self.select.fresh.set(true);
        self.count_selected();
    }

    /// 狀態列的選取字數（有焦點那一欄的 md）
    pub fn count_selected(&self) {
        let Some(ui) = self.ui() else { return };
        let c = self.st.borrow().focus;
        let text = match (self.surface(&ui, c), self.selection(c)) {
            (Some(Surface::Blocks), Some((a, z))) => self.col(&ui, c).blocks().as_any().downcast_ref::<BlockModel>().map(|m| blocks::plain(m, a, z, false)),
            _ => None,
        };
        self.set_selected_count(text.map_or(0, |t| crate::wordcount::selection(&t)));
    }

    /// Ctrl+F 要帶進搜尋框的字：剛選好、只有一行
    pub fn take_selected_query(&self, c: usize) -> Option<String> {
        if !self.select.fresh.replace(false) { return None; }
        let ui = self.ui()?;
        let (a, z) = self.selection(c)?;
        if z.item - a.item > 1 { return None; }
        let text = match self.surface(&ui, c)? {
            Surface::Blocks => blocks::plain(self.col(&ui, c).blocks().as_any().downcast_ref::<BlockModel>()?, a, z, false),
            Surface::Raw => self.json[c].copy_raw(a, z)?.run(),
            Surface::Tree => self.json[c].copy_tree(a, z, true)?.run(),
        };
        let text = text.trim();
        (!text.is_empty() && !text.contains('\n') && text.len() <= 200).then(|| text.to_string())
    }

    /// 放到剪貼簿
    pub fn copy_text(&self, text: String, status: Key) {
        let Some(ui) = self.ui() else { return };
        let text = platform_newlines(text, cfg!(windows));
        i_slint_core::window::WindowInner::from_pub(ui.window()).context().platform().set_clipboard_text(&text, slint::platform::Clipboard::DefaultClipboard);
        self.set_status(i18n::t(status));
    }

    /// 組文字可能很久（大 JSON）：丟到背景，好了再放進剪貼簿
    pub fn copy_job(&self, job: crate::json::select::Job, status: Key) {
        if job.size() < 1_500_000 { return self.copy_text(job.run(), status); }
        let id = self.id;
        self.set_status(i18n::t(Key::Copying));
        std::thread::spawn(move || {
            let text = platform_newlines(job.run(), cfg!(windows));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ctl) = crate::windows::get(id) else { return };
                let Some(ui) = ctl.ui() else { return };
                i_slint_core::window::WindowInner::from_pub(ui.window()).context().platform().set_clipboard_text(&text, slint::platform::Clipboard::DefaultClipboard);
                ctl.set_status(i18n::t(status));
            });
        });
    }

    /// 複製選取（照畫面看到的；JSON 樹跨列是結構）。沒有選取回傳 false
    pub fn copy_selection(&self, c: usize, plain: bool) -> bool {
        let Some(ui) = self.ui() else { return false };
        let Some((a, z)) = self.selection(c) else { return false };
        match self.surface(&ui, c) {
            Some(Surface::Blocks) => {
                let model = self.col(&ui, c).blocks();
                let Some(m) = model.as_any().downcast_ref::<BlockModel>() else { return false };
                self.copy_text(blocks::plain(m, a, z, true), Key::Copied);
            }
            Some(Surface::Raw) => { let Some(job) = self.json[c].copy_raw(a, z) else { return false }; self.copy_job(job, Key::Copied); }
            Some(Surface::Tree) => { let Some(job) = self.json[c].copy_tree(a, z, plain) else { return false }; self.copy_job(job, Key::Copied); }
            None => return false,
        }
        true
    }

    /// 複製 Markdown 原文。`whole`＝整份（不管選了什麼）
    pub fn copy_source(&self, c: usize, whole: bool) -> bool {
        let Some(ui) = self.ui() else { return false };
        if self.surface(&ui, c) != Some(Surface::Blocks) { return false; }
        let path = { let st = self.st.borrow(); st.tab_of(c).and_then(|i| st.tabs.get(i)).map(|t| t.path.clone()) };
        let Some(path) = path else { return false };
        let selection = self.selection(c);
        if !whole && selection.is_none() { return false; }
        let Ok(bytes) = std::fs::read(&path) else { return false };
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if whole { self.copy_text(text.to_string(), Key::Copied); return true; }
        crate::loader::finish(self.slot(c));
        let model = self.col(&ui, c).blocks();
        let (Some(m), Some((a, z))) = (model.as_any().downcast_ref::<BlockModel>(), selection) else { return false };
        // 原文模式：選到的就是原文
        if m.raw(0).is_some_and(|b| b.kind == preview::SOURCE) { self.copy_text(blocks::plain(m, a, z, true), Key::Copied); return true; }
        match blocks::markdown(m, text, a, z) {
            Some(out) => self.copy_text(out, Key::Copied),
            // 檔案剛被改過，畫面還是舊的：重讀
            None => { self.check_reload(); }
        }
        true
    }

    /// 右鍵：md、原文的選單（JSON 樹的選單由介面開，這裡只決定多不多「複製」）
    fn context_menu(&self, c: usize, surface: Surface, x: f32, y: f32) {
        let Some(ui) = self.ui() else { return };
        if surface == Surface::Tree {
            let inside = self.selection(c).filter(|(a, z)| self.hit(&ui, c, x, y).is_some_and(|(p, _)| p.item >= a.item && p.item <= z.item));
            ui.set_menu_selection(inside.map_or(0, |(a, z)| if a.item == z.item { 1 } else { 2 }));
            return;
        }
        let source = surface == Surface::Blocks && self.col(&ui, c).blocks().as_any().downcast_ref::<BlockModel>().and_then(|m| m.raw(0)).is_some_and(|b| b.kind == preview::SOURCE);
        let selected = self.selection(c).is_some();
        // 0 md 沒選、1 md 有選、2 原文
        let menu = if surface == Surface::Raw || source { 2 } else { i32::from(selected) };
        let id = self.id;
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(ui) = crate::windows::get(id).and_then(|c| c.ui()) else { return };
            ui.set_menu_selection(menu);
            ui.set_menu_has_selection(selected);
            ui.invoke_content_menu(x, y);
        });
    }

    /// 鍵盤、選單：1 複製、2 複製 Markdown 原文、3 全選、4 取消選取、5 切換原文模式、6 複製為純文字、7 複製整份原文。
    /// 回傳 false＝沒事可做，按鍵照原本的處理
    pub fn select_act(&self, c: usize, op: i32) -> bool {
        match op {
            1 => self.copy_selection(c, false),
            2 => self.copy_source(c, false),
            3 => { self.select_all(c); true }
            4 => { let had = self.selection(c).is_some(); self.clear_selection(c); had }
            5 => { self.toggle_source(c); true }
            6 => self.copy_selection(c, true),
            7 => self.copy_source(c, true),
            _ => false,
        }
    }
}

/// 離屏測試模擬滑鼠用：和 `winevents` 同樣的順序
pub fn feed(ctl: &Ctl, ui: &AppWindow, event: WindowEvent, shift: bool) {
    let consumed = match &event {
        WindowEvent::PointerPressed { position, button } => { ctl.press(position.x, position.y, *button == PointerEventButton::Left, shift); false }
        WindowEvent::PointerMoved { position } => ctl.pointer_moved(position.x, position.y),
        WindowEvent::PointerReleased { button: PointerEventButton::Left, .. } => ctl.released(),
        _ => false,
    };
    if !consumed { ui.window().dispatch_event(event); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test] fn words_and_lines() {
        assert_eq!(word_at("hello world", 2), (0, 5));
        assert_eq!(word_at("hello world", 11), (6, 11));
        assert_eq!(line_at("a\nbb\nc", 3), (2, 4));
    }

    #[test] fn windows_newlines() {
        assert_eq!(platform_newlines("a\nb\r\nc".into(), true), "a\r\nb\r\nc");
        assert_eq!(platform_newlines("a\nb".into(), false), "a\nb");
    }

    #[test] fn covered_parts() {
        let (a, z) = (Pos { item: 1, part: 0, off: 2 }, Pos { item: 3, part: 2, off: 1 });
        assert_eq!(covered(a, z, 0, 0, 5), None);
        assert_eq!(covered(a, z, 1, 0, 5), Some(2..5));
        assert_eq!(covered(a, z, 2, 0, 5), Some(0..5));
        assert_eq!(covered(a, z, 3, 2, 5), Some(0..1));
        assert_eq!(covered(a, z, 3, 3, 5), None);
    }
}
