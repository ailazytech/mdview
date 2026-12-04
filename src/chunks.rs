//! 把長文件切成幾段分批解析：先只做第一屏，其餘等畫出第一個畫面後再補。
//! 只在安全的地方切（空行之後、頂格、不在程式碼區塊裡、不是清單的延續），分段解析的結果和整份一樣。

use std::ops::Range;

/// 第一段大約這麼大（遠超過一屏，解析只要一兩毫秒）
pub const FIRST: usize = 8 * 1024;
/// 之後每段
pub const REST: usize = 48 * 1024;

pub fn split(text: &str, first: usize, rest: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut target = first;
    let mut fence: Option<(u8, usize)> = None;
    let mut blank = false;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start();
        if fence.is_none() && blank && at - start >= target && safe_start(body) {
            out.push(start..at);
            start = at;
            target = rest;
        }
        if let Some((c, n)) = fence_run(trimmed) {
            match fence {
                None => fence = Some((c, n)),
                Some((open, len)) if c == open && n >= len && trimmed[n..].trim().is_empty() => fence = None,
                Some(_) => {}
            }
        }
        blank = trimmed.is_empty();
        at += line.len();
    }
    if start < text.len() || out.is_empty() { out.push(start..text.len()); }
    out
}

/// ``` 或 ~~~ 開頭：（字元, 個數）
fn fence_run(line: &str) -> Option<(u8, usize)> {
    let c = *line.as_bytes().first()?;
    if c != b'`' && c != b'~' { return None; }
    let n = line.bytes().take_while(|&b| b == c).count();
    (n >= 3).then_some((c, n))
}

/// 這一行可以當新一段的開頭
fn safe_start(line: &str) -> bool {
    let Some(first) = line.chars().next() else { return false };
    if first.is_whitespace() || first == '>' { return false; }
    if matches!(first, '-' | '*' | '+') && line[1..].chars().next().is_none_or(char::is_whitespace) { return false; }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    !(digits > 0 && matches!(line.as_bytes().get(digits), Some(b'.' | b')')))
}

/// 整份文件裡的參照式連結定義（`[名字]: 網址`）：每一段都要附上，不然跨段的參照連結會失效
pub fn definitions(text: &str) -> String {
    let mut out = String::new();
    let mut fence = false;
    for line in text.lines() {
        let t = line.trim_start();
        if fence_run(t).is_some() { fence = !fence; continue; }
        if fence || line.len() - t.len() > 3 || !t.starts_with('[') || t.starts_with("[^") { continue; }
        if t.find("]:").is_some_and(|i| i > 1 && !t[i + 2..].trim().is_empty()) { out.push_str(t); out.push('\n'); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(md: &str) -> Vec<(i32, String, String)> {
        crate::preview::blocks_live(md).into_iter().map(|b| (b.kind, b.text.to_string(), b.plain.to_string())).collect()
    }

    #[test]
    fn pieces_parse_like_the_whole() {
        let mut md = String::new();
        for i in 0..40 {
            md.push_str(&format!("## 節 {i}\n\n段落 [參照][r] 第 {i} 段\n\n1. 一\n\n2. 二\n\n   續行\n\n- 甲\n\n```\n\n# 程式碼裡不能切\n\n```\n\n> 引言\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n"));
        }
        md.push_str("[r]: https://example.org/\n");
        let parts = split(&md, 100, 200);
        assert!(parts.len() > 20);
        assert_eq!(parts.iter().map(|r| &md[r.clone()]).collect::<String>(), md);
        let defs = definitions(&md);
        let pieced: Vec<_> = parts.iter().flat_map(|r| kinds(&format!("{}\n\n{defs}", &md[r.clone()]))).collect();
        assert_eq!(pieced, kinds(&md));
    }

    #[test]
    fn short_and_unsplittable() {
        assert_eq!(split("", 10, 10), vec![0..0]);
        assert_eq!(split("甲\n\n乙\n", 1000, 10).len(), 1);
        let list = "- a\n\n".repeat(100);
        assert_eq!(split(&list, 10, 10).len(), 1, "清單中間不切");
    }
}
