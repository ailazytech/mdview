//! md 清單的資料：原本的區塊，加上給列的時候套上去的選取底色。
//! 搜尋的螢光改的是原本的區塊（[`BlockModel::raw`]、`set_row_data`），兩邊不用互相協調。
//! 選取範圍轉成純文字、Markdown 原文也在這裡。

use std::any::Any;
use std::cell::{Cell, RefCell};

use slint::{Model, ModelNotify, ModelRc, ModelTracker, VecModel};

use crate::select::{covered, floor, Pos};
use crate::{preview, srcmap, MdCell, MdRow, PreviewBlock};

#[derive(Default)]
pub struct BlockModel {
    rows: RefCell<Vec<PreviewBlock>>,
    /// 選取的頭尾和底色
    selection: Cell<Option<(Pos, Pos, u32)>>,
    notify: ModelNotify,
}

impl Model for BlockModel {
    type Data = PreviewBlock;
    fn row_count(&self) -> usize { self.rows.borrow().len() }
    fn row_data(&self, i: usize) -> Option<PreviewBlock> {
        let b = self.raw(i)?;
        Some(match self.selection.get() {
            Some((a, z, color)) if (a.item as usize..=z.item as usize).contains(&i) => painted(b, i as u32, a, z, color),
            _ => b,
        })
    }
    fn set_row_data(&self, i: usize, b: PreviewBlock) {
        if let Some(slot) = self.rows.borrow_mut().get_mut(i) { *slot = b; } else { return }
        self.notify.row_changed(i);
    }
    fn model_tracker(&self) -> &dyn ModelTracker { &self.notify }
    fn as_any(&self) -> &dyn Any { self }
}

impl BlockModel {
    pub fn new(rows: Vec<PreviewBlock>) -> Self { Self { rows: RefCell::new(rows), ..Default::default() } }

    /// 沒有套選取底色的
    pub fn raw(&self, i: usize) -> Option<PreviewBlock> { self.rows.borrow().get(i).cloned() }

    /// 表格格子改了：整列重畫
    pub fn touch(&self, i: usize) { if i < self.row_count() { self.notify.row_changed(i); } }

    pub fn set_vec(&self, rows: Vec<PreviewBlock>) {
        *self.rows.borrow_mut() = rows;
        self.selection.set(None);
        self.notify.reset();
    }

    pub fn insert(&self, i: usize, b: PreviewBlock) {
        self.rows.borrow_mut().insert(i, b);
        self.notify.row_added(i, 1);
    }

    pub fn remove(&self, i: usize) {
        self.rows.borrow_mut().remove(i);
        self.notify.row_removed(i, 1);
    }

    pub fn extend(&self, more: Vec<PreviewBlock>) {
        let (at, n) = (self.row_count(), more.len());
        self.rows.borrow_mut().extend(more);
        self.notify.row_added(at, n);
    }

    pub fn select(&self, range: Option<(Pos, Pos)>, color: u32) {
        let new = range.map(|(a, z)| (a, z, color));
        let old = self.selection.replace(new);
        if old == new { return; }
        let span = |s: Option<(Pos, Pos, u32)>| s.map(|(a, z, _)| (a.item as usize, z.item as usize));
        let (old, new) = (span(old), span(new));
        let all = old.into_iter().chain(new);
        let Some((lo, hi)) = all.clone().map(|s| s.0).min().zip(all.map(|s| s.1).max()) else { return };
        let inside = |s: Option<(usize, usize)>, i: usize| s.is_some_and(|(a, z)| (a..=z).contains(&i));
        let end = |s: Option<(usize, usize)>, i: usize| s.is_some_and(|(a, z)| i == a || i == z);
        for i in lo..=hi.min(self.row_count().saturating_sub(1)) {
            // 中間整塊都選到、本來也是的不用重畫
            if inside(old, i) != inside(new, i) || end(old, i) || end(new, i) { self.notify.row_changed(i); }
        }
    }

    /// 全選的頭尾
    pub fn everything(&self) -> Option<(Pos, Pos)> {
        let rows = self.rows.borrow();
        let last = rows.last()?;
        let part = if last.kind == preview::TABLE { cells(last).count() as u32 } else { 0 };
        let len = text_of(last, part).map_or(0, |t| t.len()) as u32;
        let z = Pos { item: rows.len() as u32 - 1, part, off: len };
        Some((Pos::default(), z))
    }
}

fn cells(b: &PreviewBlock) -> impl Iterator<Item = MdCell> + '_ { b.rows.iter().flat_map(|r| r.cells.iter().collect::<Vec<_>>()) }

/// 一段畫面上的字：表格的 `part` 是第幾格（1 起），其他是 0
pub fn text_of(b: &PreviewBlock, part: u32) -> Option<String> {
    match b.kind {
        preview::TABLE => cells(b).nth(part.checked_sub(1)? as usize).map(|c| c.rich.raw_text()),
        preview::RULE | preview::IMAGE | preview::DIAGRAM => None,
        _ => (part == 0).then(|| b.rich.raw_text()),
    }
}

fn painted(mut b: PreviewBlock, i: u32, a: Pos, z: Pos, color: u32) -> PreviewBlock {
    let mark = |rich: &slint::StyledText, part: u32| {
        let r = covered(a, z, i, part, rich.raw_text().len()).filter(|r| !r.is_empty())?;
        Some(rich.highlighted(&[(r, color)]))
    };
    match b.kind {
        preview::TABLE => {
            let mut part = 0;
            let rows: Vec<MdRow> = b.rows.iter().map(|row| {
                let cells: Vec<MdCell> = row.cells.iter().map(|c| { part += 1; match mark(&c.rich, part) { Some(rich) => MdCell { rich, ..c }, None => c } }).collect();
                MdRow { head: row.head, cells: ModelRc::new(VecModel::from(cells)) }
            }).collect();
            b.rows = ModelRc::new(VecModel::from(rows));
        }
        preview::RULE | preview::IMAGE | preview::DIAGRAM => {}
        _ => if let Some(rich) = mark(&b.rich, 0) { b.rich = rich; },
    }
    b
}

/// 原文模式畫面上 tab 是四個空白：畫面位置換回原本那一行的位置
fn source_offset(line: &str, shown: usize) -> usize {
    let mut at = 0;
    for (i, c) in line.char_indices() {
        let w = if c == '\t' { 4 } else { c.len_utf8() };
        if at + w > shown { return i; }
        at += w;
    }
    line.len()
}

/// 一塊裡選到的字；`None`＝這一塊沒有東西要放
fn piece(b: &PreviewBlock, i: u32, a: Pos, z: Pos, markers: bool) -> Option<String> {
    match b.kind {
        preview::RULE | preview::DIAGRAM => None,
        preview::IMAGE => (!b.plain.is_empty()).then(|| b.plain.to_string()),
        preview::TABLE => {
            let mut part = 0;
            let mut lines = Vec::new();
            for row in b.rows.iter() {
                let mut line = Vec::new();
                for c in row.cells.iter() {
                    part += 1;
                    let text = c.rich.raw_text();
                    if let Some(r) = covered(a, z, i, part, text.len()) { line.push(text[floor(&text, r.start)..floor(&text, r.end)].to_string()); }
                }
                if !line.is_empty() { lines.push(line.join("\t")); }
            }
            (!lines.is_empty()).then(|| lines.join("\n"))
        }
        preview::SOURCE => {
            let shown = b.rich.raw_text().len();
            let r = covered(a, z, i, 0, shown)?;
            let end = if r.end >= shown { b.plain.len() } else { source_offset(&b.plain, r.end) };
            Some(b.plain[source_offset(&b.plain, r.start).min(end)..end].to_string())
        }
        _ => {
            let text = b.rich.raw_text();
            let r = covered(a, z, i, 0, text.len())?;
            // 在端點、其實一個字都沒選到
            if r.is_empty() { return None; }
            if b.kind == preview::CODE {
                // 開頭的空行畫面上的字串沒有算：整段照原樣
                let lead = b.text.len().saturating_sub(text.len());
                let from = if r.start == 0 { 0 } else { floor(&b.text, r.start + lead) };
                return Some(b.text[from..floor(&b.text, r.end + lead)].to_string());
            }
            let mut out = text[floor(&text, r.start)..floor(&text, r.end)].to_string();
            if markers && b.kind == preview::ITEM && r.start == 0 {
                out = format!("{}{} {out}", "  ".repeat(b.level.max(1) as usize - 1), b.text);
            }
            Some(out)
        }
    }
}

/// 選取範圍照畫面看到的字：區塊之間空一行，清單項目之間、原文的行之間只換行
pub fn plain(m: &BlockModel, a: Pos, z: Pos, markers: bool) -> String {
    let rows = m.rows.borrow();
    let mut out = String::new();
    let mut before: Option<i32> = None;
    for i in a.item..=z.item {
        let Some(b) = rows.get(i as usize) else { break };
        let Some(text) = piece(b, i, a, z, markers) else { continue };
        if let Some(k) = before {
            out.push_str(if b.kind == preview::SOURCE || (k == preview::ITEM && b.kind == preview::ITEM) { "\n" } else { "\n\n" });
        }
        out.push_str(&text);
        before = Some(b.kind);
    }
    out
}

/// 選取範圍對回 Markdown 原文。畫面和 `source` 對不上（檔案剛改過）回傳 `None`
pub fn markdown(m: &BlockModel, source: &str, a: Pos, z: Pos) -> Option<String> {
    if m.everything() == Some((a, z)) { return Some(source.to_string()); }
    let map = preview::source_map(source);
    let rows = m.rows.borrow();
    if map.len() != rows.len() { return None; }
    let point = |p: Pos| -> Option<srcmap::Point> {
        let b = rows.get(p.item as usize)?;
        let len = match b.kind {
            // 表格切不開：只有「第一格開頭」「最後一格結尾」算在邊上
            preview::TABLE => 1,
            _ => text_of(b, 0).map_or(0, |t| t.len()),
        };
        let off = match b.kind {
            preview::TABLE => usize::from(!(p.part <= 1 && p.off == 0)),
            _ => p.off as usize,
        };
        Some(srcmap::Point { block: &map[p.item as usize], kind: b.kind, code: &b.text, off, len })
    };
    let (from, to) = (point(a)?, point(z)?);
    Some(if a.item == z.item {
        if from.kind == preview::TABLE { source.get(from.block.range.clone())?.to_string() } else { srcmap::within(source, &from, to.off) }
    } else {
        let (s, e) = (srcmap::start(source, &from), srcmap::end(source, &to));
        source.get(s..e.max(s))?.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 故意做壞的原文：在一段裡選一小截、複製 Markdown 原文，不能因為記號很多就卡住
    #[test]
    fn hostile_sources_copy_fast() {
        let n = 50_000;
        let cases = [
            ("巢狀星號", format!("x {}aaaa{} y\n", "*".repeat(n), "*".repeat(n))),
            ("標準巢狀", format!("x {}aaaa{} y\n", "*a ".repeat(n), " a*".repeat(n))),
            ("沒配對的標籤", format!("x {}aaaa{} y\n", "<u>".repeat(n), "</i>".repeat(n))),
            ("巢狀標籤", format!("x {}aaaa{} y\n", "<u>".repeat(n), "</u>".repeat(n))),
            ("連結", format!("x {} y\n", (0..n).map(|k| format!("[a{k}](b)")).collect::<Vec<_>>().join(" "))),
            ("粗體", format!("x {} y\n", (0..n).map(|k| format!("**b{k}**")).collect::<Vec<_>>().join(" "))),
        ];
        let mut slow = Vec::new();
        for (name, md) in cases {
            let t = std::time::Instant::now();
            let m = BlockModel::new(preview::blocks_live(&md));
            let parse = t.elapsed().as_millis();
            let shown = text_of(&m.raw(0).unwrap(), 0).unwrap();
            // 選中間的一小截（ASCII，切在哪裡都是字元邊界）
            let mid = shown.find("aaaa").map_or(shown.len() / 2, |i| i + 1) as u32;
            let pos = |off: u32| Pos { item: 0, part: 0, off };
            let t = std::time::Instant::now();
            let out = markdown(&m, &md, pos(mid), pos(mid + 2));
            let ms = t.elapsed().as_millis();
            eprintln!("{name}：解析 {parse} ms、複製原文 {ms} ms、{} 位元組", out.as_ref().map_or(0, String::len));
            assert!(out.is_some(), "{name}");
            if ms >= 2000 { slow.push(format!("{name} {ms} ms")); }
        }
        assert!(slow.is_empty(), "複製原文太慢：{slow:?}");
    }
}
