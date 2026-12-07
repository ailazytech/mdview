//! 「複製 Markdown 原文」：預覽的每一塊、塊裡的每個字，對回原文的哪裡。
//! 只有要複製（或切換原文模式）時才解析一次記下來，開檔不花這個力氣。

use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

/// 畫面上一段字（`shown`）來自原文哪裡（`src`）
#[derive(Debug, Clone)]
pub struct Seg { pub shown: Range<usize>, pub src: Range<usize> }

/// 行內的一組記號（粗體、連結、行內程式碼…）：畫面上包住哪些字、原文含記號占哪裡
#[derive(Debug, Clone)]
pub struct Span {
    pub shown: Range<usize>,
    pub src: Range<usize>,
    /// 連結、圖片：選到一部分就整個帶走
    pub whole: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BlockSrc {
    pub range: Range<usize>,
    pub segs: Vec<Seg>,
    pub spans: Vec<Span>,
    /// 畫面上的字和記下來的對得上；對不上的只能整塊拿
    pub exact: bool,
}

/// 一段裡同時開著的行內記號最多記幾層、整段最多記幾組。超過的（只有故意做壞的檔案會）不逐字對回原文，
/// 選到一部分也整段拿：不然每次收尾、每次選取都要掃過全部的記號，幾萬層的巢狀會卡住好幾秒
const MAX_OPEN: usize = 64;
const MAX_SPANS: usize = 4096;

/// 解析時邊走邊記（掛在 `preview` 的 Builder 上）
#[derive(Default)]
pub struct Recorder {
    pub map: Vec<BlockSrc>,
    /// 目前這個事件在原文哪裡
    pub cur: Range<usize>,
    block: BlockSrc,
    /// 開著的行內記號：(HTML 標籤名或空, 原文開頭, 畫面開頭, 整個帶走)
    open: Vec<(String, usize, usize, bool)>,
    /// 這一塊的記號超過 [`MAX_OPEN`]／[`MAX_SPANS`]：只能整塊拿
    crowded: bool,
    /// 最近收掉的段落：段落裡的圖片用它的範圍
    pub last: Range<usize>,
    pub html_start: Option<usize>,
}

impl Recorder {
    /// 開始一塊。`exact_range`＝事件的範圍就是整塊（段落、標題）
    pub fn begin(&mut self, exact_range: bool) {
        let end = if exact_range { self.cur.end } else { self.cur.start };
        self.block = BlockSrc { range: self.cur.start..end, ..Default::default() };
        self.open.clear();
        self.crowded = false;
    }

    /// 段落收掉了。`shown`＝畫面上的字，`plain`＝收集時的字（頭尾還沒去空白）；沒畫出東西就給 None
    pub fn finish(&mut self, texts: Option<(&str, &str)>) {
        let mut b = std::mem::take(&mut self.block);
        self.open.clear();
        let crowded = std::mem::take(&mut self.crowded);
        self.last = b.range.clone();
        let Some((shown, plain)) = texts else { return };
        let lead = plain.len() - plain.trim_start().len();
        b.exact = shown == plain.trim() && !crowded;
        let fit = |r: &mut Range<usize>| { r.start = r.start.saturating_sub(lead).min(shown.len()); r.end = r.end.saturating_sub(lead).min(shown.len()); };
        b.segs.iter_mut().for_each(|s| fit(&mut s.shown));
        b.spans.iter_mut().for_each(|s| fit(&mut s.shown));
        self.map.push(b);
    }

    fn push_open(&mut self, name: String, start: usize, shown: usize, whole: bool) {
        if self.crowded || self.open.len() >= MAX_OPEN { self.crowded = true; } else { self.open.push((name, start, shown, whole)); }
    }

    fn push_span(&mut self, span: Span) {
        if self.crowded || self.block.spans.len() >= MAX_SPANS { self.crowded = true; } else { self.block.spans.push(span); }
    }

    /// 整塊就是一個元素（程式碼、表格、分隔線、圖片）
    pub fn whole(&mut self, range: Range<usize>) { self.map.push(BlockSrc { range, ..Default::default() }); }

    /// 一個事件處理完：`before`、`after`＝目前段落收集到的字數
    pub fn event(&mut self, source: &str, event: &Event, before: usize, after: usize) {
        let cur = self.cur.clone();
        match event {
            Event::Text(_) | Event::SoftBreak | Event::HardBreak => {
                if after > before { self.block.segs.push(Seg { shown: before..after, src: cur.clone() }); }
            }
            Event::Code(t) => {
                if after > before {
                    let at = source.get(cur.clone()).and_then(|s| s.find(&**t)).map_or(cur.clone(), |i| cur.start + i..cur.start + i + t.len());
                    self.block.segs.push(Seg { shown: before..after, src: at });
                    self.push_span(Span { shown: before..after, src: cur.clone(), whole: false });
                }
            }
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => self.push_open(String::new(), cur.start, after, false),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => self.push_open(String::new(), cur.start, after, true),
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image) => {
                if let Some(i) = self.open.iter().rposition(|o| o.0.is_empty()) {
                    let (_, start, shown, whole) = self.open.remove(i);
                    self.push_span(Span { shown: shown..after, src: start..cur.end, whole });
                }
            }
            Event::InlineHtml(h) => {
                for tok in crate::formats::tokenize(h) {
                    let crate::formats::Tok::Tag(t) = tok else { continue };
                    if t.closing {
                        if let Some(i) = self.open.iter().rposition(|o| o.0 == t.name) {
                            let (_, start, shown, _) = self.open.remove(i);
                            self.push_span(Span { shown: shown..after, src: start..cur.end, whole: false });
                        }
                    } else if !t.self_closing && !matches!(t.name.as_str(), "br" | "img" | "hr") {
                        self.push_open(t.name.clone(), cur.start, after, false);
                    }
                }
            }
            Event::TaskListMarker(_) => {}
            _ => return,
        }
        self.block.range.end = self.block.range.end.max(cur.end);
    }

    /// 範圍補到整行：開頭只差清單縮排、引言記號就含進去，結尾含到行尾（收尾的記號）
    pub fn into_map(mut self, source: &str) -> Vec<BlockSrc> {
        for b in &mut self.map { b.range = lines(source, b.range.clone()); }
        self.map
    }
}

fn lines(source: &str, r: Range<usize>) -> Range<usize> {
    let bytes = source.as_bytes();
    let mut start = r.start.min(bytes.len());
    let mut end = r.end.min(bytes.len()).max(start);
    let line = bytes[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    if bytes[line..start].iter().all(|b| matches!(b, b' ' | b'\t' | b'>')) { start = line; }
    while end > start && matches!(bytes[end - 1], b'\n' | b'\r' | b' ' | b'\t') { end -= 1; }
    // 停在行中間（結尾的 `**`、`)`）：含到行尾
    end += bytes[end..].iter().position(|&b| b == b'\n').unwrap_or(bytes.len() - end);
    while end > start && matches!(bytes[end - 1], b'\r' | b' ' | b'\t') { end -= 1; }
    start..end
}

/// 一塊裡的一個選取端點
pub struct Point<'a> {
    pub block: &'a BlockSrc,
    /// 預覽區塊的種類
    pub kind: i32,
    /// 程式碼區塊的內容
    pub code: &'a str,
    /// 畫面上字串的第幾個位元組、整串多長
    pub off: usize,
    pub len: usize,
}

impl Point<'_> {
    /// 程式碼內容在原文裡原封不動的位置（縮排的、引言裡的找不到）
    fn code_at(&self, source: &str) -> Option<usize> {
        if self.kind != crate::preview::CODE || self.code.is_empty() { return None; }
        source.get(self.block.range.clone())?.find(self.code).map(|i| self.block.range.start + i)
    }

    /// 能不能切在塊的中間
    fn inline(&self) -> bool {
        use crate::preview::{HEADING, ITEM, PARAGRAPH, QUOTE};
        matches!(self.kind, PARAGRAPH | HEADING | ITEM | QUOTE) && self.block.exact
    }
}

/// 畫面位置 → 原文位置。`end`＝這是選取的結尾（落在兩段之間時算前一段）
fn at(source: &str, b: &BlockSrc, off: usize, end: bool) -> Option<usize> {
    let s = b.segs.iter().find(|s| if end { s.shown.start < off && off <= s.shown.end } else { s.shown.start <= off && off < s.shown.end })?;
    let literal = source.get(s.src.clone()).is_some_and(|t| t.len() == s.shown.len());
    Some(match () {
        _ if literal => s.src.start + (off - s.shown.start),
        _ if off == s.shown.start && !end => s.src.start,
        _ if end => s.src.end,
        _ => s.src.start,
    })
}

/// 原文的跳脫（`\*`）：位置前面的反斜線一起帶走
fn with_escape(source: &str, i: usize) -> usize { if i > 0 && source.as_bytes()[i - 1] == b'\\' { i - 1 } else { i } }

/// 同一塊裡的選取對回原文
pub fn within(source: &str, p: &Point, to: usize) -> String {
    let (mut a, mut z) = (p.off, to);
    let whole = || source[p.block.range.clone()].to_string();
    if a == 0 && z >= p.len { return whole(); }
    if let Some(code) = p.code_at(source) {
        return source.get(code + a..code + z).map_or_else(whole, str::to_string);
    }
    if p.kind == crate::preview::CODE { return p.code.get(a..z).map_or_else(whole, str::to_string); }
    if !p.inline() { return whole(); }
    // 連結選到一部分整個帶走；跨出記號邊界的也整組帶走
    loop {
        let grown = p.block.spans.iter().find(|s| {
            let overlap = s.shown.start < z && s.shown.end > a;
            let inside = a >= s.shown.start && z <= s.shown.end;
            let covers = a <= s.shown.start && z >= s.shown.end;
            overlap && !covers && (s.whole || !inside)
        });
        let Some(s) = grown else { break };
        a = a.min(s.shown.start);
        z = z.max(s.shown.end);
    }
    let (Some(mut s), Some(mut e)) = (at(source, p.block, a, false), at(source, p.block, z, true)) else { return whole() };
    s = with_escape(source, s);
    // 整個選到的記號含記號本身
    for span in p.block.spans.iter().filter(|s| a <= s.shown.start && z >= s.shown.end && s.shown.start < s.shown.end) {
        s = s.min(span.src.start);
        e = e.max(span.src.end);
    }
    // 選在記號裡面：把同樣的記號補在兩邊
    let mut around: Vec<&Span> = p.block.spans.iter().filter(|x| x.shown.start <= a && x.shown.end >= z && !(a <= x.shown.start && z >= x.shown.end)).collect();
    around.sort_by_key(|x| x.src.start);
    let (mut head, mut tail) = (String::new(), String::new());
    for span in around {
        let (Some(from), Some(to)) = (at(source, p.block, span.shown.start, false), at(source, p.block, span.shown.end, true)) else { continue };
        // 裡面還有一層記號時，內容要含到那一層的記號外面
        let from = p.block.spans.iter().filter(|x| x.shown.start == span.shown.start && x.src.start > span.src.start).map(|x| x.src.start).fold(from, usize::min);
        let to = p.block.spans.iter().filter(|x| x.shown.end == span.shown.end && x.src.end < span.src.end).map(|x| x.src.end).fold(to, usize::max);
        head.push_str(source.get(span.src.start..from).unwrap_or_default());
        tail.insert_str(0, source.get(to..span.src.end).unwrap_or_default());
    }
    match source.get(s..e) { Some(body) => format!("{head}{body}{tail}"), None => whole() }
}

/// 跨塊選取：開頭那塊從哪裡開始
pub fn start(source: &str, p: &Point) -> usize {
    if p.off == 0 { return p.block.range.start; }
    if let Some(code) = p.code_at(source) { return code + p.off; }
    if !p.inline() { return p.block.range.start; }
    let mut off = p.off;
    while let Some(s) = p.block.spans.iter().find(|s| s.shown.start < off && s.shown.end > off) { off = s.shown.start; }
    let Some(mut i) = at(source, p.block, off, false) else { return if off == 0 { p.block.range.start } else { p.block.range.end } };
    i = with_escape(source, i);
    p.block.spans.iter().filter(|s| s.shown.start == off).fold(i, |i, s| i.min(s.src.start))
}

/// 跨塊選取：結尾那塊到哪裡
pub fn end(source: &str, p: &Point) -> usize {
    if p.off >= p.len { return p.block.range.end; }
    if let Some(code) = p.code_at(source) { return code + p.off; }
    if !p.inline() { return p.block.range.end; }
    let mut off = p.off;
    while let Some(s) = p.block.spans.iter().find(|s| s.shown.start < off && s.shown.end > off) { off = s.shown.end; }
    let Some(i) = at(source, p.block, off, true) else { return if off == 0 { p.block.range.start } else { p.block.range.end } };
    p.block.spans.iter().filter(|s| s.shown.end == off).fold(i, |i, s| i.max(s.src.end))
}
