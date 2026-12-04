//! 擴充格式：底線、螢光、字色、對齊、合併儲存格。規則表單在 `formats/formats.json`（這份是唯一真相），
//! 讀哪幾種寫法、寫出去的固定寫法、看不見時怎麼退化都從那裡載入；網頁／手機要加新格式時改 JSON 就好，不用動程式。
//!
//! 允許的寫法（其餘的 HTML 一律去掉標籤、留下文字，跟 GitHub 一樣）：
//! - `<ins>`、`<u>` → 底線
//! - `<mark>`、`<span style="background-color:…">` → 螢光（預覽降級成一般文字）
//! - `<span style="color:…">`、`<font color="…">` → 字色
//! - `<div align="center|right">`、`<p align="…">` → 段落對齊
//! - `<table>` 裡的 `colspan`、`rowspan` → 合併儲存格（預覽降級成一般表格）
//!
//! 不認得的標籤、不在允許清單的屬性：標籤去掉、文字留下；`<script>`、`<style>` 這類整段丟掉。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use serde::Deserialize;

const JSON: &str = include_str!("../formats/formats.json");

// ── 格式表 ──

/// 一個可以套用的色：存檔用 `save` 的色碼，顯示用各紙張上讀得清楚的版本
#[derive(Debug, Clone, Deserialize)]
pub struct Swatch {
    pub id: String,
    /// 繁體中文名稱（選色介面用）
    pub name: String,
    /// 寫進檔案的色碼 `#rrggbb`
    pub save: String,
    /// 亮紙張上的顯示色
    pub light: String,
    /// 暗紙張上的顯示色
    pub dark: String,
}

/// 一條讀取規則：哪個標籤、要不要帶哪個 style 屬性或 HTML 屬性
#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub attr: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
}

/// 寫出去的固定寫法：`{hex}`、`{value}` 是參數的位置
#[derive(Debug, Clone, Deserialize)]
pub struct Write {
    pub open: String,
    pub close: String,
    #[serde(default)]
    pub param: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Toolbar {
    pub icon: String,
    #[serde(default)]
    pub shortcut: Option<String>,
    pub tip: String,
}

/// 一種格式
#[derive(Debug, Clone, Deserialize)]
pub struct Format {
    pub id: String,
    /// 繁體中文名稱
    pub name: String,
    /// `inline`（行內）／`paragraph`（段落）／`table`（表格）
    pub kind: String,
    #[serde(default)]
    pub write: Option<Write>,
    #[serde(default)]
    pub read: Vec<Rule>,
    #[serde(default)]
    pub paste: Vec<Rule>,
    #[serde(default)]
    pub toolbar: Option<Toolbar>,
    /// 看不見的渲染器上怎麼顯示：`keep`（留標籤）／`plain`（純文字）／`left`（靠左）／`grid`（攤成格子）
    pub degrade: String,
}

/// 整份格式表
#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    pub version: u32,
    #[serde(default)]
    pub highlight_default: String,
    #[serde(default)]
    pub palette: Vec<Swatch>,
    #[serde(default)]
    pub formats: Vec<Format>,
}

impl Catalog {
    pub fn parse(json: &str) -> Result<Catalog, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn find(&self, id: &str) -> Option<&Format> {
        self.formats.iter().find(|f| f.id == id)
    }
}

/// 載入內建的 `formats/formats.json`（程式一開始就定案，之後不會變）
pub fn catalog() -> &'static Catalog {
    static CAT: OnceLock<Catalog> = OnceLock::new();
    CAT.get_or_init(|| Catalog::parse(JSON).expect("formats/formats.json 要解析得了"))
}

/// 螢光的 Markdown 讀取記號，以格式表為準。
pub fn highlight_marker() -> Option<&'static str> {
    catalog().find("highlight")?.read.iter().find_map(|r| r.mark.as_deref())
}

// ── 亮暗主題 ──

static DARK: AtomicBool = AtomicBool::new(false);

/// 現在是暗色主題（換紙張時由 app 設定；回傳有沒有變，變了要重畫預覽）
pub fn set_dark(dark: bool) -> bool {
    DARK.swap(dark, Ordering::Relaxed) != dark
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

// ── HTML 標籤的拆解 ──

/// 拆出來的一段：標籤、純文字、註解
#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Tag(Tag),
    /// 標籤之間的文字（`<table>` 格子裡的字就靠它留下來）
    Text(String),
    /// `<!-- … -->`、`<!doctype …>`、`<?…?>`：整段不算文字
    Comment,
}

/// 一個 `<標籤 …>`
#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    /// 標籤名（小寫）
    pub name: String,
    /// `</…>` 收尾
    pub closing: bool,
    /// `<br/>` 這種自己關掉的
    pub self_closing: bool,
    /// 屬性（名字小寫）
    pub attrs: Vec<(String, String)>,
    /// 在傳入字串裡的 byte 位置
    pub at: usize,
    /// 原文（給存檔檢查列出來用）
    pub raw: String,
}

impl Tag {
    /// 屬性值（不分大小寫找）；沒有回 None
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// `style="color:x; text-align:y"` 拆成 (屬性, 值)，屬性名小寫
    pub fn style_props(&self) -> Vec<(String, String)> {
        self.attr("style")
            .map(|s| {
                s.split(';')
                    .filter_map(|p| {
                        let (k, v) = p.split_once(':')?;
                        Some((k.trim().to_lowercase(), v.trim().trim_matches('"').trim_matches('\'').to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

/// 把一段 HTML 拆成標籤、文字、註解。`<` 後面不是標籤樣子的當成文字。
pub fn tokenize(html: &str) -> Vec<Tok> {
    let b = html.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut text_at) = (0usize, 0usize);
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        // 註解、doctype、處理指令
        if b[i..].starts_with(b"<!--") {
            let end = html[i + 4..].find("-->").map(|e| i + 4 + e + 3).unwrap_or(b.len());
            if text_at < i {
                out.push(Tok::Text(html[text_at..i].to_string()));
            }
            out.push(Tok::Comment);
            i = end;
            text_at = i;
            continue;
        }
        if b[i..].starts_with(b"<!") || b[i..].starts_with(b"<?") {
            let end = html[i..].find('>').map(|e| i + e + 1).unwrap_or(b.len());
            if text_at < i {
                out.push(Tok::Text(html[text_at..i].to_string()));
            }
            out.push(Tok::Comment);
            i = end;
            text_at = i;
            continue;
        }
        let closing = b.get(i + 1) == Some(&b'/');
        let name_at = i + if closing { 2 } else { 1 };
        if name_at >= b.len() || !b[name_at].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let name_end = b[name_at..].iter().position(|&c| !is_name(c)).map(|e| name_at + e).unwrap_or(b.len());
        // 找到這個標籤的 `>`（引號裡的不算）
        let mut end = name_end;
        let (mut q, mut gt) = (0u8, None);
        while end < b.len() {
            match b[end] {
                b'"' | b'\'' if q == 0 => q = b[end],
                c if c == q => q = 0,
                b'>' if q == 0 => {
                    gt = Some(end + 1);
                    break;
                }
                _ => {}
            }
            end += 1;
        }
        let Some(gt) = gt else {
            i += 1;
            continue;
        };
        let raw = &html[i..gt];
        if text_at < i {
            out.push(Tok::Text(html[text_at..i].to_string()));
        }
        // 屬性：name="v"／name='v'／name=v／裸 name
        let inner = raw[name_end - i..].trim_end_matches('>').trim_end().trim_end_matches('/');
        let mut attrs = Vec::new();
        let mut a = 0usize;
        let ab = inner.as_bytes();
        while a < ab.len() {
            while a < ab.len() && !is_name(ab[a]) {
                a += 1;
            }
            let at = a;
            while a < ab.len() && is_name(ab[a]) {
                a += 1;
            }
            if at == a {
                break;
            }
            let name = inner[at..a].to_lowercase();
            while a < ab.len() && ab[a].is_ascii_whitespace() {
                a += 1;
            }
            let value = if a < ab.len() && ab[a] == b'=' {
                a += 1;
                while a < ab.len() && ab[a].is_ascii_whitespace() {
                    a += 1;
                }
                if a < ab.len() && (ab[a] == b'"' || ab[a] == b'\'') {
                    let quote = ab[a];
                    a += 1;
                    let from = a;
                    while a < ab.len() && ab[a] != quote {
                        a += 1;
                    }
                    let v = inner[from..a].to_string();
                    a += 1;
                    v
                } else {
                    let from = a;
                    while a < ab.len() && !ab[a].is_ascii_whitespace() && ab[a] != b'>' {
                        a += 1;
                    }
                    inner[from..a].to_string()
                }
            } else {
                String::new()
            };
            attrs.push((name, value));
        }
        let self_closing = raw.trim_end_matches('>').trim_end().ends_with('/');
        out.push(Tok::Tag(Tag {
            name: html[name_at..name_end].to_lowercase(),
            closing,
            self_closing,
            attrs,
            at: i,
            raw: raw.to_string(),
        }));
        i = gt;
        text_at = i;
    }
    if text_at < b.len() {
        out.push(Tok::Text(html[text_at..].to_string()));
    }
    out
}

// ── 分類 ──

/// 一個開頭標籤怎麼處理
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// 認得：（格式 id, 參數）——色碼或對齊值
    Open(&'static str, String),
    /// 收尾標籤（允許清單內的）
    Close,
    /// 整個標籤或屬性組合不在允許清單：標籤去掉、文字留下
    Drop,
    /// `<script>`、`<style>` 這類：連裡面的內容一起丟掉
    DropContent,
}

/// 整段丟掉的標籤（裡面的程式碼、樣式不該變成內文）
const DROP_CONTENT: &[&str] = &["script", "style", "iframe", "object", "embed", "applet", "textarea", "title", "xmp", "noscript", "template"];

/// 這個標籤名是不是「連內容一起丟掉」的那種（`<script>`、`<style>`…）
pub fn drops_content(name: &str) -> bool {
    DROP_CONTENT.contains(&name)
}

fn span_act(props: &[(String, String)]) -> Act {
    // style 裡只准一種屬性：`color`（字色）或 `background-color`（螢光）；多帶的、別種屬性都不收
    match props {
        [(k, v)] if k == "color" => Act::Open("color", v.clone()),
        [(k, v)] if k == "background-color" => Act::Open("highlight", v.clone()),
        _ => Act::Drop,
    }
}

/// 一個開頭標籤對應哪個格式；收尾標籤一律回 `Close`（允許不允許由 [`allowed`] 判斷）
pub fn classify(tag: &Tag) -> Act {
    if tag.closing {
        return Act::Close;
    }
    match tag.name.as_str() {
        "ins" | "u" => Act::Open("underline", String::new()),
        "mark" => Act::Open("highlight", String::new()),
        "span" => span_act(&tag.style_props()),
        "font" => {
            if tag.attrs.len() == 1 { tag.attr("color").map(|v| Act::Open("color", v.to_string())).unwrap_or(Act::Drop) } else { Act::Drop }
        }
        "div" | "p" => match tag.attr("align") {
            Some(v) if tag.attrs.len() == 1 => {
                let v = v.trim().to_lowercase();
                Act::Open("align", if matches!(v.as_str(), "center" | "right") { v } else { "left".into() })
            }
            _ => Act::Drop,
        },
        n if DROP_CONTENT.contains(&n) => Act::DropContent,
        _ => Act::Drop,
    }
}

/// 收尾標籤的白名單：讀取規則認得的標籤名（`</ins>`、`</span>`…）＋寫法裡收尾的那個
fn close_names() -> &'static std::collections::BTreeSet<String> {
    static NAMES: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut out = std::collections::BTreeSet::new();
        for f in &catalog().formats {
            for r in &f.read {
                if !r.tag.is_empty() { out.insert(r.tag.clone()); }
            }
            for r in &f.paste {
                if !r.tag.is_empty() { out.insert(r.tag.clone()); }
            }
            if let Some(w) = &f.write {
                for t in tokenize(&w.open).into_iter().chain(tokenize(&w.close)) {
                    if let Tok::Tag(t) = t {
                        out.insert(t.name);
                    }
                }
            }
        }
        out.insert("font".into());
        out.insert("u".into());
        out
    })
}

/// 存檔允許清單：這個標籤（含屬性組合）可不可以出現在檔案裡
pub fn allowed(tag: &Tag) -> bool {
    if tag.closing {
        return close_names().contains(&tag.name) || matches!(tag.name.as_str(), "td" | "th" | "tr" | "table" | "thead" | "tbody" | "tfoot");
    }
    match tag.name.as_str() {
        "br" | "thead" | "tbody" | "tfoot" | "tr" => true,
        "table" => tag.attrs.is_empty() || tag.attrs.iter().all(|(n, _)| n == "align" || n == "border"),
        "td" | "th" => tag.attrs.iter().all(|(n, _)| matches!(n.as_str(), "colspan" | "rowspan" | "align")),
        n if DROP_CONTENT.contains(&n) => false,
        _ => !matches!(classify(tag), Act::Drop | Act::DropContent),
    }
}

// ── 顯示色 ──

/// `#rrggbb`（6 碼）或 `#rgb`
fn is_hex(v: &str) -> bool {
    let h = v.strip_prefix('#').unwrap_or("");
    matches!(h.len(), 3 | 6) && h.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 調色盤色碼／顏色名 → 目前主題下該畫的色碼；不在調色盤的 #hex 原樣通過；認不得的回空字串
pub fn display_color(raw: &str) -> String {
    let v = raw.trim().trim_end_matches(';').trim().to_lowercase();
    let cat = catalog();
    if let Some(sw) = cat.palette.iter().find(|s| s.save.eq_ignore_ascii_case(&v) || s.id == v || s.name == raw.trim()) {
        return if is_dark() { sw.dark.clone() } else { sw.light.clone() };
    }
    if is_hex(&v) {
        return v;
    }
    String::new()
}

/// 寫進檔案用的色碼：調色盤 id／色碼正規化；認不得的原樣（寫出去還是合法 #hex 才有意義）
fn save_hex(param: &str) -> String {
    let v = param.trim().trim_end_matches(';').trim().to_lowercase();
    if let Some(sw) = catalog().palette.iter().find(|s| s.id == v || s.save == v) {
        return sw.save.clone();
    }
    v
}

// ── 寫出去 ──

/// 固定寫法的開頭標籤（`param`：字色給色名或色碼、對齊給 center/right；沒有參數的格式傳 ""）
pub fn write_open(id: &str, param: &str) -> String {
    let Some(f) = catalog().find(id) else { return String::new() };
    let Some(w) = &f.write else { return String::new() };
    w.open.replace("{hex}", &save_hex(param)).replace("{value}", param)
}

pub fn write_close(id: &str) -> String {
    catalog().find(id).and_then(|f| f.write.as_ref()).map(|w| w.close.clone()).unwrap_or_default()
}

/// 一段行內 HTML／Markdown 文字 → 固定寫法（不同寫法進來、寫出去完全一樣）。
/// 認得的標籤換成固定寫法，不認得的去掉；收尾對不上的去掉。
pub fn canonical_inline(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut stack: Vec<(String, &'static str)> = Vec::new();
    let converted = crate::cjk::replace_highlight_marks(src, "<mark>", "</mark>");
    for tok in tokenize(&converted) {
        match tok {
            Tok::Text(t) => out.push_str(&t),
            Tok::Comment => {}
            Tok::Tag(t) => match classify(&t) {
                Act::Open(id, param) => {
                    out.push_str(&write_open(id, &param));
                    stack.push((t.name.clone(), id));
                }
                Act::Close => {
                    if let Some(p) = stack.iter().rposition(|(n, _)| *n == t.name) {
                        let (_, id) = stack.remove(p);
                        out.push_str(&write_close(id));
                    }
                }
                _ => {}
            },
        }
    }
    out
}

// ── 去掉標籤（搜尋、摘要、反向連結用） ──

/// 一行文字裡的 HTML 標籤全部去掉，文字留下；`<br>` 變空白。註解整段丟掉。
/// （一行一行用；跨行註解由呼叫端自己記。搜尋、摘要的顯示文字用這個，Markdown 記號的去除另外有。）
pub fn strip_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut code_start = None;
    let mut code_ranges = Vec::new();
    let mut code_depth = 0usize;
    for tok in tokenize(line) {
        match tok {
            Tok::Text(t) => out.push_str(&t),
            Tok::Tag(t) if matches!(t.name.as_str(), "code" | "pre") => {
                if t.closing {
                    code_depth = code_depth.saturating_sub(1);
                    if code_depth == 0 {
                        if let Some(start) = code_start.take() { code_ranges.push(start..out.len()); }
                    }
                } else if !t.self_closing {
                    if code_depth == 0 { code_start = Some(out.len()); }
                    code_depth += 1;
                }
            }
            Tok::Tag(t) if t.name == "br" => out.push(' '),
            _ => {}
        }
    }
    if let Some(start) = code_start { code_ranges.push(start..out.len()); }
    let mut result = String::with_capacity(out.len());
    let mut at = 0;
    for range in code_ranges {
        result.push_str(&crate::cjk::replace_highlight_marks(&out[at..range.start], "", ""));
        result.push_str(&out[range.clone()]);
        at = range.end;
    }
    result.push_str(&crate::cjk::replace_highlight_marks(&out[at..], "", ""));
    result
}

/// 整篇去標籤（全文索引用）：程式碼區塊（```／~~~）照原文——裡面的 `<` 是程式碼；
/// 其他行 HTML 標籤去掉、文字留下，搜「ins」「span」才不會命中只有標籤的文件，
/// `<ins>重</ins>要` 也能被「重要」搜到。
pub fn body_text(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let body = crate::cjk::replace_highlight_marks(body, "", "");
    let mut in_fence = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
        }
        if in_fence {
            out.push_str(line);
        } else {
            out.push_str(&strip_tags(line));
        }
        out.push('\n');
    }
    out
}

// ── 存檔檢查 ──

/// 檔案裡所有不在允許清單的 HTML：（byte 位置, 標籤原文）。存檔前用這個提醒使用者。
pub fn check_html(src: &str) -> Vec<(usize, String)> {
    use pulldown_cmark::{Event, Options, Parser};
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out = Vec::new();
    for (e, range) in Parser::new_ext(src, opts).into_offset_iter() {
        let (Event::Html(h) | Event::InlineHtml(h)) = e else { continue };
        for tok in tokenize(&h) {
            if let Tok::Tag(t) = tok {
                if !allowed(&t) {
                    out.push((range.start + t.at, t.raw));
                }
            }
        }
    }
    out
}

// ── HTML 表格（合併儲存格）──

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HCell {
    pub text: String,
    /// 格子內的行內 HTML 原文，供預覽保留格式。
    pub raw: String,
    /// `<th>` 或在 `<thead>` 裡
    pub head: bool,
    pub colspan: usize,
    pub rowspan: usize,
}

/// 整段 `<table>…</table>` 的 HTML → 列跟格子（含跨欄、跨列的資訊；合不合併由顯示端決定）
pub fn parse_table(html: &str) -> Vec<Vec<HCell>> {
    let (mut rows, mut thead) = (Vec::new(), false);
    let mut row: Option<Vec<HCell>> = None;
    let mut cell: Option<HCell> = None;
    for tok in tokenize(html) {
        match tok {
            Tok::Tag(t) => match (t.name.as_str(), t.closing) {
                ("thead", false) => thead = true,
                ("thead", true) => thead = false,
                ("tr", false) => row = Some(Vec::new()),
                ("tr", true) => {
                    if let Some(r) = row.take() {
                        if !r.is_empty() {
                            rows.push(r);
                        }
                    }
                }
                ("td" | "th", false) => {
                    let span = |name: &str| t.attr(name).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).max(1);
                    cell = Some(HCell { text: String::new(), raw: String::new(), head: t.name == "th" || thead, colspan: span("colspan"), rowspan: span("rowspan") });
                }
                ("td" | "th", true) => {
                    if let (Some(c), Some(r)) = (cell.take(), row.as_mut()) {
                        r.push(c);
                    }
                }
                _ => { if let Some(c) = cell.as_mut() { c.raw.push_str(&t.raw); } }
            },
            Tok::Text(t) => {
                if let Some(c) = cell.as_mut() {
                    c.text.push_str(&t);
                    c.raw.push_str(&t);
                }
            }
            Tok::Comment => {}
        }
    }
    for row in &mut rows {
        for c in row {
            c.text = c.text.split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }
    rows
}

// ── 網頁端清毒白名單（由這份格式表產生）──

/// rehype-sanitize 用的 schema（產生到 target/sanitize-schema.json，網頁渲染拿去用）。
/// 標籤＝Markdown 標準＋formats.json 讀取規則的全部標籤；屬性只放行寫法用到的。
pub fn sanitize_schema() -> serde_json::Value {
    let cat = catalog();
    let mut tags: Vec<&str> = vec![
        "h1", "h2", "h3", "h4", "h5", "h6", "p", "a", "ul", "ol", "li", "blockquote", "pre", "code", "em", "strong", "del", "hr", "br", "img",
        "table", "thead", "tbody", "tfoot", "tr", "td", "th", "input",
    ];
    for f in &cat.formats {
        for r in f.read.iter().chain(&f.paste) {
            if !r.tag.is_empty() && !tags.contains(&r.tag.as_str()) {
                tags.push(Box::leak(r.tag.clone().into_boxed_str()));
            }
        }
        if let Some(w) = &f.write {
            for tok in tokenize(&w.open).into_iter().chain(tokenize(&w.close)) {
                if let Tok::Tag(t) = tok {
                    if !tags.contains(&t.name.as_str()) {
                        tags.push(Box::leak(t.name.into_boxed_str()));
                    }
                }
            }
        }
    }
    serde_json::json!({
        "clobberPrefix": "md-",
        "allowComments": false,
        "allowDoctypes": false,
        "tagNames": tags,
        "attributes": {
            "a": ["href", "title"],
            "img": ["src", "alt", "title"],
            "input": ["type", "checked", "disabled"],
            "span": ["style"],
            "font": ["color"],
            "div": ["align"],
            "p": ["align"],
            "td": ["colspan", "rowspan", "align"],
            "th": ["colspan", "rowspan", "align"],
            "code": ["className"],
            "ol": ["start"]
        },
        "protocols": { "href": ["http", "https", "mailto"], "src": ["http", "https"] },
        "styleAllowlist": { "span": ["color"], "*": ["text-align"] }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_tag_and_text() {
        let toks = tokenize("甲<ins>乙</ins>丙<br>丁<script>x</script>");
        assert!(matches!(&toks[0], Tok::Text(t) if t == "甲"));
        assert!(matches!(&toks[1], Tok::Tag(t) if t.name == "ins" && !t.closing));
        assert!(matches!(&toks[3], Tok::Tag(t) if t.name == "ins" && t.closing));
        assert!(toks.iter().any(|t| matches!(t, Tok::Tag(t) if t.name == "br")));
        assert!(toks.iter().any(|t| matches!(t, Tok::Tag(t) if t.name == "script" && !t.closing)));
    }

    #[test]
    fn tokenize_attrs_and_styles() {
        let toks = tokenize("<span style=\"color:#d93b3b\">x</span>");
        let Tok::Tag(t) = &toks[0] else { panic!() };
        assert_eq!(t.style_props(), vec![("color".into(), "#d93b3b".into())]);
        let toks = tokenize("<td colspan=\"2\" rowspan=3>x</td>");
        let Tok::Tag(t) = &toks[0] else { panic!() };
        assert_eq!(t.attr("colspan"), Some("2"));
        assert_eq!(t.attr("rowspan"), Some("3"));
        // < 不是標籤的當文字
        let toks = tokenize("a < b 和 1<2");
        assert!(toks.iter().all(|t| matches!(t, Tok::Text(_))));
    }

    #[test]
    fn classify_known_tags() {
        let tag = |s: &str| match tokenize(s).remove(0) { Tok::Tag(t) => t, _ => panic!("{s}") };
        assert_eq!(classify(&tag("<ins>")), Act::Open("underline", "".into()));
        assert_eq!(classify(&tag("<u>")), Act::Open("underline", "".into()));
        assert_eq!(classify(&tag("<mark>")), Act::Open("highlight", "".into()));
        assert_eq!(classify(&tag("<span style=\"color:#d93b3b\">")), Act::Open("color", "#d93b3b".into()));
        assert_eq!(classify(&tag("<span style=\"color: red\">")), Act::Open("color", "red".into()));
        assert_eq!(classify(&tag("<span style=\"background-color:yellow\">")), Act::Open("highlight", "yellow".into()));
        assert_eq!(classify(&tag("<font color=\"#1c7ed6\">")), Act::Open("color", "#1c7ed6".into()));
        assert_eq!(classify(&tag("<div align=\"center\">")), Act::Open("align", "center".into()));
        assert_eq!(classify(&tag("<p align='right'>")), Act::Open("align", "right".into()));
        // 不在白名單的：多帶 style、別的標籤
        assert_eq!(classify(&tag("<span style=\"font-size:9pt\">")), Act::Drop);
        assert_eq!(classify(&tag("<span style=\"color:red; font-weight:bold\">")), Act::Drop);
        assert_eq!(classify(&tag("<div>")), Act::Drop);
        assert_eq!(classify(&tag("<blink>")), Act::Drop);
        assert_eq!(classify(&tag("<script>")), Act::DropContent);
        assert_eq!(classify(&tag("</ins>")), Act::Close);
    }

    #[test]
    fn canonical_forms_of_the_same_thing() {
        // 不同寫法進來，寫出去完全一樣
        assert_eq!(canonical_inline("底<u>線</u>"), canonical_inline("底<ins>線</ins>"));
        assert_eq!(canonical_inline("底<u>線</u>"), "底<ins>線</ins>");
        assert_eq!(canonical_inline("<font color=\"#d93b3b\">紅</font>"), canonical_inline("<span style=\"color:#d93b3b\">紅</span>"));
        assert_eq!(canonical_inline("<span style=\"color:#d93b3b\">紅</span>"), "<span style=\"color:#d93b3b\">紅</span>");
        assert_eq!(canonical_inline("色<span style=\"color:red\">紅</span>"), "色<span style=\"color:#d93b3b\">紅</span>");
        assert_eq!(canonical_inline("<mark>亮</mark>"), "<mark>亮</mark>");
        // 對不齊的收尾、不認得的標籤：去掉
        assert_eq!(canonical_inline("a<blink>b</blink>"), "ab");
        assert_eq!(canonical_inline("</ins>孤單的收尾"), "孤單的收尾");
    }

    #[test]
    fn display_and_save_colors() {
        set_dark(false);
        assert_eq!(display_color("#d93b3b"), "#c92a2a");
        assert_eq!(display_color("red"), "#c92a2a");
        set_dark(true);
        assert_eq!(display_color("#d93b3b"), "#ff8787");
        set_dark(false);
        // 不在調色盤的 #hex 原樣
        assert_eq!(display_color("#123abc"), "#123abc");
        assert_eq!(display_color("purple-ish"), "");
        assert_eq!(save_hex("red"), "#d93b3b");
        assert_eq!(save_hex("#D93B3B"), "#d93b3b");
    }

    #[test]
    fn check_html_lists_only_disallowed() {
        let src = "正常<ins>底線</ins>和<mark>光</mark>\n\n<script>alert(1)</script>\n\n<img src=\"x\">\n\n<span style=\"color:#d93b3b\">紅</span><span style=\"font-size:9px\">壞</span>";
        let bad = check_html(src);
        let raws: Vec<&str> = bad.iter().map(|(_, r)| r.as_str()).collect();
        assert!(raws.iter().any(|r| r.starts_with("<script")), "{raws:?}");
        assert!(raws.iter().any(|r| r.starts_with("<img")), "{raws:?}");
        assert!(raws.iter().any(|r| r.contains("font-size")), "{raws:?}");
        assert!(!raws.iter().any(|r| r.contains("ins") || r.contains("mark")), "{raws:?}");
        assert!(bad.iter().all(|(at, raw)| src[*at..].starts_with(raw.as_str())), "位置要對得上原文");
    }

    #[test]
    fn strip_tags_keeps_text() {
        assert_eq!(strip_tags("搜尋<ins>重要</ins>的<mark>字</mark>"), "搜尋重要的字");
        assert_eq!(strip_tags("a<!-- 看不見 -->b<br>c"), "ab c");
        assert_eq!(strip_tags("<tr><td>==表格==</td></tr>"), "表格");
        assert_eq!(strip_tags("`==程式碼==`"), "`==程式碼==`");
        assert_eq!(strip_tags("<code>==程式碼==</code> ==標記=="), "==程式碼== 標記");
    }

    #[test]
    fn html_table_with_spans() {
        let rows = parse_table("<table><thead><tr><th colspan=\"2\">合併的頭</th></tr></thead><tbody><tr><td rowspan=\"2\">左</td><td>右上</td></tr><tr><td>右下</td></tr></tbody></table>");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][0].colspan, 2);
        assert!(rows[0][0].head);
        assert_eq!(rows[1][0].rowspan, 2);
        assert_eq!(rows[2].len(), 1);
    }
}
