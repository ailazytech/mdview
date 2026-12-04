//! 字數：照 Word 的算法。中日韓的字（漢字、假名、諺文）一個算一個；連續的拉丁字母、數字算一個詞；
//! 標點、空白、Markdown 記號、連結網址不算。算的是畫面上看得到的文字（程式碼區塊算，流程圖、圖片不算）。
//! 自己用 pulldown-cmark 走一遍原文，不碰介面的型別，大檔放背景執行緒。

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub words: usize,
    /// 字元數（含空白、不含換行）
    pub chars: usize,
    /// 字元數（不含空白）
    pub chars_no_space: usize,
    pub paragraphs: usize,
}

/// 一個字算一個的文字
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF           // 諺文字母
        | 0x3005..=0x3007         // 々〆〇
        | 0x3041..=0x3096 | 0x309D..=0x309F   // 平假名
        | 0x30A1..=0x30FA | 0x30FC..=0x30FF   // 片假名（不含中點）
        | 0x3105..=0x312F | 0x31A0..=0x31BF   // 注音
        | 0x3131..=0x318E         // 諺文相容字母
        | 0x31F0..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF         // 諺文音節
        | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9D         // 半形片假名
        | 0x20000..=0x3FFFF)
}

/// 詞中間可以出現、不會把詞切開的符號：don't、e-mail、3.14、1,234、snake_case
fn joins(c: char) -> bool { matches!(c, '\'' | '’' | '-' | '.' | ',' | '_') }

/// 組合附加符號（越南文、分解形式的重音）跟著前面的字母
fn is_mark(c: char) -> bool { matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x3099..=0x309A | 0xFF9E..=0xFF9F) }

impl Stats {
    /// 加一段畫面上連續的文字（一個段落、標題、清單項目、表格格子、程式碼的一行）
    pub fn add(&mut self, text: &str) {
        if text.trim().is_empty() { return; }
        self.paragraphs += 1;
        let mut in_word = false;
        let mut chars = text.trim().chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\n' || c == '\r' { in_word = false; continue; }
            if is_mark(c) { continue; }
            self.chars += 1;
            if !c.is_whitespace() { self.chars_no_space += 1; }
            if is_cjk(c) {
                self.words += 1;
                in_word = false;
            } else if c.is_alphanumeric() {
                if !in_word { self.words += 1; }
                in_word = true;
            } else if !(in_word && joins(c) && chars.peek().is_some_and(|n| n.is_alphanumeric() && !is_cjk(*n))) {
                in_word = false;
            }
        }
    }
}

pub fn markdown(source: &str) -> Stats {
    // ==螢光== 的記號畫面上沒有
    let source = crate::cjk::replace_highlight_marks(source, "", "");
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut stats = Stats::default();
    let mut run = String::new();
    let (mut image, mut diagram, mut code, mut drop) = (0usize, false, false, 0usize);
    for event in crate::cjk::emphasis(&source, Parser::new_ext(&source, options).into_offset_iter()) {
        match event {
            Event::Start(Tag::Image { .. }) => image += 1,
            Event::End(TagEnd::Image) => image = image.saturating_sub(1),
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut stats, &mut run);
                code = true;
                diagram = matches!(&kind, CodeBlockKind::Fenced(lang) if lang.trim().eq_ignore_ascii_case("mermaid"));
            }
            Event::End(TagEnd::CodeBlock) => {
                for line in run.lines() { stats.add(line); }
                run.clear();
                (code, diagram) = (false, false);
            }
            Event::Text(t) | Event::Code(t) => if image == 0 && !diagram && drop == 0 { run.push_str(&t); }
            Event::SoftBreak | Event::HardBreak => run.push(' '),
            Event::Html(h) | Event::InlineHtml(h) => if !code { html(&h, &mut stats, &mut run, &mut drop); }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::List(_) | Tag::BlockQuote(_) | Tag::Table(_) | Tag::TableCell)
            | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::BlockQuote(_) | TagEnd::TableCell | TagEnd::HtmlBlock)
            | Event::Rule => flush(&mut stats, &mut run),
            _ => {}
        }
    }
    flush(&mut stats, &mut run);
    stats
}

fn flush(stats: &mut Stats, run: &mut String) {
    stats.add(run);
    run.clear();
}

/// HTML：標籤本身看不到；`<script>`、`<style>` 的內容整段不算
fn html(h: &str, stats: &mut Stats, run: &mut String, drop: &mut usize) {
    use crate::formats::Tok;
    for tok in crate::formats::tokenize(h) {
        match tok {
            Tok::Text(t) => if *drop == 0 { run.push_str(&t); }
            Tok::Comment => {}
            Tok::Tag(t) => {
                if crate::formats::drops_content(&t.name) {
                    if t.closing { *drop = drop.saturating_sub(1); } else if !t.self_closing { *drop += 1; }
                } else if t.name == "br" {
                    run.push(' ');
                } else if matches!(t.name.as_str(), "p" | "div" | "tr" | "td" | "th" | "li" | "table") {
                    flush(stats, run);
                }
            }
        }
    }
}

/// 千分位：1234567 → 1,234,567
pub fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) { out.push(','); }
        out.push(c);
    }
    out
}

/// 檔案大小（1 KB＝1024，和檔案總管一樣）
pub fn size(bytes: u64) -> String {
    if bytes < 1024 { return format!("{bytes} B"); }
    let mut v = bytes as f64 / 1024.0;
    for unit in ["KB", "MB"] {
        if v < 1023.95 { return format!("{v:.1} {unit}"); }
        v /= 1024.0;
    }
    format!("{v:.1} GB")
}

/// 選取的字有幾個字
pub fn selection(text: &str) -> usize {
    let mut stats = Stats::default();
    for line in text.lines() { stats.add(line); }
    stats.words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> usize { markdown(s).words }

    #[test] fn chinese() { assert_eq!(markdown("今天天氣很好。\n"), Stats { words: 6, chars: 7, chars_no_space: 7, paragraphs: 1 }); }
    #[test] fn english() {
        assert_eq!(markdown("Don't stop — it's 3.14 e-mail, really.").words, 6);
        assert_eq!(markdown("two  words"), Stats { words: 2, chars: 10, chars_no_space: 8, paragraphs: 1 });
        assert_eq!(words("end.Start a,b, c"), 3, "夾在字母中間的點、逗號不切詞");
    }
    #[test] fn mixed() { assert_eq!(words("用 Rust 寫 mdview，版本 2.0！"), 7); }
    #[test] fn japanese() {
        assert_eq!(words("これはテストです。"), 8);
        assert_eq!(words("コーヒー・ケーキ"), 7, "中點不算字、長音算");
    }
    #[test] fn korean() {
        assert_eq!(words("안녕하세요 세계"), 7);
        assert_eq!(words("파일 3개"), 4);
    }
    #[test] fn table() {
        assert_eq!(markdown("| 名稱 | count |\n|---|---:|\n| 甲 | 12 |\n"), Stats { words: 5, chars: 10, chars_no_space: 10, paragraphs: 4 });
    }
    #[test] fn code_block() {
        assert_eq!(words("```rust\nlet x = 1;\n// 註解\n```\n"), 5);
        assert_eq!(words("行內 `a_b + c` 碼"), 5);
        assert_eq!(words("```mermaid\nflowchart LR\n  A --> B\n```\n"), 0, "畫成圖的不算");
    }
    #[test] fn link_and_markup() {
        assert_eq!(words("看[這份文件](https://example.org/a/very/long/path)。"), 5);
        assert_eq!(words("![圖的說明](a.png)"), 0);
        assert_eq!(words("# 標題\n\n- [x] **粗** ~~刪~~ ==亮== *em*\n> 引\n\n---\n"), 7);
        assert_eq!(words("甲<ins>乙</ins><!-- 註 --><script>不算</script>\n\n<table><tr><td>丙</td></tr></table>\n"), 3);
    }
    #[test] fn empty() {
        assert_eq!(markdown(""), Stats::default());
        assert_eq!(markdown("\n\n---\n"), Stats::default());
    }
    #[test] fn formatting() {
        assert_eq!((group(0), group(999), group(1000), group(1234567)), ("0".into(), "999".into(), "1,000".into(), "1,234,567".into()));
        assert_eq!((size(12), size(1536), size(1_258_291), size(3 << 30)), ("12 B".into(), "1.5 KB".into(), "1.2 MB".into(), "3.0 GB".into()));
        assert_eq!(selection("選取 two words\n第二行"), 7);
    }
}
