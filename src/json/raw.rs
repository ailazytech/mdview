//! 原文模式：整份文字切成列（太長的行再切段，行號只標第一段），並記每個節點在文字裡的範圍，
//! 樹和原文可以互相對應。算一次就掛在解析結果上，左右兩欄共用。

use super::tree::{Tree, ARRAY};

/// 一列最多這麼多位元組，超過就切到下一列
const WRAP: usize = 100;
/// 有超過這麼多字的行（或整份壓成一行）：原文預設顯示格式化後的
pub const LONG: usize = 2000;

pub struct Line {
    pub start: u32,
    pub end: u32,
    /// 行號；0＝上一行太長切出來的後段
    pub number: u32,
}

pub struct Layout {
    /// 格式化後的文字；`None`＝照原樣，直接用解析的那份
    text: Option<String>,
    /// 每個節點在文字裡的範圍（物件成員從鍵開始）
    pub spans: Vec<(u32, u32)>,
    pub lines: Vec<Line>,
}

/// 這份原文要不要預設格式化
pub fn needs_format(text: &str) -> bool {
    let body = text.trim();
    !body.contains('\n') || body.split('\n').any(|l| l.len() > LONG && l.chars().count() > LONG)
}

fn split(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0;
    for (n, line) in text.split('\n').enumerate() {
        let body = line.strip_suffix('\r').unwrap_or(line);
        let mut from = 0;
        loop {
            let mut to = (from + WRAP).min(body.len());
            while !body.is_char_boundary(to) { to -= 1; }
            lines.push(Line { start: (at + from) as u32, end: (at + to) as u32, number: if from == 0 { n as u32 + 1 } else { 0 } });
            if to >= body.len() { break; }
            from = to;
        }
        at += line.len() + 1;
    }
    // 檔尾的換行不另外算一行
    if lines.len() > 1 && lines.last().is_some_and(|l| l.start as usize == text.len()) { lines.pop(); }
    lines
}

impl Layout {
    pub fn formatted(t: &Tree) -> Self {
        let (text, spans) = t.pretty_spans(0);
        let lines = split(&text);
        Self { text: Some(text), spans, lines }
    }

    pub fn original(t: &Tree) -> Self {
        let b = t.text.as_bytes();
        let mut spans: Vec<(u32, u32)> = vec![(0, 0); t.len()];
        // 每個節點最後一個子節點的結尾：從後面往前算，第一次看到的子節點就是最後一個
        let mut last = vec![0u32; t.len()];
        for n in (0..t.len()).rev() {
            let (start, value) = t.starts(n);
            let end = if t.kind(n) <= ARRAY {
                let mut i = if last[n] > 0 { last[n] as usize } else { value + 1 };
                while i < b.len() && !matches!(b[i], b'}' | b']') { i += 1; }
                (i + 1).min(b.len())
            } else {
                value + t.scalar(n).len()
            };
            spans[n] = (start as u32, end as u32);
            if let Some(p) = t.parent(n) { if last[p] == 0 { last[p] = end as u32; } }
        }
        Self { text: None, spans, lines: split(&t.text) }
    }

    pub fn text<'a>(&'a self, t: &'a Tree) -> &'a str { self.text.as_deref().unwrap_or(&t.text) }

    pub fn line<'a>(&'a self, t: &'a Tree, i: usize) -> &'a str {
        let l = &self.lines[i];
        &self.text(t)[l.start as usize..l.end as usize]
    }

    /// 文字位置在第幾列
    pub fn row_of(&self, pos: u32) -> usize { self.lines.partition_point(|l| l.start <= pos).saturating_sub(1) }

    /// 節點占哪幾列（含頭尾）
    pub fn rows_of(&self, n: usize) -> (usize, usize) {
        let (a, z) = self.spans[n];
        (self.row_of(a), self.row_of(z.saturating_sub(1).max(a)))
    }

    /// 包住這個位置最深的節點
    pub fn node_at(&self, t: &Tree, pos: u32) -> usize {
        let mut n = self.spans.partition_point(|s| s.0 <= pos).saturating_sub(1);
        while self.spans[n].1 <= pos { match t.parent(n) { Some(p) => n = p, None => break } }
        n
    }

    /// 第 `row` 列、左邊數來第 `cell` 個半形字寬的位置（中日韓字算兩格）。點在行首空白算第一個字、點在行尾後面算最後一個字
    pub fn position(&self, t: &Tree, row: usize, cell: f32) -> u32 {
        let Some(l) = self.lines.get(row) else { return 0 };
        let s = self.line(t, row);
        let first = s.len() - s.trim_start().len();
        let last = s.trim_end().trim_end_matches(',').char_indices().last().map_or(0, |(i, _)| i);
        let mut x = 0.0;
        let mut at = s.len();
        for (i, c) in s.char_indices() {
            x += if c >= '\u{2e80}' { 2.0 } else { 1.0 };
            if x > cell { at = i; break; }
        }
        l.start + at.clamp(first.min(last), last.max(first)) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::tree::parse;

    fn slice<'a>(l: &'a Layout, t: &'a Tree, n: usize) -> &'a str { &l.text(t)[l.spans[n].0 as usize..l.spans[n].1 as usize] }

    #[test] fn spans_of_both_layouts() {
        let src = "{\"a\": [1, {\"b\" : \"x]}\"} , [ ] ],\r\n \"c\":{ } , \"d\": true}\n";
        let t = parse(src.to_string()).unwrap();
        let o = Layout::original(&t);
        let f = Layout::formatted(&t);
        let all: Vec<&str> = (0..t.len()).map(|n| slice(&o, &t, n)).collect();
        assert_eq!(all[1], "\"a\": [1, {\"b\" : \"x]}\"} , [ ] ]");
        assert_eq!(all[2..], ["1", "{\"b\" : \"x]}\"}", "\"b\" : \"x]}\"", "[ ]", "\"c\":{ }", "\"d\": true"]);
        assert_eq!(slice(&f, &t, 3), "{\n      \"b\": \"x]}\"\n    }");
        assert_eq!(slice(&f, &t, 7), "\"d\": true");
        assert_eq!(slice(&f, &t, 0), f.text(&t));
        assert_eq!(f.text(&t), t.pretty(0));
    }

    #[test] fn one_line_formatted_numbers_and_mapping() {
        let t = parse(r#"{"name":"甲","items":[{"id":1},{"id":2,"tag":"中文值"}]}"#.to_string()).unwrap();
        assert!(needs_format(&t.text));
        assert!(!needs_format("{\n \"a\": 1\n}\n"));
        assert!(needs_format(&format!("{{\n \"a\": \"{}\"\n}}", "x".repeat(2100))));
        let f = Layout::formatted(&t);
        let numbers: Vec<u32> = f.lines.iter().map(|l| l.number).collect();
        assert_eq!(numbers, (1..=f.lines.len() as u32).collect::<Vec<_>>());
        // 第二個項目
        let second = (0..t.len()).find(|&n| t.path(n) == "$.items[1]").unwrap();
        let (a, z) = f.rows_of(second);
        assert_eq!((f.line(&t, a).trim(), f.line(&t, z).trim()), ("{", "}"));
        assert_eq!((a, z), (6, 9));
        // 點到某一列的某一格 → 最深的節點
        let at = |row, cell| t.path(f.node_at(&t, f.position(&t, row, cell)));
        assert_eq!(at(7, 0.0), "$.items[1].id");
        assert_eq!(at(8, 30.0), "$.items[1].tag");
        assert_eq!(at(9, 4.0), "$.items[1]");
        assert_eq!(at(2, 3.0), "$.items");
        assert_eq!(at(0, 0.0), "$");
    }

    #[test] fn long_lines_wrap_without_numbers() {
        let t = parse(format!("[\"{}\",\n2]", "中".repeat(100))).unwrap();
        let o = Layout::original(&t);
        assert!(o.lines.len() > 3 && o.lines[0].number == 1 && o.lines[1].number == 0 && o.lines.last().unwrap().number == 2);
        let joined: String = (0..o.lines.len() - 1).map(|i| o.line(&t, i)).collect();
        assert_eq!(joined, t.text.split('\n').next().unwrap());
    }
}
