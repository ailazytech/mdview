//! 一份打開的 JSON：哪些節點展開著、畫面上依序有哪些列。列的內容在 ListView 要畫的時候才組出來。

use std::collections::HashSet;
use std::sync::Arc;

use super::tree::{Tree, ARRAY, OBJECT};

/// 一列最多顯示這麼多字（完整內容用「複製值」）
pub const SHOWN: usize = 400;

pub struct Doc {
    /// 同一個檔案在兩欄時共用一份
    pub tree: Arc<Tree>,
    open: Vec<bool>,
    /// 畫面上的列：節點編號
    pub rows: Vec<u32>,
    pub current: usize,
    /// 只顯示命中時：看得到子節點的那些節點（照編號排）
    filter: Option<Vec<u32>>,
}

/// 離開分頁或重新載入前記下的展開狀態（用路徑記，內容改了也對得上）
#[derive(Default, Clone)]
pub struct Memory {
    /// true＝大部分都展開著，`paths` 記的是收合的
    inverted: bool,
    paths: HashSet<String>,
    current: Option<String>,
}

/// 展開狀態有變時，畫面上的列從 `at` 起拿掉 `removed` 列、補上 `added` 列
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Change { pub at: usize, pub removed: usize, pub added: usize }

#[derive(Debug, PartialEq)]
pub struct Row { pub depth: usize, pub key: String, pub value: String, pub kind: u32, pub arrow: u8, pub index: bool }

fn clip(s: &str) -> String {
    match s.char_indices().nth(SHOWN) { Some((i, _)) => format!("{}…", &s[..i]), None => s.to_string() }
}

impl Doc {
    /// 第一次打開展開到第 2 層
    pub fn new(tree: Tree) -> Self { Self::shared(Arc::new(tree)) }

    pub fn shared(tree: Arc<Tree>) -> Self {
        let mut d = Self { open: vec![false; tree.len()], tree, rows: Vec::new(), current: 0, filter: None };
        d.set_depth(2);
        d
    }

    pub fn is_open(&self, n: usize) -> bool { self.open[n] }

    fn collect(&self, from: usize, end: usize, out: &mut Vec<u32>) {
        let mut i = from;
        while i < end {
            out.push(i as u32);
            i = if self.open[i] { i + 1 } else { self.tree.next(i) };
        }
    }

    pub fn rebuild(&mut self) {
        if self.filter.is_some() { return; }
        let keep = self.rows.get(self.current).copied();
        let mut rows = Vec::new();
        self.collect(0, self.tree.len(), &mut rows);
        self.rows = rows;
        self.current = keep.map_or(0, |n| self.row_near(n as usize));
    }

    pub fn filtered(&self) -> bool { self.filter.is_some() }

    /// 只顯示 `nodes` 和它們的上層；`None`＝照平常的展開狀態
    pub fn set_filter(&mut self, nodes: Option<&[u32]>) {
        let keep = self.rows.get(self.current).copied();
        self.filter = None;
        let Some(nodes) = nodes else {
            self.rows.clear();
            self.rebuild();
            self.current = keep.map_or(0, |n| self.row_near(n as usize));
            return;
        };
        let mut seen = HashSet::new();
        let mut parents = HashSet::new();
        for &n in nodes {
            seen.insert(n);
            let mut at = n as usize;
            while let Some(p) = self.tree.parent(at) {
                at = p;
                if !parents.insert(p as u32) { break; }
                seen.insert(p as u32);
            }
        }
        let mut rows: Vec<u32> = seen.into_iter().collect();
        rows.sort_unstable();
        let mut parents: Vec<u32> = parents.into_iter().collect();
        parents.sort_unstable();
        self.rows = rows;
        self.filter = Some(parents);
        self.current = keep.map_or(0, |n| self.row_near(n as usize)).min(self.rows.len().saturating_sub(1));
    }

    /// 讓節點看得到（展開它的上層）；列有變回傳 true
    pub fn reveal(&mut self, n: usize) -> bool {
        if self.filter.is_some() { return false; }
        let (mut at, mut changed) = (n, false);
        while let Some(p) = self.tree.parent(at) {
            at = p;
            if !self.open[p] { self.open[p] = true; changed = true; }
        }
        if changed { self.rebuild(); }
        changed
    }

    /// 節點所在的列；藏在收合裡面就是包住它、看得到的那一層
    pub fn row_near(&self, n: usize) -> usize {
        // rows 照節點編號遞增
        match self.rows.binary_search(&(n as u32)) { Ok(i) => i, Err(i) => i.saturating_sub(1) }
    }

    /// 展開到第 `depth` 層（比它淺的都展開，其他收合）
    pub fn set_depth(&mut self, depth: usize) {
        let mut ends: Vec<usize> = Vec::new();
        for i in 0..self.tree.len() {
            while ends.last().is_some_and(|&e| e <= i) { ends.pop(); }
            self.open[i] = self.tree.expandable(i) && ends.len() < depth;
            if self.tree.expandable(i) { ends.push(self.tree.next(i)); }
        }
        self.rebuild();
    }

    pub fn expand_all(&mut self) { self.set_depth(usize::MAX); }

    /// 展開或收合第 `row` 列；`deep`＝連子節點一起
    pub fn set_open(&mut self, row: usize, on: bool, deep: bool) -> Option<Change> {
        let n = *self.rows.get(row)? as usize;
        if self.filter.is_some() || !self.tree.expandable(n) || (!deep && self.open[n] == on) { return None; }
        let end = self.tree.next(n);
        // 目前在畫面上的子孫
        let removed = self.rows[row + 1..].partition_point(|&r| (r as usize) < end);
        if deep { for i in n..end { self.open[i] = on && self.tree.expandable(i); } } else { self.open[n] = on; }
        let mut add = Vec::new();
        if self.open[n] { self.collect(n + 1, end, &mut add); }
        let change = Change { at: row + 1, removed, added: add.len() };
        let cur = self.current;
        self.rows.splice(row + 1..row + 1 + removed, add);
        if cur > row {
            self.current = if cur > row + removed { cur - removed + change.added } else { row };
        }
        Some(change)
    }

    /// 直接指定節點展開或收合（另一欄同步過來的）；藏在收合裡面也照記。列有變回傳 true
    pub fn set_node(&mut self, n: usize, on: bool, deep: bool) -> bool {
        if self.filter.is_some() || !self.tree.expandable(n) { return false; }
        if !deep && self.open[n] == on { return false; }
        if deep { for i in n..self.tree.next(n) { self.open[i] = on && self.tree.expandable(i); } } else { self.open[n] = on; }
        self.rebuild();
        true
    }

    pub fn toggle(&mut self, row: usize, deep: bool) -> Option<Change> {
        let n = *self.rows.get(row)? as usize;
        self.set_open(row, !self.open[n], deep)
    }

    pub fn row(&self, row: usize) -> Row {
        let n = self.rows[row] as usize;
        let t = &self.tree;
        let kind = t.kind(n);
        let open = match &self.filter { Some(f) => f.binary_search(&(n as u32)).is_ok(), None => self.open[n] };
        let value = match kind {
            OBJECT | ARRAY => {
                let c = t.count(n);
                match (kind == OBJECT, c, open) {
                    (true, 0, _) => "{}".to_string(),
                    (false, 0, _) => "[]".to_string(),
                    (true, _, false) => format!("{{…}} {}", items(c)),
                    (false, _, false) => format!("[…] {}", items(c)),
                    (true, _, true) => format!("{{ {}", items(c)),
                    (false, _, true) => format!("[ {}", items(c)),
                }
            }
            _ => clip(t.scalar(n)),
        };
        let arrow = if !t.expandable(n) { 0 } else if open { 2 } else { 1 };
        Row { depth: t.depth(n), key: t.key(n).map(|k| clip(&k)).unwrap_or_default(), value, kind, arrow, index: t.index(n).is_some() }
    }

    pub fn memory(&self) -> Memory {
        let t = &self.tree;
        // 看得到的列裡展開和收合哪邊少就記哪邊
        let containers = || self.rows.iter().map(|&r| r as usize).filter(|&n| t.expandable(n));
        let opened = containers().filter(|&n| self.open[n]).count();
        let inverted = opened * 2 > containers().count() && opened > 64;
        let paths = containers().filter(|&n| self.open[n] != inverted).map(|n| t.path(n)).collect();
        Memory { inverted, paths, current: self.rows.get(self.current).map(|&n| t.path(n as usize)) }
    }

    pub fn restore(&mut self, m: &Memory) {
        let t = &self.tree;
        self.open.iter_mut().for_each(|o| *o = false);
        let mut path = String::from("$");
        // (子樹結尾, 加上這層之前的路徑長度)
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut current = None;
        let mut i = 0;
        while i < t.len() {
            while let Some(&(end, len)) = stack.last() { if end > i { break; } path.truncate(len); stack.pop(); }
            let len = path.len();
            t.push_segment(&mut path, i);
            if m.current.as_deref() == Some(path.as_str()) { current = Some(i); }
            if t.expandable(i) && (m.paths.contains(&path) != m.inverted) {
                self.open[i] = true;
                stack.push((t.next(i), len));
                i += 1;
            } else {
                path.truncate(len);
                i = t.next(i);
            }
        }
        self.rows.clear();
        self.rebuild();
        self.current = current.map_or(0, |n| self.row_near(n));
    }
}

fn items(n: usize) -> String { crate::i18n::f(crate::i18n::plural(n, crate::i18n::Key::ItemsOne, crate::i18n::Key::Items), &[&n]) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::tree::parse;

    fn doc(s: &str) -> Doc { Doc::new(parse(s.to_string()).unwrap()) }
    fn shown(d: &Doc) -> Vec<String> {
        (0..d.rows.len()).map(|i| { let r = d.row(i); format!("{}{}={}", "  ".repeat(r.depth), r.key, r.value) }).collect()
    }

    #[test] fn default_two_levels_and_toggle() {
        let mut d = doc(r#"{"a":{"b":{"c":1}},"d":[1,2],"e":"x"}"#);
        assert_eq!(shown(&d), ["={ 3 項", "  a={ 1 項", "    b={…} 1 項", "  d=[ 2 項", "    0=1", "    1=2", "  e=\"x\""]);
        // 收合 d：只拿掉它的子列
        assert_eq!(d.toggle(3, false), Some(Change { at: 4, removed: 2, added: 0 }));
        assert_eq!(shown(&d)[3], "  d=[…] 2 項");
        assert_eq!(d.toggle(3, false), Some(Change { at: 4, removed: 0, added: 2 }));
        // 收合最外層再打開：裡面維持原樣
        d.toggle(0, false);
        assert_eq!(d.rows.len(), 1);
        d.toggle(0, false);
        assert_eq!(d.rows.len(), 7);
        // 連子節點一起
        d.toggle(1, true);
        assert_eq!(shown(&d).len(), 6);
        d.toggle(1, true);
        assert_eq!(shown(&d)[3], "      c=1");
        d.set_depth(1);
        assert_eq!(d.rows.len(), 4);
        d.expand_all();
        assert_eq!(d.rows.len(), d.tree.len());
        d.set_depth(0);
        assert_eq!(shown(&d), ["={…} 3 項"]);
        // 純量不能展開
        d.expand_all();
        assert_eq!(d.toggle(6, false), None);
    }

    #[test] fn current_row_follows() {
        let mut d = doc(r#"[[1,2],[3,4],5]"#);
        d.current = 7;
        d.toggle(1, false);
        assert_eq!(d.row(d.current).value, "5");
        d.current = 3;
        d.toggle(2, false);
        assert_eq!(d.current, 2, "目前列被收起來就停在父節點");
    }

    #[test] fn reload_keeps_expansion() {
        let mut d = doc(r#"{"x":{"y":{"z":[1]}},"w":{"v":1}}"#);
        d.expand_all();
        d.toggle(d.rows.len() - 2, false);
        d.current = 2;
        let m = d.memory();
        // 內容改了：前面插進新成員，展開狀態照路徑對回去
        let mut n = doc(r#"{"new":[1],"x":{"y":{"z":[1,2]}},"w":{"v":1}}"#);
        n.restore(&m);
        assert_eq!(shown(&n), ["={ 3 項", "  new=[…] 1 項", "  x={ 1 項", "    y={ 1 項", "      z=[ 2 項", "        0=1", "        1=2", "  w={…} 1 項"]);
        assert_eq!(n.tree.path(n.rows[n.current] as usize), "$.x.y");
    }

    #[test] fn memory_of_mostly_open_tree() {
        let src = format!("[{}]", vec![r#"{"a":[1]}"#; 200].join(","));
        let mut d = doc(&src);
        d.expand_all();
        d.toggle(1, false);
        let m = d.memory();
        assert!(m.inverted && m.paths.len() == 1);
        let mut n = doc(&src);
        n.restore(&m);
        assert_eq!(n.rows, d.rows);
    }
}
