//! Markdown 預覽：把 Markdown 拆成區塊交給 Slint 畫。
//!
//! Slint 的 StyledText 只處理段落內的樣式（粗體、斜體、刪除線、連結、行內程式碼），
//! 標題、程式碼區塊、清單、引言、表格、圖片在這裡拆開，各自用對應的元件畫。
//! 連結的處理在 app.rs。

use std::path::{Path, PathBuf};

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use slint::{ModelRc, SharedString, StyledText, VecModel};

use crate::{MdCell, MdCol, MdRow, PreviewBlock};

thread_local! {
    /// 刪除線文字的顏色（"#rrggbb"）：前景色往底色淡一些，換紙張時由 `set_strike_color` 更新。
    /// 還沒設定（測試、啟動前）就只畫線、不改字色
    static STRIKE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// 依目前紙張的前景色、底色算出刪除線文字的顏色（前景 62% ＋ 底色 38%，亮、暗色紙都清楚又比內文淡）。
/// 顏色有變回傳 true，呼叫端要重建已經產生的區塊
pub fn set_strike_color(fg: slint::Color, bg: slint::Color) -> bool {
    let mix = |a: u8, b: u8| (a as f32 * 0.62 + b as f32 * 0.38).round() as u8;
    let hex = format!("#{:02x}{:02x}{:02x}", mix(fg.red(), bg.red()), mix(fg.green(), bg.green()), mix(fg.blue(), bg.blue()));
    STRIKE.with(|s| {
        let changed = s.borrow().as_deref() != Some(hex.as_str());
        *s.borrow_mut() = Some(hex);
        changed
    })
}

/// 刪除線的開頭、結尾標記：`<font>` 包在 `~~` 外面（`~~` 緊貼文字，CommonMark 的前後判定才不會因為旁邊是 `>` 而失效）
fn strike_marks() -> (String, &'static str) {
    match STRIKE.with(|s| s.borrow().clone()) {
        Some(hex) => (format!("<font color=\"{hex}\">~~"), "~~</font>"),
        None => ("~~".to_string(), "~~"),
    }
}

/// 空的底線標籤，貼在粗體、斜體記號外側（見 `Event::Start(Tag::Emphasis)`）
const FENCE: &str = "<u></u>";

/// 行內樣式最多疊幾層交給 StyledText：再深的字照樣顯示、不再加樣式。
/// Slint 排版疊在一起的樣式區間是平方時間，一段塞了幾萬層 `*a *a … a* a*` 的文字會讓畫面卡上好幾分鐘；
/// 正常文件不會疊到這麼深，斜體裡的斜體、粗體裡的粗體畫出來也一樣
const MAX_NESTING: usize = 16;

/// 一段（或一格）裡的樣式記號超過這麼多就只顯示字：Slint／parley 排版的時間隨樣式區間數超線性成長
/// （10 萬個 `*a*` 要好幾秒，視窗每次改大小都要重排）；正常文件一段不會有上萬個樣式
const MAX_MARKS: usize = 20_000;

/// 組好的 Markdown 交給 StyledText；記號太多（[`MAX_MARKS`]）或解析失敗時只顯示純文字。
/// 每個樣式至少帶一個 `*`、`~`、`<`、`[` 或 `` ` ``，數這幾個字元就夠估計
fn styled(md: &str, plain: &str) -> StyledText {
    if md.bytes().filter(|b| matches!(b, b'*' | b'~' | b'<' | b'[' | b'`')).count() > MAX_MARKS {
        return StyledText::from_plain_text(plain);
    }
    StyledText::from_markdown(md).unwrap_or_else(|_| StyledText::from_plain_text(plain))
}

pub const PARAGRAPH: i32 = 0;
pub const HEADING: i32 = 1;
pub const CODE: i32 = 2;
pub const ITEM: i32 = 3;
pub const QUOTE: i32 = 4;
pub const RULE: i32 = 5;
pub const IMAGE: i32 = 6;
/// 一整張表格（rows、cols、min_em 有值）
pub const TABLE: i32 = 7;
/// mermaid 圖（image、img_w、img_h 有值，text 是原始碼）
pub const DIAGRAM: i32 = 8;
/// 原文模式的一行（text 是行號，level 是行號位數）
pub const SOURCE: i32 = 9;

#[derive(Default)]
struct Builder {
    blocks: Vec<PreviewBlock>,
    /// 目前段落：重新組回只含行內樣式的 Markdown，和純文字（解析失敗時用）
    md: String,
    plain: String,
    kind: i32,
    level: i32,
    marker: String,
    open: bool,
    /// 清單：每一層目前的編號（None = 無序）
    lists: Vec<Option<u64>>,
    quote_depth: usize,
    /// 段落裡的圖：（說明文字「說明 · 網址」, 網址, 替代文字），段落結束後一張一塊
    images: Vec<(String, String, String)>,
    /// 這份文件在哪：（根目錄, 文件相對於根目錄的路徑），圖片的相對路徑從這裡找檔案；沒有就只顯示說明
    base: Option<(PathBuf, String)>,
    image_alt: Option<String>,
    link_urls: Vec<String>,
    code: Option<String>,
    /// 目前程式碼區塊的語言（mermaid 要畫成圖）
    code_lang: String,
    /// mermaid 怎麼顯示
    diagrams: Diagrams,
    /// 目前這張表格：欄對齊、已收完的列
    table: Option<TableAcc>,
    row: Option<Vec<TCell>>,
    cell: Option<TCell>,
    in_head: bool,
    /// 正在刪除線裡面（行內程式碼不能直接放在裡面，見 `code_md`）
    in_strike: bool,
    /// 開著的行內格式標籤：（標籤名, 要交給 StyledText 的收尾），第二個是 "" ＝退化掉了、收尾不用補
    fmt: Vec<(String, &'static str)>,
    /// 超過 [`MAX_NESTING`] 層、沒放進 `fmt` 的開頭標籤（同名的收尾先抵掉最後一個）
    fmt_overflow: Vec<String>,
    /// 開著的粗體、斜體、刪除線：有沒有交給 StyledText（超過 [`MAX_NESTING`] 層的不交）
    emph: Vec<bool>,
    emph_shown: usize,
    /// `<div align>`：目前段落對齊，0 左、1 中、2 右
    align: i32,
    /// `<script>`、`<style>` 裡面：內容整段丟掉（深一層加一）
    drop_depth: usize,
    /// `<table>` 的 HTML 區塊：整段緩衝到 `</table>` 再一次解析（合併儲存格降級成一般表格）
    html_table: Option<String>,
    /// 複製 Markdown 原文時才給：記每一塊在原文哪裡
    rec: Option<Box<crate::srcmap::Recorder>>,
    /// 測試用：每個段落、格子組出來的 Markdown
    #[cfg(test)]
    seen: Vec<String>,
}

/// 表格的一格：行內樣式組回 Markdown（交給 StyledText 畫），和純文字（量欄寬用）
#[derive(Default, Clone, Debug, PartialEq)]
pub struct TCell {
    pub md: String,
    pub plain: String,
}

#[derive(Default)]
struct TableAcc {
    aligns: Vec<Alignment>,
    rows: Vec<(bool, Vec<TCell>)>,
}

impl Builder {
    /// 粗體、斜體、刪除線的開頭：還沒疊到 [`MAX_NESTING`] 層才交記號
    fn open_emphasis(&mut self, m: &str) {
        let show = self.emph_shown < MAX_NESTING;
        self.emph.push(show);
        if show {
            self.emph_shown += 1;
            self.mark(m);
        }
    }

    /// 對應的收尾：開頭有交才交
    fn close_emphasis(&mut self, m: &str) {
        if self.emph.pop() == Some(true) {
            self.emph_shown -= 1;
            self.mark(m);
        }
    }

    fn begin(&mut self, kind: i32, level: i32, marker: String) {
        self.flush();
        if let Some(r) = self.rec.as_mut() { r.begin(kind != ITEM); }
        self.kind = kind;
        self.level = level;
        self.marker = marker;
        self.open = true;
    }

    fn flush(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        let md = std::mem::take(&mut self.md);
        let plain = std::mem::take(&mut self.plain);
        #[cfg(test)]
        self.seen.push(md.trim().to_string());
        if !plain.trim().is_empty() || self.kind == ITEM {
            // 標題整段加粗（標題用 StyledText 畫，才有斜體、刪除線）
            let md = if self.kind == HEADING { format!("**{}**", md.trim()) } else { md };
            let rich = styled(md.trim(), plain.trim());
            let text = if self.kind == ITEM { std::mem::take(&mut self.marker) } else { plain.trim().to_string() };
            // plain：畫面上看到的字（墊在 StyledText 底下給拖曳選取用）
            if let Some(r) = self.rec.as_mut() { r.finish(Some((&rich.raw_text(), &plain))); }
            self.blocks.push(PreviewBlock { kind: self.kind, text: text.into(), rich, level: self.level, plain: plain.trim().into(), align: self.align, ..Default::default() });
        } else if let Some(r) = self.rec.as_mut() {
            r.finish(None);
        }
        self.flush_images();
    }

    fn push_plain(&mut self, kind: i32, text: String, level: i32) {
        self.record_whole();
        // 程式碼區塊也用 StyledText 畫（框選、搜尋的底色標在上面）
        let rich = if kind == CODE { StyledText::from_plain_text(&text) } else { Default::default() };
        self.blocks.push(PreviewBlock { kind, text: text.into(), level, rich, align: self.align, ..Default::default() });
    }

    /// 接下來放進去的這一塊整個就是目前的元素
    fn record_whole(&mut self) {
        if let Some(r) = self.rec.as_mut() { let range = r.cur.clone(); r.whole(range); }
    }

    /// 行內 HTML：認得的格式變成給 StyledText 的標記（底線 `<u>`、字色 `<font color>`），螢光轉成帶顏色的 mark，
    /// `<div align>` 記段落對齊，`<table>` 整段緩衝起來；其他標籤去掉、文字留下（跟 GitHub 一樣）
    fn html(&mut self, h: &str) {
        use crate::formats as f;
        // <table> 區塊：標籤會拆成好幾個事件，整段收齊再一次解析
        if self.html_table.is_some() || h.to_ascii_lowercase().contains("<table") {
            if let Some(r) = self.rec.as_mut() { let at = r.cur.start; r.html_start.get_or_insert(at); }
            let buf = self.html_table.get_or_insert_with(String::new);
            buf.push_str(h);
            if !buf.to_ascii_lowercase().contains("</table") {
                return;
            }
            let raw = self.html_table.take().unwrap_or_default();
            self.flush_html_table(&raw);
            return;
        }
        for tok in f::tokenize(h) {
            match tok {
                f::Tok::Text(t) => {
                    let t = t.trim();
                    if !t.is_empty() {
                        self.text(t);
                    }
                }
                f::Tok::Comment => {}
                f::Tok::Tag(t) => {
                    if t.name == "br" {
                        self.text(" ");
                        continue;
                    }
                    // <script>、<style> 的收尾：把丟棄層數減回來（classify 對收尾一律回 Close，在這裡先處理）
                    if t.closing && f::drops_content(&t.name) {
                        self.drop_depth = self.drop_depth.saturating_sub(1);
                        continue;
                    }
                    // </div>、</p>：對齊範圍結束，後面回到靠左
                    if t.closing && matches!(t.name.as_str(), "div" | "p") {
                        self.align = 0;
                    }
                    match f::classify(&t) {
                        f::Act::Open("underline" | "highlight" | "color", _) if self.fmt.len() >= MAX_NESTING => {
                            self.fmt_overflow.push(t.name.clone());
                        }
                        f::Act::Open("underline", _) => {
                            self.mark("<u>");
                            self.fmt.push((t.name.clone(), "u"));
                        }
                        f::Act::Open("highlight", v) => {
                            let raw = if v.is_empty() { &f::catalog().highlight_default } else { &v };
                            let c = f::display_color(raw);
                            if c.is_empty() {
                                self.fmt.push((t.name.clone(), ""));
                            } else {
                                self.mark(&format!("<mark color=\"{c}\">"));
                                self.fmt.push((t.name.clone(), "mark"));
                            }
                        },
                        f::Act::Open("color", v) => {
                            let c = f::display_color(&v);
                            if c.is_empty() {
                                self.fmt.push((t.name.clone(), ""));
                            } else {
                                self.mark(&format!("<font color=\"{c}\">"));
                                self.fmt.push((t.name.clone(), "font"));
                            }
                        }
                        f::Act::Open("align", v) => {
                            self.align = match v.as_str() {
                                "center" => 1,
                                "right" => 2,
                                _ => 0,
                            };
                        }
                        f::Act::Close => {
                            if self.fmt_overflow.last() == Some(&t.name) {
                                self.fmt_overflow.pop();
                            } else if let Some(p) = self.fmt.iter().rposition(|(n, _)| *n == t.name) {
                                let (_, emit) = self.fmt.remove(p);
                                if emit == "u" {
                                    self.mark("</u>");
                                } else if emit == "font" {
                                    self.mark("</font>");
                                } else if emit == "mark" {
                                    self.mark("</mark>");
                                }
                            }
                        }
                        f::Act::Open(_, _) | f::Act::Drop => {}
                        f::Act::DropContent => {
                            if t.closing {
                                self.drop_depth = self.drop_depth.saturating_sub(1);
                            } else if !t.self_closing {
                                self.drop_depth += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    /// `<table>…</table>` 的原始 HTML：有 colspan／rowspan 時降級成一般表格——合併格的字放左上那一格，被蓋掉的格子留空
    fn flush_html_table(&mut self, raw: &str) {
        let rows = crate::formats::parse_table(raw);
        if rows.is_empty() {
            return;
        }
        self.flush();
        let ncols = rows.iter().map(|r| r.iter().map(|c| c.colspan).sum::<usize>()).max().unwrap_or(0);
        let extra = rows.iter().flat_map(|r| r.iter().map(move |c| c.rowspan.saturating_sub(1))).max().unwrap_or(0);
        let mut covered = vec![vec![false; ncols]; rows.len() + extra];
        let mut out: Vec<(bool, Vec<TCell>)> = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let head = row.iter().any(|c| c.head);
            let mut cells = vec![TCell::default(); ncols];
            let mut c = 0;
            for cell in row {
                while c < ncols && covered[r][c] {
                    c += 1;
                }
                if c >= ncols {
                    break;
                }
                let raw = crate::cjk::replace_highlight_marks(&cell.raw, "<mark>", "</mark>");
                let has_highlight = crate::formats::tokenize(&raw).iter().any(|tok| {
                    matches!(tok, crate::formats::Tok::Tag(t) if matches!(crate::formats::classify(t), crate::formats::Act::Open("highlight", _)))
                });
                if has_highlight {
                    let mut inline = Builder { cell: Some(TCell::default()), ..Default::default() };
                    for tok in crate::formats::tokenize(&raw) {
                        match tok {
                            crate::formats::Tok::Tag(t) => inline.html(&t.raw),
                            crate::formats::Tok::Text(t) => inline.text(&t),
                            crate::formats::Tok::Comment => {}
                        }
                    }
                    cells[c] = inline.cell.unwrap_or_default();
                } else {
                    let text = crate::formats::strip_tags(&cell.text);
                    cells[c] = TCell { md: text.clone(), plain: text };
                }
                for dr in 0..cell.rowspan {
                    for dc in 0..cell.colspan {
                        covered[r + dr][c + dc] = true;
                    }
                }
                c += cell.colspan;
            }
            out.push((head, cells));
        }
        if out.is_empty() {
            return;
        }
        let mut blk = table_block(&[], out);
        blk.align = self.align;
        if let Some(r) = self.rec.as_mut() { let range = r.html_start.take().unwrap_or(r.cur.start)..r.cur.end; r.whole(range); }
        self.blocks.push(blk);
    }

    /// 段落、清單項目、引言共用：依目前所在位置決定是哪一種
    fn begin_text_block(&mut self) {
        if self.open && self.kind == ITEM && self.md.is_empty() {
            // 寬鬆清單：項目裡面再包一層段落，沿用項目
            return;
        }
        if self.quote_depth > 0 {
            self.begin(QUOTE, 0, String::new());
        } else {
            self.begin(PARAGRAPH, 0, String::new());
        }
    }

    fn text(&mut self, t: &str) {
        // <script>、<style> 裡面的東西不是內文
        if self.drop_depth > 0 {
            return;
        }
        // 直接貼在內文的網址（沒寫成 [文字](網址)）也變成點得到的連結；已經在連結、圖片裡的不動
        if self.link_urls.is_empty() && self.image_alt.is_none() {
            let parts = split_urls(t);
            if parts.iter().any(|(url, _)| *url) {
                for (url, s) in parts {
                    if url {
                        self.mark(&format!("[{}]({})", escape(s), s.replace(')', "%29")));
                        match self.cell.as_mut() {
                            Some(cell) => cell.plain.push_str(s),
                            None => self.plain.push_str(s),
                        }
                    } else {
                        self.text_raw(s);
                    }
                }
                return;
            }
        }
        self.text_raw(t);
    }

    fn text_raw(&mut self, t: &str) {
        if let Some(cell) = self.cell.as_mut() {
            cell.plain.push_str(t);
            cell.md.push_str(&escape(t));
            return;
        }
        if let Some(alt) = self.image_alt.as_mut() {
            alt.push_str(t);
            return;
        }
        if !self.open {
            self.begin_text_block();
        }
        self.plain.push_str(t);
        self.md.push_str(&escape(t));
    }

    fn mark(&mut self, m: &str) {
        if let Some(cell) = self.cell.as_mut() {
            cell.md.push_str(m);
            return;
        }
        if self.image_alt.is_some() {
            return;
        }
        if !self.open {
            self.begin_text_block();
        }
        self.md.push_str(m);
    }
}

/// 把一段文字切成「網址／一般文字」：http(s):// 開頭，到空白或非 ASCII 字（中文、全形標點）為止，結尾的英文標點不算
fn split_urls(t: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some(start) = [rest.find("https://"), rest.find("http://")].into_iter().flatten().min() {
        let tail = &rest[start..];
        let mut end = tail
            .char_indices()
            .find(|&(_, c)| c.is_whitespace() || !c.is_ascii() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
            .map_or(tail.len(), |(i, _)| i);
        // 結尾的標點、沒成對的右括號是句子的，不是網址的
        while let Some(c) = tail[..end].chars().last() {
            let unbalanced = c == ')' && tail[..end].matches('(').count() < tail[..end].matches(')').count();
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ']') || unbalanced {
                end -= 1;
            } else {
                break;
            }
        }
        // 只有 http:// 沒有東西：不是網址
        if tail[..end].trim_start_matches("https://").trim_start_matches("http://").is_empty() {
            out.push((false, &rest[..start + end.max(1)]));
            rest = &rest[start + end.max(1)..];
            continue;
        }
        if start > 0 {
            out.push((false, &rest[..start]));
        }
        out.push((true, &tail[..end]));
        rest = &tail[end..];
    }
    if !rest.is_empty() {
        out.push((false, rest));
    }
    out
}

/// 只跳脫會被當成行內樣式的字元
fn escape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '~' | '<' | '>' | '&') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// [`sync`] 中間要換的列超過這麼多就整份換掉（打字只會動到一兩列）
const BULK_ROWS: usize = 64;

/// 把新的區塊放進畫面上的 model：只改有變的列（前面、後面一樣的不動），長文章打字時只重畫改到的那幾塊。
/// model 還不是我們自己建的 `BlockModel` 時（第一次）回傳 `Some(blocks)`，由呼叫端換成新的 model
pub fn sync(model: &slint::ModelRc<PreviewBlock>, new: Vec<PreviewBlock>) -> Option<Vec<PreviewBlock>> {
    use slint::Model;
    let Some(vec) = model.as_any().downcast_ref::<crate::blocks::BlockModel>() else { return Some(new) };
    let old_len = vec.row_count();
    // 表格的 rows 是 model（只能比位址），改比 text 裡的內容簽章，沒動的表格不會跟著重畫
    let same = |i: usize, j: usize| {
        vec.raw(i).is_some_and(|b| if b.kind == TABLE { b.kind == new[j].kind && b.text == new[j].text } else { b == new[j] })
    };
    let mut prefix = 0;
    while prefix < old_len.min(new.len()) && same(prefix, prefix) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_len.min(new.len()) - prefix && same(old_len - 1 - suffix, new.len() - 1 - suffix) {
        suffix += 1;
    }
    let (old_mid, new_mid) = (old_len - prefix - suffix, new.len() - prefix - suffix);
    // 中間換掉的列很多（切換文章、貼上一大段）：整份換掉，只通知一次。一列一列 insert／remove 每次都要搬動後面的列、通知一次，
    // 從大篇切走時是 O(n²)（100萬字那篇要 1 秒多）
    if old_mid.max(new_mid) > BULK_ROWS {
        vec.set_vec(new);
        return None;
    }
    for k in 0..old_mid.min(new_mid) {
        vec.set_row_data(prefix + k, new[prefix + k].clone());
    }
    // 舊的比較多：多的刪掉；新的比較多：多的插進去
    for _ in new_mid..old_mid {
        vec.remove(prefix + new_mid);
    }
    for k in old_mid..new_mid {
        vec.insert(prefix + k, new[prefix + k].clone());
    }
    None
}

/// mermaid 怎麼顯示
#[derive(Clone, Copy, Default, PartialEq)]
enum Diagrams {
    /// 照原始碼顯示
    #[default]
    Source,
    /// 當場畫成圖
    Now,
    /// 沒畫過的排進背景畫，先顯示原始碼（見 [`crate::diagram::render_later`]）
    Later,
}

/// mermaid 當場畫成圖（截圖、測試用）
pub fn blocks(markdown: &str) -> Vec<PreviewBlock> {
    build(markdown, Diagrams::Now, None).blocks
}

/// 預覽：mermaid 沒畫過的排進背景畫，先顯示原始碼，畫好後預覽會再重建一次（一篇十幾張圖也不會卡住介面）。
/// `note`＝（根目錄, 文件相對於根目錄的路徑）：內文裡的相對圖片路徑從這裡找檔案，圖片也在背景解碼
pub fn blocks_deferred(markdown: &str, note: Option<(&Path, &str)>) -> Vec<PreviewBlock> {
    build(markdown, Diagrams::Later, note).blocks
}

/// 同 [`blocks`]，但 mermaid 只顯示原始碼、不畫圖（測試只比對區塊，不用等圖）
pub fn blocks_live(markdown: &str) -> Vec<PreviewBlock> {
    build(markdown, Diagrams::Source, None).blocks
}

/// 預覽的每一塊在原文的哪裡（順序和 [`blocks_deferred`] 一樣）
pub fn source_map(markdown: &str) -> Vec<crate::srcmap::BlockSrc> {
    let mut b = build_with(markdown, Diagrams::Source, None, Some(Box::default()));
    b.rec.take().map(|r| r.into_map(markdown)).unwrap_or_default()
}

/// 原文模式：一行一塊
pub fn source_blocks(markdown: &str) -> Vec<PreviewBlock> {
    let text = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let lines: Vec<&str> = text.split_terminator('\n').collect();
    let digits = lines.len().max(1).to_string().len().max(2) as i32;
    lines.iter().enumerate().map(|(i, l)| {
        let l = l.strip_suffix('\r').unwrap_or(l);
        let rich = if l.contains('\t') { StyledText::from_plain_text(&l.replace('\t', "    ")) } else { StyledText::from_plain_text(l) };
        PreviewBlock { kind: SOURCE, text: (i + 1).to_string().into(), rich, plain: l.into(), level: digits, ..Default::default() }
    }).collect()
}

fn build(markdown: &str, diagrams: Diagrams, note: Option<(&Path, &str)>) -> Builder {
    build_with(markdown, diagrams, note, None)
}

fn build_with(markdown: &str, diagrams: Diagrams, note: Option<(&Path, &str)>, rec: Option<Box<crate::srcmap::Recorder>>) -> Builder {
    if diagrams != Diagrams::Source {
        crate::diagram::new_pass();
    }
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder { diagrams, rec, base: note.map(|(root, rel)| (root.to_path_buf(), rel.to_string())), ..Default::default() };
    for (event, range) in crate::cjk::emphasis_ranges(markdown, Parser::new_ext(markdown, options).into_offset_iter()) {
        // 記原文位置：目前段落收到幾個字
        let seen = b.rec.as_mut().map(|r| { r.cur = range; (if b.open { b.plain.len() } else { 0 }, event.clone()) });
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                };
                b.begin(HEADING, level, String::new());
            }
            Event::End(TagEnd::Heading(_)) => b.flush(),
            Event::Start(Tag::Paragraph) => b.begin_text_block(),
            Event::End(TagEnd::Paragraph) => {
                if b.kind != ITEM {
                    b.flush();
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                b.flush();
                b.quote_depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                b.flush();
                b.quote_depth = b.quote_depth.saturating_sub(1);
            }
            Event::Start(Tag::List(start)) => {
                b.flush();
                b.lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                b.flush();
                b.lists.pop();
            }
            Event::Start(Tag::Item) => {
                let depth = b.lists.len().max(1) as i32;
                let marker = match b.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    _ => "•".to_string(),
                };
                b.begin(ITEM, depth, marker);
            }
            Event::End(TagEnd::Item) => b.flush(),
            Event::TaskListMarker(done) => {
                b.marker = if done { "☑" } else { "☐" }.to_string();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                b.flush();
                b.code_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                b.code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                let code = b.code.take().unwrap_or_default();
                let code = code.trim_end().to_string();
                if b.diagrams != Diagrams::Source && b.code_lang.trim().eq_ignore_ascii_case("mermaid") {
                    let drawn = match b.diagrams {
                        Diagrams::Later => crate::diagram::render_later(&code),
                        _ => Some(crate::diagram::render(&code)),
                    };
                    match drawn {
                        Some(Ok(d)) => { b.record_whole(); b.blocks.push(PreviewBlock { kind: DIAGRAM, text: code.into(), image: d.image, img_w: d.w, img_h: d.h, ..Default::default() }) }
                        // 畫不出來：照樣顯示原始碼，最後加一行 mermaid 註解說明原因
                        Some(Err(e)) => b.push_plain(CODE, format!("{code}\n\n%% {}", crate::i18n::f(crate::i18n::Key::DiagramFailed, &[&e])), 0),
                        // 背景還在畫：先顯示原始碼
                        None => b.push_plain(CODE, format!("{code}\n\n%% {}", crate::i18n::t(crate::i18n::Key::DiagramDrawing)), 0),
                    }
                } else {
                    b.push_plain(CODE, code, 0);
                }
            }
            Event::Text(t) => {
                if let Some(code) = b.code.as_mut() {
                    code.push_str(&t);
                } else {
                    b.text(&t);
                }
            }
            // 刪除線裡的行內程式碼：Slint 對等寬字的刪除線會畫成一大塊實心方塊、蓋住字，所以只保留刪除線，不換等寬字
            Event::Code(t) if b.in_strike => b.text(&t),
            Event::Code(t) if b.drop_depth == 0 => {
                if let Some(cell) = b.cell.as_mut() {
                    let fence = if t.contains('`') { "`` " } else { "`" };
                    let close = if t.contains('`') { " ``" } else { "`" };
                    cell.md.push_str(&format!("{fence}{t}{close}"));
                    cell.plain.push_str(&t);
                } else {
                    let fence = if t.contains('`') { "`` " } else { "`" };
                    let close = if t.contains('`') { " ``" } else { "`" };
                    b.mark(&format!("{fence}{t}{close}"));
                    b.plain.push_str(&t);
                }
            }
            // 記號外側貼空的 <u></u>：Slint 會再用 CommonMark 解析一次，記號貼著中文全形標點時又會配不起來
            Event::Start(Tag::Emphasis) => b.open_emphasis(&format!("{FENCE}*")),
            Event::End(TagEnd::Emphasis) => b.close_emphasis(&format!("*{FENCE}")),
            Event::Start(Tag::Strong) => b.open_emphasis(&format!("{FENCE}**")),
            Event::End(TagEnd::Strong) => b.close_emphasis(&format!("**{FENCE}")),
            Event::Start(Tag::Strikethrough) => {
                b.in_strike = true;
                b.open_emphasis(&strike_marks().0);
            }
            Event::End(TagEnd::Strikethrough) => {
                b.in_strike = false;
                b.close_emphasis(strike_marks().1);
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                b.link_urls.push(dest_url.to_string());
                b.mark("[");
            }
            Event::End(TagEnd::Link) => {
                let url = b.link_urls.pop().unwrap_or_default();
                b.mark(&format!("]({})", url.replace(')', "%29").replace(' ', "%20")));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                b.image_alt = Some(String::new());
                b.link_urls.push(dest_url.to_string());
            }
            Event::End(TagEnd::Image) => {
                let alt = b.image_alt.take().unwrap_or_default();
                let url = b.link_urls.pop().unwrap_or_default();
                let label = if alt.trim().is_empty() { crate::i18n::t(crate::i18n::Key::Picture).to_string() } else { alt.trim().to_string() };
                b.images.push((format!("{label} · {url}"), url, alt.trim().to_string()));
                if !b.open {
                    if let Some(r) = b.rec.as_mut() { r.last = r.cur.clone(); }
                    b.flush_images();
                }
            }
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text(" "),
            Event::Rule => {
                b.flush();
                b.push_plain(RULE, String::new(), 0);
            }
            Event::Start(Tag::Table(aligns)) => {
                b.flush();
                b.table = Some(TableAcc { aligns, rows: Vec::new() });
            }
            Event::End(TagEnd::Table) => {
                if let Some(t) = b.table.take() {
                    #[cfg(test)]
                    b.seen.extend(t.rows.iter().flat_map(|(_, cells)| cells.iter().map(|c| c.md.clone())));
                    b.record_whole();
                    b.blocks.push(table_block(&t.aligns, t.rows));
                }
            }
            Event::Start(Tag::TableHead) => {
                b.in_head = true;
                b.row = Some(Vec::new());
            }
            Event::Start(Tag::TableRow) => b.row = Some(Vec::new()),
            Event::Start(Tag::TableCell) => b.cell = Some(TCell::default()),
            Event::End(TagEnd::TableCell) => {
                let mut cell = b.cell.take().unwrap_or_default();
                cell.md = cell.md.trim().to_string();
                cell.plain = cell.plain.trim().to_string();
                if let Some(row) = b.row.as_mut() {
                    row.push(cell);
                }
            }
            Event::End(TagEnd::TableHead) | Event::End(TagEnd::TableRow) => {
                let row = b.row.take().unwrap_or_default();
                let head = b.in_head;
                b.in_head = false;
                if let Some(t) = b.table.as_mut() {
                    t.rows.push((head, row));
                }
            }
            // 行內、區塊的 HTML 都交給 `html`：認得的格式畫出來，其餘去標籤留文字
            Event::Html(h) | Event::InlineHtml(h) if b.code.is_none() && !h.trim().is_empty() => b.html(&h),
            _ => {}
        }
        if let (Some((before, event)), true) = (seen, b.open && b.cell.is_none() && b.code.is_none()) {
            if let Some(r) = b.rec.as_mut() { r.event(markdown, &event, before, b.plain.len()); }
        }
    }
    b.flush();
    b
}

// ───────────── 表格 ─────────────

/// 一個字有多寬（單位 em，1 = 一個中文字）。中日韓與全形字算 1，其他拉丁字母、數字用平均字寬，等寬的程式碼多算一點。
pub fn char_em(c: char) -> f32 {
    let u = c as u32;
    let wide = matches!(u,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD);
    if wide {
        1.0
    } else if c == ' ' {
        0.3
    } else if c.is_ascii_uppercase() || c.is_ascii_digit() {
        0.66
    } else if c.is_ascii_lowercase() {
        0.58
    } else if c.is_ascii_punctuation() {
        0.45
    } else {
        0.6
    }
}

/// 一段文字不換行時的寬度（em）
pub fn text_em(s: &str) -> f32 {
    s.chars().map(char_em).sum()
}

/// 最長的「不能斷開」的一段（em）：中日韓每個字都能斷，所以只有連續的拉丁字母、數字、符號（英文單字、網址、程式碼）才算一段
pub fn longest_word_em(s: &str) -> f32 {
    let mut best = 0f32;
    let mut cur = 0f32;
    for c in s.chars() {
        if c.is_whitespace() || char_em(c) >= 1.0 {
            best = best.max(cur);
            cur = 0.0;
        } else {
            cur += char_em(c);
        }
    }
    best.max(cur)
}

/// 每格的最小寬度下限：至少放得下四個中文字，不要被擠成每格一兩個字
const MIN_COL_EM: f32 = 4.0;
/// 內容很長（超過這個寬度）的欄，最小寬度至少給到 COMFY_EM：欄寬被往下壓、或表格橫向捲動時，長句仍有十來個字一行
const LONG_COL_EM: f32 = 20.0;
const COMFY_EM: f32 = 12.0;
/// 英文單字、網址的量測誤差餘裕（字型不同寬度會有出入）
const WORD_SLACK: f32 = 1.1;
/// 表頭要求不換行的寬度上限（表頭很長的欄不強求）
const MAX_HEAD_EM: f32 = 8.0;
/// 最小寬度上限：超長的網址不要讓整欄寬到沒辦法看
const MAX_MIN_EM: f32 = 16.0;
/// 理想寬度上限：一格塞整段文章時，不要要求幾千 px 寬
const MAX_PREF_EM: f32 = 48.0;

/// 每欄的 (最小寬, 理想寬)，單位 em（不含格子左右的內距）。
/// 理想寬＝最長那格不換行的寬度；最小寬＝最長的不可斷詞，但至少四個字（太短的欄就用整欄的寬度）
pub fn col_metrics(rows: &[(bool, Vec<TCell>)], ncols: usize) -> Vec<(f32, f32)> {
    (0..ncols)
        .map(|i| {
            let (mut natural, mut word, mut head) = (0f32, 0f32, 0f32);
            for (is_head, cells) in rows {
                if let Some(c) = cells.get(i) {
                    natural = natural.max(text_em(&c.plain));
                    word = word.max(longest_word_em(&c.plain));
                    if *is_head {
                        // 表頭盡量不換行（粗體比一般字寬一點，多留餘裕）
                        head = head.max((text_em(&c.plain) * 1.08).min(MAX_HEAD_EM));
                    }
                }
            }
            let pref = natural.clamp(1.0, MAX_PREF_EM);
            let comfy = if natural > LONG_COL_EM { COMFY_EM } else { 0.0 };
            let min = (word * WORD_SLACK).max(MIN_COL_EM).max(head).max(comfy).min(MAX_MIN_EM).min(pref);
            (min, pref)
        })
        .collect()
}

fn align_code(a: Option<&Alignment>) -> i32 {
    match a {
        Some(Alignment::Center) => 1,
        Some(Alignment::Right) => 2,
        _ => 0,
    }
}

/// 一張表格 → 一個預覽區塊：rows 是畫面要畫的格子，cols 是欄寬，text 是整張表的內容簽章（`sync` 用來判斷有沒有變）
fn table_block(aligns: &[Alignment], mut rows: Vec<(bool, Vec<TCell>)>) -> PreviewBlock {
    let ncols = rows.iter().map(|(_, c)| c.len()).max().unwrap_or(0).max(aligns.len());
    // 每一列補成一樣多欄（Markdown 允許少寫幾格）
    for (_, cells) in rows.iter_mut() {
        cells.resize(ncols, TCell::default());
    }
    let metrics = col_metrics(&rows, ncols);
    let min_em = metrics.iter().map(|m| m.0).sum();
    let mut sig = String::new();
    for a in 0..ncols {
        sig.push_str(&align_code(aligns.get(a)).to_string());
    }
    let mut out_rows = Vec::with_capacity(rows.len());
    for (head, cells) in &rows {
        sig.push('\u{1}');
        let mut out = Vec::with_capacity(ncols);
        for (i, c) in cells.iter().enumerate() {
            sig.push('\u{2}');
            sig.push_str(&c.md);
            let md = if *head && !c.md.is_empty() { format!("**{}**", c.md) } else { c.md.clone() };
            let rich = styled(&md, &c.plain);
            out.push(MdCell { rich, align: align_code(aligns.get(i)), plain: c.plain.as_str().into() });
        }
        out_rows.push(MdRow { head: *head, cells: ModelRc::from(std::rc::Rc::new(VecModel::from(out))) });
    }
    let cols: Vec<MdCol> = metrics.iter().map(|&(min, pref)| MdCol { min, pref }).collect();
    PreviewBlock {
        kind: TABLE,
        text: SharedString::from(sig),
        level: 0,
        rows: ModelRc::from(std::rc::Rc::new(VecModel::from(out_rows))),
        cols: ModelRc::from(std::rc::Rc::new(VecModel::from(cols))),
        min_em,
        ..Default::default()
    }
}

impl Builder {
    /// 圖片：找得到檔案就載入（背景解碼，見 [`crate::diagram::picture_later`]）；網址、不知道文件位置的只顯示說明
    fn flush_images(&mut self) {
        if self.images.is_empty() { return; }
        // 圖片區塊記所在段落的範圍；記完把目前位置換回來
        let cur = self.rec.as_mut().map(|r| { let cur = r.cur.clone(); r.cur = r.last.clone(); cur });
        for (text, url, alt) in std::mem::take(&mut self.images) {
            let path = self.base.as_ref().and_then(|(root, note)| (!url.contains("://") && !url.starts_with("data:")).then(|| root.join(note).parent().unwrap_or(root).join(&url)));
            match path.as_deref().map(crate::diagram::picture_later) {
                Some(Some(Ok(d))) => {
                    self.record_whole();
                    self.blocks.push(PreviewBlock { kind: IMAGE, text: text.into(), image: d.image, img_w: d.w, img_h: d.h, ..Default::default() });
                }
                Some(Some(Err(e))) => self.push_plain(IMAGE, crate::i18n::f(crate::i18n::Key::ImageNote, &[&text, &e]), 0),
                Some(None) => self.push_plain(IMAGE, crate::i18n::f(crate::i18n::Key::ImageNote, &[&text, &crate::i18n::t(crate::i18n::Key::Loading)]), 0),
                None => self.push_plain(IMAGE, text, 0),
            }
            // 框選複製時放替代文字
            if let Some(b) = self.blocks.last_mut() { b.plain = alt.into(); }
        }
        if let (Some(r), Some(cur)) = (self.rec.as_mut(), cur) { r.cur = cur; }
    }
}

/// 字數（去空白）、行數、閱讀時間（350 字／分，原版行為）
pub fn counts(body: &str) -> (usize, usize, usize) {
    let words = body.chars().filter(|c| !c.is_whitespace()).count();
    let lines = body.lines().filter(|l| !l.trim().is_empty()).count();
    let minutes = if words == 0 { 0 } else { words.div_ceil(350).max(1) };
    (words, lines, minutes)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 幾萬層的巢狀強調、行內 HTML：只交 [`MAX_NESTING`] 層樣式給 StyledText，字一個都不少，也不會卡住
    #[test]
    fn deep_inline_nesting_is_capped() {
        let n = 100_000;
        let emphasis = format!("{}{}", "*a ".repeat(n), "a* ".repeat(n));
        let html = format!("x{}y{}", "<u>".repeat(n), "</u>".repeat(n));
        let unmatched = format!("x{}y{}", "<u>".repeat(n), "</i>".repeat(n));
        for md in [&emphasis, &html, &unmatched] {
            let start = Instant::now();
            let b = build(md, Diagrams::Now, None);
            assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
            let seen = b.seen.join("\n");
            assert!(seen.matches("<u>").count() <= 2 * MAX_NESTING, "{}", seen.matches("<u>").count());
        }
        let b = build(&emphasis, Diagrams::Now, None);
        assert_eq!(b.seen.join("").matches(&format!("{FENCE}*")).count(), MAX_NESTING);
        assert_eq!(b.blocks[0].plain.matches('a').count(), 2 * n);
        // 上限以內照常
        let b = build("*a **b ~~c~~ b** a* <u>u</u>", Diagrams::Now, None);
        assert_eq!(b.seen, vec![format!("{FENCE}*a {FENCE}**b ~~c~~ b**{FENCE} a*{FENCE} <u>u</u>")]);
    }
}
