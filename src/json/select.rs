//! JSON 的框選：原文是文字的一段；樹上一列裡是純文字，跨列是選到的結構（格式化的 JSON）。

use std::sync::Arc;

use slint::Model;

use super::{raw::Layout, tree::Tree, view, Pane};
use crate::select::{covered, floor, Pos};
use crate::{JsonRow, StyledMarks};

/// 要放進剪貼簿的東西；大的在背景組
pub enum Job {
    Text(String),
    /// 原文的一段
    Slice(Arc<Tree>, Arc<Layout>, usize, usize),
    /// `root` 底下只留 `picked`（照節點編號排）
    Structure(Arc<Tree>, usize, Vec<u32>),
}

impl Job {
    /// 大概多大（決定要不要丟背景）
    pub fn size(&self) -> usize {
        match self {
            Job::Text(t) => t.len(),
            Job::Slice(_, _, a, z) => z - a,
            Job::Structure(t, root, picked) => {
                let span = |n: usize| t.next(n) - n;
                // 一個節點大約 20 位元組
                picked.iter().map(|&n| span(n as usize)).sum::<usize>().min(span(*root)) * 20
            }
        }
    }

    pub fn run(self) -> String {
        match self {
            Job::Text(t) => t,
            Job::Slice(t, layout, a, z) => {
                let s = &layout.text(&t)[a..z];
                if s.contains('\r') { s.replace("\r\n", "\n") } else { s.to_string() }
            }
            Job::Structure(t, root, picked) => t.pretty_only(root, &picked),
        }
    }
}

/// 樹的一列在畫面上的兩段字：鍵（含冒號）、值
fn shown(d: &view::Doc, row: usize) -> (String, String) {
    let r = d.row(row);
    let key = if r.key.is_empty() { String::new() } else { format!("{}:", r.key) };
    (key, r.value)
}

impl Pane {
    /// 畫面第 `row` 列第 `part` 段對到的位置（項目, 段）
    pub fn position(&self, row: usize, part: u32) -> Option<(u32, u32)> {
        if self.raw.borrow().is_some() { return Some((row as u32, 0)); }
        Some((*self.doc.borrow().as_ref()?.rows.get(row)?, part))
    }

    pub fn text_of(&self, item: u32, part: u32) -> Option<String> {
        if let Some(r) = self.raw.borrow().as_ref() {
            return (part == 0 && (item as usize) < r.layout.lines.len()).then(|| r.layout.line(&r.tree, item as usize).to_string());
        }
        let doc = self.doc.borrow();
        let d = doc.as_ref()?;
        let (key, value) = shown(d, d.rows.binary_search(&item).ok()?);
        Some(if part == 0 { key } else { value })
    }

    pub fn expandable(&self, node: u32) -> bool { self.doc.borrow().as_ref().is_some_and(|d| d.tree.expandable(node as usize)) }

    /// 全選的頭尾
    pub fn everything(&self) -> Option<(Pos, Pos)> {
        let (item, part) = {
            if let Some(r) = self.raw.borrow().as_ref() { ((r.layout.lines.len().checked_sub(1)?) as u32, 0) }
            else { (*self.doc.borrow().as_ref()?.rows.last()?, 1) }
        };
        let off = self.text_of(item, part)?.len() as u32;
        Some((Pos::default(), Pos { item, part, off }))
    }

    /// 選取換了：重畫有變的列
    pub fn select(&self, range: Option<(Pos, Pos)>, color: u32) {
        let new = range.map(|(a, z)| (a, z, color));
        let old = self.selection.replace(new);
        if old == new { return; }
        let rows = self.row_count();
        // 項目編號換成第幾列
        let span = |s: Option<(Pos, Pos, u32)>| s.map(|(a, z, _)| {
            if self.raw.borrow().is_some() { return (a.item as usize, z.item as usize); }
            self.doc.borrow().as_ref().map_or((0, 0), |d| (d.row_near(a.item as usize), d.row_near(z.item as usize)))
        });
        let (old, new) = (span(old), span(new));
        let all = old.into_iter().chain(new);
        let Some((lo, hi)) = all.clone().map(|s| s.0).min().zip(all.map(|s| s.1).max()) else { return };
        // 清單只畫看得到的幾十列：範圍很大時整個重設比一列列通知快
        if hi - lo > super::RESET { return self.notify.reset(); }
        for i in lo..=hi.min(rows.saturating_sub(1)) { self.notify.row_changed(i); }
    }

    /// 給列的時候套上選取底色（`found`＝搜尋的螢光，疊在一起）
    pub(super) fn paint(&self, row: &mut JsonRow, i: usize) {
        let Some((a, z, color)) = self.selection.get() else { return };
        let mark = self.mark.borrow();
        let styled = |text: &str, part: u32, item: u32, search_at: (u32, u32)| -> Option<slint::StyledText> {
            let r = covered(a, z, item, part, text.len()).filter(|r| !r.is_empty())?;
            let mut marks: StyledMarks = mark.as_ref().map(|m| {
                let c = crate::search::color(m.dark, m.current == Some(search_at));
                crate::search::find(text, &m.needle, m.case).into_iter().map(|r| (r, c)).collect()
            }).unwrap_or_default();
            marks.push((floor(text, r.start)..floor(text, r.end), color));
            Some(slint::StyledText::from_plain_text(text).highlighted(&marks))
        };
        if row.kind < 0 {
            if let Some(s) = styled(&row.value, 0, i as u32, (i as u32, 2)) { row.value_hit = true; row.value_mark = s; }
            return;
        }
        let Some(node) = self.doc.borrow().as_ref().and_then(|d| d.rows.get(i).copied()) else { return };
        let key = if row.key.is_empty() { String::new() } else { format!("{}:", row.key) };
        if let Some(s) = styled(&key, 0, node, (node, 0)) { row.key_hit = true; row.key_mark = s; }
        if let Some(s) = styled(&row.value, 1, node, (node, 1)) { row.value_hit = true; row.value_mark = s; }
    }

    /// 原文：照原樣的那一段（折行切開的後段接回去）
    pub fn copy_raw(&self, a: Pos, z: Pos) -> Option<Job> {
        let raw = self.raw.borrow();
        let r = raw.as_ref()?;
        let at = |p: Pos| {
            let l = r.layout.lines.get(p.item as usize)?;
            Some(floor(r.layout.text(&r.tree), l.start as usize + (p.off as usize).min((l.end - l.start) as usize)))
        };
        let (s, e) = (at(a)?, at(z)?);
        // 全選：連檔尾的換行
        let e = if a == Pos::default() && z.item as usize + 1 == r.layout.lines.len() && e == r.layout.lines.last()?.end as usize { r.layout.text(&r.tree).len() } else { e };
        Some(Job::Slice(r.tree.clone(), r.layout.clone(), s, e.max(s)))
    }

    /// 樹：一列裡是選到的字；跨列是結構，`plain`＝照畫面的字
    pub fn copy_tree(&self, a: Pos, z: Pos, plain: bool) -> Option<Job> {
        let doc = self.doc.borrow();
        let d = doc.as_ref()?;
        let row = |p: Pos| d.rows.binary_search(&p.item).ok();
        let (mut first, mut last) = (row(a)?, row(z)?);
        // 一列的兩段接成畫面上那樣：`鍵: 值`
        let line = |i: usize, from: Pos, to: Pos| {
            let (key, value) = shown(d, i);
            let join = if key.is_empty() { 0 } else { key.len() + 1 };
            let text = if key.is_empty() { value } else { format!("{key} {value}") };
            let node = d.rows[i];
            let at = |p: Pos, other: usize| if p.item != node { other } else if p.part == 0 { p.off as usize } else { join + p.off as usize };
            let (s, e) = (floor(&text, at(from, 0)), floor(&text, at(to, text.len())));
            text[s..e.max(s)].to_string()
        };
        if a.item == z.item { return Some(Job::Text(line(first, a, z))); }
        // 只停在邊上、沒有選到字的頭尾列不算
        if z.part == 0 && z.off == 0 && last > first { last -= 1; }
        if a.part == 1 && a.off as usize >= shown(d, first).1.len() && first < last { first += 1; }
        if plain {
            let rows: Vec<usize> = (first..=last).collect();
            let depth: Vec<usize> = rows.iter().map(|&i| d.row(i).depth).collect();
            let top = depth.iter().copied().min()?;
            let lines: Vec<String> = rows.iter().zip(&depth).map(|(&i, &dp)| format!("{}{}", "  ".repeat(dp - top), line(i, a, z))).collect();
            return Some(Job::Text(lines.join("\n")));
        }
        let t = &d.tree;
        // 選到的節點；整個在另一個選到的節點裡面的不用另外記
        let mut picked: Vec<u32> = Vec::new();
        let mut covered_to = 0;
        for &n in &d.rows[first..=last] {
            if (n as usize) < covered_to { continue; }
            picked.push(n);
            covered_to = t.next(n as usize);
        }
        let head = *picked.first()? as usize;
        // 最外層：全部節點共同的上層（只選到一個節點就是它的上層）
        let tail = *picked.last()? as usize;
        let mut root = match t.parent(head) { Some(p) => p, None => head };
        while t.next(root) <= tail { match t.parent(root) { Some(p) => root = p, None => break } }
        Some(Job::Structure(t.clone(), root, picked))
    }
}
