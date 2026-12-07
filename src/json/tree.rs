//! 單次掃描的 JSON 解析器：節點照出現順序（前序）排在一個陣列裡，鍵和值的文字要顯示時才從原文切出來。
//! 一個節點 20 位元組；子節點緊接在父節點後面，`next` 是整棵子樹之後的位置。不用遞迴，巢狀多深都不會爆堆疊。

use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::i18n::Key;

pub const OBJECT: u32 = 0;
pub const ARRAY: u32 = 1;
pub const STRING: u32 = 2;
pub const NUMBER: u32 = 3;
pub const BOOL: u32 = 4;
pub const NULL: u32 = 5;

const NONE: u32 = u32::MAX;
const COUNT: u32 = (1 << 29) - 1;

#[derive(Clone, Copy)]
pub struct Node {
    /// 物件成員：鍵（開頭引號）在原文的位置；陣列元素：索引
    key: u32,
    /// 值在原文的開頭
    start: u32,
    /// 這棵子樹之後的下一個節點
    next: u32,
    parent: u32,
    /// 高 3 位元是種類，其餘是子節點數
    info: u32,
}

pub struct Tree {
    pub text: String,
    nodes: Vec<Node>,
    /// 原文模式用的版面（原樣、格式化），要用到才算；兩欄共用
    pub layouts: [OnceLock<std::sync::Arc<super::raw::Layout>>; 2],
}

#[derive(Debug, PartialEq)]
pub struct Error {
    pub line: usize,
    pub column: usize,
    pub message: Key,
    /// 出錯那一行（太長時只取錯誤附近）和錯誤在裡面的第幾個字
    pub excerpt: String,
    pub caret: usize,
}

fn error_at(text: &str, pos: usize, message: Key) -> Error {
    let mut pos = pos.min(text.len());
    while !text.is_char_boundary(pos) { pos -= 1; }
    let begin = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    let end = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
    let line = text[..begin].bytes().filter(|b| *b == b'\n').count() + 1;
    let column = text[begin..pos].chars().count() + 1;
    let skip = column.saturating_sub(60);
    let excerpt: String = text[begin..end].trim_end_matches('\r').chars().skip(skip).take(120).map(|c| if c == '\t' { ' ' } else { c }).collect();
    Error { line, column, message, excerpt, caret: column - 1 - skip }
}

struct Parser<'a> { b: &'a [u8], i: usize }

type Fail = (usize, Key);

impl Parser<'_> {
    fn space(&mut self) { while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.b.get(self.i) { self.i += 1; } }
    fn peek(&self) -> Option<u8> { self.b.get(self.i).copied() }
    fn string(&mut self) -> Result<(), Fail> {
        let open = self.i;
        self.i += 1;
        loop {
            // 大部分字元不用特別處理：一路跳到引號、反斜線或控制字元
            while self.b.get(self.i).is_some_and(|&c| c != b'"' && c != b'\\' && c >= 0x20) { self.i += 1; }
            match self.peek() {
                Some(b'"') => { self.i += 1; return Ok(()); }
                Some(b'\\') => match self.b.get(self.i + 1) {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.i += 2,
                    Some(b'u') if self.b.get(self.i + 2..self.i + 6).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => self.i += 6,
                    _ => return Err((self.i, Key::BadEscape)),
                },
                Some(_) => return Err((self.i, Key::BadControl)),
                None => return Err((open, Key::OpenString)),
            }
        }
    }
    fn digits(&mut self) -> usize { let a = self.i; while self.peek().is_some_and(|c| c.is_ascii_digit()) { self.i += 1; } self.i - a }
    fn number(&mut self) -> Result<(), Fail> {
        let a = self.i;
        if self.peek() == Some(b'-') { self.i += 1; }
        if self.peek() == Some(b'0') { self.i += 1; } else if self.digits() == 0 { return Err((a, Key::BadNumber)); }
        if self.peek() == Some(b'.') { self.i += 1; if self.digits() == 0 { return Err((a, Key::BadNumber)); } }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) { self.i += 1; }
            if self.digits() == 0 { return Err((a, Key::BadNumber)); }
        }
        if self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'.') { return Err((a, Key::BadNumber)); }
        Ok(())
    }
    fn word(&mut self, w: &[u8]) -> Result<(), Fail> {
        if !self.b[self.i..].starts_with(w) { return Err((self.i, Key::BadValue)); }
        self.i += w.len();
        Ok(())
    }
}

fn scan(text: &str) -> Result<Vec<Node>, Fail> {
    if text.len() >= (1 << 30) { return Err((0, Key::TooLarge)); }
    let mut p = Parser { b: text.as_bytes(), i: if text.starts_with('\u{feff}') { 3 } else { 0 } };
    let mut nodes: Vec<Node> = Vec::with_capacity(text.len() / 16 + 1);
    // 還沒收尾的物件、陣列
    let mut open: Vec<u32> = Vec::new();
    loop {
        // 一個值（物件成員前面先讀鍵）
        let parent = open.last().copied().unwrap_or(NONE);
        let mut key = 0;
        if parent != NONE {
            let n = &nodes[parent as usize];
            if n.info >> 29 == OBJECT {
                p.space();
                if p.peek() != Some(b'"') { return Err((p.i, Key::WantKey)); }
                key = p.i as u32;
                p.string()?;
                p.space();
                if p.peek() != Some(b':') { return Err((p.i, Key::WantColon)); }
                p.i += 1;
            } else {
                key = n.info & COUNT;
            }
            nodes[parent as usize].info += 1;
        }
        p.space();
        let start = p.i as u32;
        let id = nodes.len() as u32;
        let kind = match p.peek() {
            Some(b'{') => OBJECT,
            Some(b'[') => ARRAY,
            Some(b'"') => { p.string()?; STRING }
            Some(b'-' | b'0'..=b'9') => { p.number()?; NUMBER }
            Some(b't') => { p.word(b"true")?; BOOL }
            Some(b'f') => { p.word(b"false")?; BOOL }
            Some(b'n') => { p.word(b"null")?; NULL }
            Some(_) => return Err((p.i, Key::WantValue)),
            None => return Err((p.i, Key::UnexpectedEnd)),
        };
        nodes.push(Node { key, start, next: id + 1, parent, info: kind << 29 });
        if kind <= ARRAY {
            p.i += 1;
            p.space();
            let close = if kind == OBJECT { b'}' } else { b']' };
            if p.peek() == Some(close) { p.i += 1; } else { open.push(id); continue; }
        }
        // 值讀完：逗號接下一個，右括號收尾（可能連續好幾層）
        loop {
            p.space();
            let Some(&top) = open.last() else {
                if p.i < p.b.len() { return Err((p.i, Key::Trailing)); }
                nodes.shrink_to_fit();
                return Ok(nodes);
            };
            let object = nodes[top as usize].info >> 29 == OBJECT;
            match p.peek() {
                Some(b',') => { p.i += 1; break; }
                Some(b'}') if object => {}
                Some(b']') if !object => {}
                None => return Err((p.i, if object { Key::OpenObject } else { Key::OpenArray })),
                _ => return Err((p.i, if object { Key::WantCommaObject } else { Key::WantCommaArray })),
            }
            p.i += 1;
            nodes[top as usize].next = nodes.len() as u32;
            open.pop();
        }
    }
}

pub fn parse(text: String) -> Result<Tree, Error> {
    match scan(&text) {
        Ok(nodes) => Ok(Tree { text, nodes, layouts: Default::default() }),
        Err((pos, m)) => Err(error_at(&text, pos, m)),
    }
}

/// 引號開頭的字串在原文裡到哪裡結束（含引號；內容解析時已經檢查過）
fn string_end(b: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < b.len() { match b[i] { b'"' => return i + 1, b'\\' => i += 2, _ => i += 1 } }
    b.len()
}

/// 引號包起來的原文 → 實際內容
pub fn unescape(raw: &str) -> String {
    let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or("");
    if !inner.contains('\\') { return inner.to_string(); }
    serde_json::from_str::<String>(raw).unwrap_or_else(|_| inner.to_string())
}

impl Tree {
    pub fn len(&self) -> usize { self.nodes.len() }
    pub fn kind(&self, n: usize) -> u32 { self.nodes[n].info >> 29 }
    pub fn count(&self, n: usize) -> usize { (self.nodes[n].info & COUNT) as usize }
    pub fn next(&self, n: usize) -> usize { self.nodes[n].next as usize }
    pub fn parent(&self, n: usize) -> Option<usize> { (self.nodes[n].parent != NONE).then(|| self.nodes[n].parent as usize) }
    /// 有東西可以展開
    pub fn expandable(&self, n: usize) -> bool { self.kind(n) <= ARRAY && self.count(n) > 0 }
    pub fn depth(&self, mut n: usize) -> usize { let mut d = 0; while let Some(p) = self.parent(n) { n = p; d += 1; } d }

    /// 物件成員的鍵（原文，含引號）
    pub fn raw_key(&self, n: usize) -> Option<&str> {
        let p = self.parent(n)?;
        if self.kind(p) != OBJECT { return None; }
        let a = self.nodes[n].key as usize;
        Some(&self.text[a..string_end(self.text.as_bytes(), a)])
    }
    pub fn index(&self, n: usize) -> Option<usize> {
        let p = self.parent(n)?;
        (self.kind(p) == ARRAY).then(|| self.nodes[n].key as usize)
    }
    /// 鍵的文字；陣列元素是索引，最外層沒有
    pub fn key(&self, n: usize) -> Option<String> {
        self.raw_key(n).map(unescape).or_else(|| self.index(n).map(|i| i.to_string()))
    }

    /// 純量值的原文
    pub fn scalar(&self, n: usize) -> &str {
        let b = self.text.as_bytes();
        let a = self.nodes[n].start as usize;
        let end = match self.kind(n) {
            STRING => string_end(b, a),
            NULL => a + 4,
            BOOL => a + if b[a] == b't' { 4 } else { 5 },
            NUMBER => { let mut i = a; while i < b.len() && matches!(b[i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') { i += 1; } i }
            _ => a + 1,
        };
        &self.text[a..end]
    }

    /// 節點在原文的開頭（物件成員從鍵開始）、值的開頭
    pub fn starts(&self, n: usize) -> (usize, usize) {
        let value = self.nodes[n].start as usize;
        (if self.raw_key(n).is_some() { self.nodes[n].key as usize } else { value }, value)
    }

    /// 排版好的 JSON（兩格縮排）
    pub fn pretty(&self, n: usize) -> String { self.format(n, &mut |_, _, _| {}) }

    /// 排版好的 JSON 和每個節點在裡面的範圍（只用在整份）
    pub fn pretty_spans(&self, n: usize) -> (String, Vec<(u32, u32)>) {
        let mut spans = vec![(0u32, 0u32); self.len()];
        let out = self.format(n, &mut |i, end, at| if end { spans[i].1 = at as u32 } else { spans[i].0 = at as u32 });
        (out, spans)
    }

    /// `at`（節點, 是結尾, 位置）
    fn format(&self, n: usize, at: &mut dyn FnMut(usize, bool, usize)) -> String {
        let mut out = String::new();
        let mut closers: Vec<(usize, char, usize)> = Vec::new();
        let end = self.next(n);
        let mut i = n;
        while i < end {
            if i != n {
                out.push('\n');
                indent(&mut out, closers.len());
            }
            at(i, false, out.len());
            if i != n { if let Some(k) = self.raw_key(i) { out.push_str(k); out.push_str(": "); } }
            match self.kind(i) {
                k @ (OBJECT | ARRAY) => {
                    let (a, z) = if k == OBJECT { ('{', '}') } else { ('[', ']') };
                    out.push(a);
                    if self.count(i) == 0 { out.push(z); at(i, true, out.len()); } else { closers.push((self.next(i), z, i)); }
                }
                _ => { out.push_str(self.scalar(i)); at(i, true, out.len()); }
            }
            i += 1;
            while closers.last().is_some_and(|c| c.0 == i) {
                let Some((_, z, node)) = closers.pop() else { break };
                out.push('\n');
                indent(&mut out, closers.len());
                out.push(z);
                at(node, true, out.len());
            }
            if i < end && !closers.is_empty() && !out.ends_with(['{', '[']) { out.push(','); }
        }
        out
    }

    /// `root` 底下只留 `picked`（照節點編號排、彼此不包含）和通到它們的路徑；排版和 [`Tree::pretty`] 一樣
    pub fn pretty_only(&self, root: usize, picked: &[u32]) -> String {
        let mut out = String::new();
        // (這個容器之後的節點, 收尾的字)
        let mut closers: Vec<(usize, char)> = Vec::new();
        let close = |out: &mut String, closers: &mut Vec<(usize, char)>, at: usize| {
            while closers.last().is_some_and(|c| c.0 <= at) {
                let Some((_, z)) = closers.pop() else { break };
                out.push('\n');
                indent(out, closers.len());
                out.push(z);
            }
        };
        // 整棵都要的範圍到哪裡
        let mut whole = 0;
        let mut i = root;
        while i < self.next(root) {
            close(&mut out, &mut closers, i);
            if i >= whole {
                let at = picked.partition_point(|&p| (p as usize) < i);
                match picked.get(at) {
                    Some(&p) if p as usize == i => whole = self.next(i),
                    Some(&p) if (p as usize) < self.next(i) => {}
                    _ => { i = self.next(i); continue; }
                }
            }
            if i != root {
                if !out.ends_with(['{', '[']) { out.push(','); }
                out.push('\n');
                indent(&mut out, closers.len());
                if let Some(k) = self.raw_key(i) { out.push_str(k); out.push_str(": "); }
            }
            match self.kind(i) {
                k @ (OBJECT | ARRAY) => {
                    let (a, z) = if k == OBJECT { ('{', '}') } else { ('[', ']') };
                    out.push(a);
                    if self.count(i) == 0 { out.push(z); } else { closers.push((self.next(i), z)); }
                }
                _ => out.push_str(self.scalar(i)),
            }
            i += 1;
        }
        close(&mut out, &mut closers, usize::MAX);
        out
    }

    /// 路徑裡自己這一段：`.name`、`["有 空格"]`、`[3]`
    pub fn push_segment(&self, out: &mut String, n: usize) {
        if let Some(i) = self.index(n) { let _ = write!(out, "[{i}]"); return; }
        let Some(raw) = self.raw_key(n) else { return };
        let k = unescape(raw);
        let plain = !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') && !k.starts_with(|c: char| c.is_numeric());
        if plain { out.push('.'); out.push_str(&k); } else { out.push('['); out.push_str(raw); out.push(']'); }
    }

    /// 同一個路徑在另一份裡的節點；沒有就給找得到的最深上層（第二個值＝是不是剛好那個）
    pub fn counterpart(&self, n: usize, other: &Tree) -> (usize, bool) {
        let mut chain = vec![n];
        while let Some(p) = self.parent(*chain.last().unwrap_or(&0)) { chain.push(p); }
        let mut at = 0;
        // 最後一個是最外層
        for &mine in chain.iter().rev().skip(1) {
            let (index, key) = (self.index(mine), self.raw_key(mine));
            let end = other.next(at);
            let mut child = at + 1;
            let mut found = None;
            while child < end {
                let same = match index { Some(i) => other.index(child) == Some(i), None => other.raw_key(child).is_some_and(|k| Some(k) == key || Some(unescape(k)) == key.map(unescape)) };
                if same { found = Some(child); break; }
                child = other.next(child);
            }
            match found { Some(c) => at = c, None => return (at, false) }
        }
        (at, true)
    }

    /// `$.items[3].name`
    pub fn path(&self, n: usize) -> String {
        let mut chain = vec![n];
        while let Some(p) = self.parent(*chain.last().unwrap()) { chain.push(p); }
        let mut s = String::from("$");
        for &i in chain.iter().rev() { self.push_segment(&mut s, i); }
        s
    }
}

fn indent(out: &mut String, depth: usize) { for _ in 0..depth { out.push_str("  "); } }

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(s: &str) -> Tree { parse(s.to_string()).unwrap_or_else(|e| panic!("{e:?}")) }

    #[test] fn node_is_small() { assert_eq!(std::mem::size_of::<Node>(), 20); }

    #[test] fn structure_and_counts() {
        let t = tree(r#"{"a":[1,2,{"b":null}],"c":{},"d":[],"e":true}"#);
        assert_eq!((t.kind(0), t.count(0), t.next(0)), (OBJECT, 4, t.len()));
        assert_eq!((t.kind(1), t.count(1), t.key(1).unwrap()), (ARRAY, 3, "a".to_string()));
        assert_eq!(t.path(5), "$.a[2].b");
        assert_eq!(t.depth(5), 3);
        assert!(!t.expandable(6) && !t.expandable(7));
        assert_eq!(t.scalar(8), "true");
    }

    #[test] fn escapes_and_unicode() {
        let t = tree("\u{feff} {\"鍵 一\": \"引號 \\\" 換行\\n \\u4e2d 😀\", \"n\": -1.5e+3} ");
        assert_eq!(t.key(1).unwrap(), "鍵 一");
        assert_eq!(unescape(t.scalar(1)), "引號 \" 換行\n 中 😀");
        assert_eq!(t.scalar(2), "-1.5e+3");
        assert_eq!(t.path(1), "$[\"鍵 一\"]");
        assert_eq!(tree(r#"{"中文":1,"a.b":2,"9x":3}"#).path(1), "$.中文");
        assert_eq!(tree(r#"{"中文":1,"a.b":2,"9x":3}"#).path(2), "$[\"a.b\"]");
        assert_eq!(tree(r#"{"中文":1,"a.b":2,"9x":3}"#).path(3), "$[\"9x\"]");
        assert_eq!(tree("\"只有字串\"").path(0), "$");
    }

    #[test] fn deep_nesting() {
        let n = 200_000;
        let t = tree(&format!("{}1{}", "[".repeat(n), "]".repeat(n)));
        assert_eq!(t.len(), n + 1);
        assert_eq!(t.depth(n), n);
        assert!(t.path(n).starts_with("$[0][0]"));
    }

    #[test] fn pretty_matches_serde_layout() {
        let src = r#"{"b":[1,{"c":[]},"x"],"a":{},"z":null}"#;
        let t = tree(src);
        assert_eq!(t.pretty(0), "{\n  \"b\": [\n    1,\n    {\n      \"c\": []\n    },\n    \"x\"\n  ],\n  \"a\": {},\n  \"z\": null\n}");
        assert_eq!(t.pretty(3), "{\n  \"c\": []\n}");
        assert_eq!(t.pretty(2), "1");
        assert_eq!(t.pretty(1), "[\n  1,\n  {\n    \"c\": []\n  },\n  \"x\"\n]");
    }

    #[test] fn error_positions() {
        let e = parse("{\n  \"a\": 1,\n  \"b\" 2\n}".to_string()).err().unwrap();
        assert_eq!((e.line, e.column, e.excerpt.as_str(), e.caret), (3, 7, "  \"b\" 2", 6));
        for bad in ["", "{", "[1,]", "{\"a\":1,}", "01", "1.", "\"a", "\"\\x\"", "tru", "[1] 2", "{a:1}", "[1}", "\"\u{1}\""] {
            assert!(parse(bad.to_string()).is_err(), "{bad:?}");
        }
        let long = format!("[\"{}\", x]", "長".repeat(500));
        let e = parse(long).err().unwrap();
        assert!(e.excerpt.chars().count() <= 120 && e.excerpt.chars().nth(e.caret) == Some('x'));
    }
}
