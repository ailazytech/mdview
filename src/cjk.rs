//! 中日韓文字旁的粗體、斜體（CJK 友善的強調）。
//!
//! CommonMark 的 flanking 規則：收尾的 `**` 前面是標點、後面直接接字時不算收尾；開頭的 `**` 後面是標點、前面直接接字時不算開頭。
//! 英文沒事（標點後面通常有空格），中文的全形標點後面直接接字，於是 `**作業系統：**Windows`、`中文**「重點」**中文`
//! 都留成字面的 `**`。
//!
//! 做法（要移植到別處時，照著 tests 的案例對）：
//! 1. 照常用 pulldown-cmark 解析。它已經配好的粗體、斜體都不動
//! 2. 找它留下來、還是字面的 `*`：在 Text 事件裡，而且原文就是那幾個字（跳脫的 `\*`、HTML 實體不算）；
//!    pulldown-cmark 常把一段 `*` 拆成好幾個只有一個字的事件，連在一起的算一段。
//!    行內程式碼、連結網址本來就是別的事件，不會碰到；程式碼區塊、自動連結（`<https://…>`）裡的文字跳過
//! 3. 用放寬的 flanking 規則重新判斷能不能開頭、收尾（[`left_flanking`]、[`right_flanking`]）：
//!    - 中日韓的全形標點（`：（）「」，。、！？` 這些）當成一般的字，不算標點
//!    - 開頭的 `*` 後面是半形標點時，前面是中日韓文字也可以開頭；收尾的 `*` 前面是半形標點時，後面是中日韓文字也可以收尾
//! 4. 只在同一個段落（標題、表格格子…）、同一層行內元素裡配對（不跨連結的邊界），照 CommonMark 的配對演算法
//!    （由左到右找收尾、往回找最近的開頭、「3 的倍數」規則）。兩個配兩個是粗體，一個是斜體
//!
//! 只處理 `*` 和 `~`：`_` 常出現在英文識別字（snake_case）裡，放寬後容易誤配。
//! `~`（刪除線，擴充語法）只認一個或兩個、兩邊一樣長；呼叫的人要有開 `Options::ENABLE_STRIKETHROUGH`，沒開的話 `~~` 本來不是記號，這裡也會補成刪除線。
//!
//! 已知的限制：pulldown-cmark 自己配錯的（例：`**甲：**乙**丙：**丁`，第二個 `**` 前後都是中文，被它當成第一個的收尾）不會被改，
//! 這裡只補它留成字面的記號。

use std::ops::Range;

use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};

/// 中日韓的字（漢字、假名、諺文、注音）和全形標點
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF       // 諺文字母
        | 0x2E80..=0x2FFF     // 部首、康熙部首
        | 0x3000..=0x303F     // 中日韓標點（、。「」〈〉…）
        | 0x3040..=0x30FF     // 平假名、片假名
        | 0x3100..=0x31FF     // 注音、諺文相容字母
        | 0x3200..=0x4DBF     // 圈字、相容字、擴充 A
        | 0x4E00..=0x9FFF     // 中日韓統一表意文字
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF     // 諺文音節
        | 0xF900..=0xFAFF     // 相容表意文字
        | 0xFE10..=0xFE1F     // 直排標點
        | 0xFE30..=0xFE4F     // 相容形式（︰﹁﹂…）
        | 0xFF00..=0xFFEF     // 全形英數和標點（：（），！？／…）
        | 0x20000..=0x3FFFF) // 擴充 B 以後
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// 半形（不是中日韓）的標點和符號：照 CommonMark，Unicode 的標點、符號都算
fn is_strict_punct(c: char) -> bool {
    !is_cjk(c) && (c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()))
}

/// 放寬過的 left-flanking（能不能當開頭）。`before`／`after` 是 `*` 前後的字，None 是段落的開頭或結尾（當成空白）
pub fn left_flanking(before: Option<char>, after: Option<char>) -> bool {
    let Some(after) = after else { return false };
    if is_space(after) {
        return false;
    }
    match before {
        None => true,
        Some(b) => !is_strict_punct(after) || is_space(b) || is_strict_punct(b) || is_cjk(b),
    }
}

/// 放寬過的 right-flanking（能不能當收尾）
pub fn right_flanking(before: Option<char>, after: Option<char>) -> bool {
    let Some(before) = before else { return false };
    if is_space(before) {
        return false;
    }
    match after {
        None => true,
        Some(a) => !is_strict_punct(before) || is_space(a) || is_strict_punct(a) || is_cjk(a),
    }
}

/// 一段連續、還沒配對的 `*`（pulldown-cmark 常把它們拆成好幾個只有一個字的文字事件，所以記每個 `*` 在哪裡）
struct Delim {
    /// `*` 或 `~`
    ch: char,
    /// 每個 `*`：（第幾個事件, 第幾個 byte）
    stars: Vec<(usize, usize)>,
    /// 還沒用掉的是 `stars[lo..hi]`：開頭從後面用、收尾從前面用
    lo: usize,
    hi: usize,
    can_open: bool,
    can_close: bool,
    /// （第幾個區塊, 最裡面那層行內元素）：一樣才能配對
    group: (u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Emphasis,
    Strong,
    Strike,
    Highlight,
}

impl Delim {
    fn len(&self) -> usize {
        self.hi - self.lo
    }
}

fn is_inline_tag(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } | Tag::Superscript | Tag::Subscript
    )
}

fn is_inline_end(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image | TagEnd::Superscript | TagEnd::Subscript
    )
}

/// 事件邊上的字（`backwards`：最後一個，否則第一個）。None = 區塊的邊界（當成空白）；換行當成空白；
/// 行內程式碼、連結、HTML 這些當成一般的字
fn edge(events: &[(Event, Range<usize>)], mut i: usize, backwards: bool) -> Option<char> {
    loop {
        match &events.get(i)?.0 {
            Event::Text(t) => {
                let c = if backwards { t.chars().last() } else { t.chars().next() };
                if c.is_some() {
                    return c;
                }
            }
            Event::SoftBreak | Event::HardBreak => return Some(' '),
            Event::Code(_) | Event::InlineHtml(_) | Event::InlineMath(_) | Event::FootnoteReference(_) => return Some('a'),
            Event::Start(tag) if is_inline_tag(tag) => return Some('a'),
            Event::End(tag) if is_inline_end(tag) => return Some('a'),
            _ => return None,
        }
        if backwards {
            i = i.checked_sub(1)?;
        } else {
            i += 1;
        }
    }
}

/// pulldown-cmark 自己配好、但記號旁邊有中日韓字的 `*` 粗體、斜體：先還原成字面的 `*`，讓後面用放寬的規則整批重配。
/// 不這樣的話，`用**「引號」**包，先看**v0.1.26：**結果` 的第二個 `**` 會被 pulldown-cmark 當成第一個的收尾，
/// 放寬規則認得的正確配對（第一組「引號」、第二組 v0.1.26：）就補不出來。
/// 記號兩側（連續的 `*` 的外面）都沒有中日韓字的，放寬規則和 CommonMark 一樣，不動。
fn unpair<'a>(source: &str, events: Vec<(Event<'a>, Range<usize>)>) -> Vec<(Event<'a>, Range<usize>)> {
    let bytes = source.as_bytes();
    let star_run = |from: usize, to: usize| {
        let (mut a, mut b) = (from, to);
        while a > 0 && bytes[a - 1] == b'*' {
            a -= 1;
        }
        while b < bytes.len() && bytes[b] == b'*' {
            b += 1;
        }
        (a, b)
    };
    let touches_cjk = |from: usize, to: usize| {
        let (a, b) = star_run(from, to);
        source[..a].chars().next_back().is_some_and(is_cjk) || source[b..].chars().next().is_some_and(is_cjk)
    };
    // 逐一檢查每一組：開頭和收尾在原文裡真的都是 `*`，而且兩邊任何一側貼著中日韓字
    let mut stack: Vec<Option<usize>> = Vec::new();
    let mut undo: Vec<usize> = Vec::new();
    for (i, (event, range)) in events.iter().enumerate() {
        let n = match event {
            Event::Start(Tag::Strong) => 2,
            Event::Start(Tag::Emphasis) => 1,
            Event::Start(_) => {
                stack.push(None);
                continue;
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis) => {
                if let Some(Some(start)) = stack.pop() {
                    undo.push(start);
                    undo.push(i);
                }
                continue;
            }
            Event::End(_) => {
                stack.pop();
                continue;
            }
            _ => continue,
        };
        let ok = range.end >= range.start + 2 * n
            && range.end <= bytes.len()
            && bytes[range.start..range.start + n].iter().all(|&b| b == b'*')
            && bytes[range.end - n..range.end].iter().all(|&b| b == b'*')
            && (touches_cjk(range.start, range.start + n) || touches_cjk(range.end - n, range.end));
        stack.push(ok.then_some(i));
    }
    if undo.is_empty() {
        return events;
    }
    undo.sort_unstable();
    let mut undo = undo.into_iter().peekable();
    let mut out = Vec::with_capacity(events.len());
    for (i, (event, range)) in events.into_iter().enumerate() {
        if undo.next_if_eq(&i).is_none() {
            out.push((event, range));
            continue;
        }
        let (n, at) = match &event {
            Event::Start(Tag::Strong) => (2, range.start),
            Event::Start(_) => (1, range.start),
            Event::End(TagEnd::Strong) => (2, range.end - 2),
            _ => (1, range.end - 1),
        };
        out.push((Event::Text(CowStr::from("*".repeat(n))), at..at + n));
    }
    out
}

/// pulldown-cmark 的事件（含原文位置，`Parser::into_offset_iter()`）→ 補上中日韓文字旁沒配成的粗體、斜體
pub fn emphasis<'a>(source: &str, events: impl IntoIterator<Item = (Event<'a>, Range<usize>)>) -> Vec<Event<'a>> {
    emphasis_ranges(source, events).into_iter().map(|(e, _)| e).collect()
}

/// 同 [`emphasis`]，保留原文位置。補上的粗體、斜體開頭和收尾，位置是那幾個記號
pub fn emphasis_ranges<'a>(source: &str, events: impl IntoIterator<Item = (Event<'a>, Range<usize>)>) -> Vec<(Event<'a>, Range<usize>)> {
    emphasis_impl(source, events, &mut Vec::new(), pair_all)
}

/// 配對的結果：配到的記號（第一個 `*` 的位置, 開頭還是收尾, 種類），和用掉的 `*`（全部從文字裡拿掉）
type Pairs = (Vec<((usize, usize), bool, Kind)>, Vec<(usize, usize)>);

/// 只有同一組（同一個區塊、同一層行內元素）的記號會配在一起，所以一組一組各自配
fn pair_all(delims: &mut [Delim]) -> Pairs {
    let (mut marks, mut used) = (Vec::new(), Vec::new());
    let mut order: Vec<usize> = (0..delims.len()).collect();
    // 穩定排序：同一組裡維持原文順序
    order.sort_by_key(|&i| delims[i].group);
    let mut start = 0;
    while start < order.len() {
        let group = delims[order[start]].group;
        let end = start + order[start..].iter().take_while(|&&i| delims[i].group == group).count();
        pair_group(delims, &order[start..end], &mut marks, &mut used);
        start = end;
    }
    (marks, used)
}

fn emphasis_impl<'a>(
    source: &str,
    events: impl IntoIterator<Item = (Event<'a>, Range<usize>)>,
    highlight_marks: &mut Vec<(usize, bool)>,
    pair: fn(&mut [Delim]) -> Pairs,
) -> Vec<(Event<'a>, Range<usize>)> {
    let events = unpair(source, events.into_iter().collect());
    let highlight_equals = source.contains("==") && crate::formats::highlight_marker() == Some("==");
    // 原文和文字一樣才算字面的 `*`（HTML 實體、被合併過的文字不算）；跳脫的 `\*` 另外看前面的反斜線
    let literal = |i: usize| matches!(&events[i].0, Event::Text(t) if source.get(events[i].1.clone()) == Some(&**t));
    // 原文這個位置前面有奇數個反斜線：是跳脫過的字（pulldown-cmark 給 `\*` 的位置只有 `*` 那一格）
    let escaped = |at: usize| source.as_bytes()[..at].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1;

    // 1. 找出還是字面的 `*`，連在一起的（可能跨好幾個事件）算一段
    let mut delims: Vec<Delim> = Vec::new();
    let (mut block, mut next_inline) = (0u32, 0u32);
    let mut inline_stack: Vec<u32> = Vec::new();
    let mut in_code = false;
    let mut html_code_depth = 0usize;
    // 每層連結是不是自動連結（`<https://…>`：文字就是網址，裡面的 `*` 不算）
    let mut links: Vec<bool> = Vec::new();
    // 上一個事件是以 `*` 結尾的字面文字：那一段可以接下去
    let mut open_run: Option<usize> = None;
    for (i, (event, _)) in events.iter().enumerate() {
        let continues = open_run.take();
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::End(tag) if !is_inline_end(tag) => html_code_depth = 0,
            Event::InlineHtml(html) if highlight_equals => {
                for tok in crate::formats::tokenize(html) {
                    if let crate::formats::Tok::Tag(tag) = tok {
                        if matches!(tag.name.as_str(), "code" | "pre") {
                            if tag.closing { html_code_depth = html_code_depth.saturating_sub(1); }
                            else if !tag.self_closing { html_code_depth += 1; }
                            block += 1;
                        }
                    }
                }
            }
            Event::Start(Tag::Link { link_type, .. }) => links.push(matches!(link_type, LinkType::Autolink | LinkType::Email)),
            Event::End(TagEnd::Link) => {
                links.pop();
            }
            _ => {}
        }
        match event {
            Event::Start(tag) if is_inline_tag(tag) => {
                next_inline += 1;
                inline_stack.push(next_inline);
            }
            Event::End(tag) if is_inline_end(tag) => {
                inline_stack.pop();
            }
            Event::Start(_) | Event::End(_) | Event::Rule | Event::Html(_) => {
                block += 1;
                inline_stack.clear();
            }
            Event::Text(t) if !in_code && html_code_depth == 0 && !links.contains(&true) && (t.contains('*') || t.contains('~') || (highlight_equals && t.contains('='))) && literal(i) => {
                let group = (block, inline_stack.last().copied().unwrap_or(0));
                let first = t.chars().next().unwrap_or(' ');
                let mut current = continues.filter(|&d| delims[d].ch == first);
                let start = events[i].1.start;
                for (b, c) in t.char_indices() {
                    if !(matches!(c, '*' | '~') || c == '=' && highlight_equals) || escaped(start + b) {
                        current = None;
                        continue;
                    }
                    if current.is_some_and(|d| delims[d].ch != c) {
                        current = None;
                    }
                    let d = *current.get_or_insert_with(|| {
                        delims.push(Delim { ch: c, stars: Vec::new(), lo: 0, hi: 0, can_open: false, can_close: false, group });
                        delims.len() - 1
                    });
                    delims[d].stars.push((i, b));
                    delims[d].hi += 1;
                }
                open_run = current.filter(|_| t.ends_with(['*', '~', '=']));
            }
            _ => {}
        }
    }
    // 前後的字（整段都收完才知道後面接什麼）
    let char_before = |(ev, b): (usize, usize)| match &events[ev].0 {
        Event::Text(t) if b > 0 => t[..b].chars().last(),
        _ => ev.checked_sub(1).and_then(|p| edge(&events, p, true)),
    };
    let char_after = |(ev, b): (usize, usize)| match &events[ev].0 {
        Event::Text(t) if b + 1 < t.len() => t[b + 1..].chars().next(),
        _ => edge(&events, ev + 1, false),
    };
    for d in &mut delims {
        let (before, after) = (char_before(d.stars[0]), char_after(*d.stars.last().expect("至少一個 `*`")));
        // 刪除線（`~`）只有一個或兩個才算記號
        let valid = d.ch == '*' || (d.ch == '~' && d.stars.len() <= 2) || (d.ch == '=' && d.stars.len() == 2);
        d.can_open = valid && if d.ch == '=' { after.is_some_and(|c| !c.is_whitespace() && c != '=') } else { left_flanking(before, after) };
        d.can_close = valid && if d.ch == '=' { before.is_some_and(|c| !c.is_whitespace() && c != '=') } else { right_flanking(before, after) };
    }

    // 2. 配對
    let (mut marks, mut used) = pair(&mut delims);

    for &((event, byte), open, kind) in &marks {
        if kind == Kind::Highlight {
            highlight_marks.push((events[event].1.start + byte, open));
        }
    }
    if marks.is_empty() {
        return events;
    }
    // 3. 拿掉用掉的 `*`，在每組記號第一個 `*` 的位置放上粗體、斜體的開頭或收尾
    used.sort();
    marks.sort();
    let mut out = Vec::with_capacity(events.len() + marks.len() * 2);
    let (mut used, mut marks) = (used.into_iter().peekable(), marks.into_iter().peekable());
    for (i, (event, range)) in events.into_iter().enumerate() {
        if used.peek().is_none_or(|&(ev, _)| ev != i) {
            out.push((event, range));
            continue;
        }
        let Event::Text(t) = event else { unreachable!("記號只會在文字事件裡") };
        let mut pos = 0;
        while let Some((_, b)) = used.next_if(|&(ev, _)| ev == i) {
            if b > pos {
                out.push((Event::Text(CowStr::from(t[pos..b].to_string())), range.start + pos..range.start + b));
            }
            if let Some((_, open, kind)) = marks.next_if(|&(at, _, _)| at == (i, b)) {
                let len = match kind { Kind::Emphasis => 1, Kind::Strike => 1, _ => 2 };
                // 刪除線的記號可能是一個或兩個 `~`
                let len = if kind == Kind::Strike && source.as_bytes().get(range.start + b + 1) == Some(&b'~') { 2 } else { len };
                let at = range.start + b..range.start + b + len;
                out.push((match (kind, open) {
                    (Kind::Strong, true) => Event::Start(Tag::Strong),
                    (Kind::Strong, false) => Event::End(TagEnd::Strong),
                    (Kind::Emphasis, true) => Event::Start(Tag::Emphasis),
                    (Kind::Emphasis, false) => Event::End(TagEnd::Emphasis),
                    (Kind::Strike, true) => Event::Start(Tag::Strikethrough),
                    (Kind::Strike, false) => Event::End(TagEnd::Strikethrough),
                    (Kind::Highlight, true) => Event::InlineHtml(CowStr::from("<mark>")),
                    (Kind::Highlight, false) => Event::InlineHtml(CowStr::from("</mark>")),
                }, at));
            }
            pos = b + 1;
        }
        if pos < t.len() {
            out.push((Event::Text(CowStr::from(t[pos..].to_string())), range.start + pos..range.end));
        }
    }
    out
}

/// 同一組記號（`run` 是它們在 `delims` 的位置，照原文順序）的配對：CommonMark 的演算法，由左到右找收尾，往回找最近、能開頭的。
///
/// 要是線性時間：一段塞滿 `*` 的文字（幾十萬個）不能卡住開檔。
/// - `prev` 是往回找的鏈：用掉的、不能開頭的，走過時從鏈上拿掉；配到之後中間的記號全部作廢，鏈直接接到開頭
/// - `floor`（CommonMark 的 openers_bottom）：同一種收尾（記號、長度、能不能開頭）找不到時記住位置，下次不再往更前面找
fn pair_group(delims: &mut [Delim], run: &[usize], marks: &mut Vec<((usize, usize), bool, Kind)>, used: &mut Vec<(usize, usize)>) {
    let mut prev: Vec<Option<usize>> = (0..run.len()).map(|p| p.checked_sub(1)).collect();
    let mut floor: std::collections::HashMap<(char, usize, bool), usize> = std::collections::HashMap::new();
    let mut p = 0;
    while p < run.len() {
        let c = run[p];
        if !delims[c].can_close || delims[c].len() == 0 {
            p += 1;
            continue;
        }
        let (ch, b, closer_opens) = (delims[c].ch, delims[c].stars.len(), delims[c].can_open);
        // 能不能配只看開頭本身和這幾個值：`*` 的「3 的倍數」規則只看長度除以 3 的餘數
        let key = (ch, if ch == '*' { b % 3 } else { b }, closer_opens);
        let stop = floor.get(&key).copied().unwrap_or(0);
        let (mut at, mut q, mut found) = (p, prev[p], None);
        while let Some(k) = q.filter(|&k| k >= stop) {
            let d = &delims[run[k]];
            if d.len() == 0 || !d.can_open {
                q = prev[k];
                prev[at] = q;
                continue;
            }
            let a = d.stars.len();
            let fits = d.ch == ch
                // 刪除線、螢光：兩邊一樣長才配
                && !(matches!(ch, '~' | '=') && a != b)
                // 「3 的倍數」規則：其中一邊兩用時，長度加起來是 3 的倍數就不配（除非兩邊都是 3 的倍數）
                && !(ch == '*' && (d.can_close || closer_opens) && (a + b) % 3 == 0 && !(a % 3 == 0 && b % 3 == 0));
            if fits {
                found = Some(k);
                break;
            }
            at = k;
            q = prev[k];
        }
        let Some(k) = found else {
            floor.insert(key, p);
            if !closer_opens {
                delims[c].hi = delims[c].lo;
            }
            p += 1;
            continue;
        };
        let o = run[k];
        let n = if matches!(ch, '~' | '=') || (delims[o].len() >= 2 && delims[c].len() >= 2) { delims[c].len().min(2) } else { 1 };
        let kind = match (ch, n) {
            ('~', _) => Kind::Strike,
            ('=', _) => Kind::Highlight,
            (_, 2) => Kind::Strong,
            _ => Kind::Emphasis,
        };
        let opener = &mut delims[o];
        opener.hi -= n;
        let taken = &opener.stars[opener.hi..opener.hi + n];
        marks.push((taken[0], true, kind));
        used.extend_from_slice(taken);
        let closer = &mut delims[c];
        let taken = &closer.stars[closer.lo..closer.lo + n];
        marks.push((taken[0], false, kind));
        used.extend_from_slice(taken);
        closer.lo += n;
        // 中間的記號不能再拿來配
        prev[p] = Some(k);
    }
}

/// 找出成對螢光記號的原文位置，供貼上轉換及純文字索引共用。
pub fn highlight_marks(source: &str) -> Vec<(usize, bool)> {
    use pulldown_cmark::{Options, Parser};
    if !source.contains('=') || crate::formats::highlight_marker() != Some("==") { return Vec::new(); }
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut marks = Vec::new();
    emphasis_impl(source, Parser::new_ext(source, options).into_offset_iter(), &mut marks, pair_all);
    marks.sort_unstable_by_key(|m| m.0);
    marks
}

/// 只替換已配對的記號；原文其他內容（包括程式碼與網址）不變。
pub fn replace_highlight_marks(source: &str, open: &str, close: &str) -> String {
    let marks = highlight_marks(source);
    if marks.is_empty() { return source.to_owned(); }
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for (pos, is_open) in marks {
        out.push_str(&source[at..pos]);
        out.push_str(if is_open { open } else { close });
        at = pos + 2;
    }
    out.push_str(&source[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulldown_cmark::{html, Options, Parser};

    const OPTIONS: Options = Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS);

    fn plain(md: &str) -> String {
        let mut out = String::new();
        html::push_html(&mut out, Parser::new_ext(md, OPTIONS));
        out
    }

    fn cjk(md: &str) -> String {
        let mut out = String::new();
        html::push_html(&mut out, emphasis(md, Parser::new_ext(md, OPTIONS).into_offset_iter()).into_iter());
        out
    }

    /// 實際文章裡會出現的寫法（重點是記號旁邊的字，改句子時不要動）
    #[test]
    fn emphasis_cases_from_real_writing() {
        let cases = [
            // 清單開頭「**名稱：**說明」（收尾前面是全形冒號、後面直接接字）
            ("- **作業系統：**Windows 或 Linux。", "<li><strong>作業系統：</strong>Windows 或 Linux。</li>"),
            ("- **RAM：**至少 8GB", "<li><strong>RAM：</strong>至少 8GB</li>"),
            // 粗體裡有連結，收尾在全形冒號後面
            (
                "- **[範例](https://example.com/x)：**說明文字",
                "<li><strong><a href=\"https://example.com/x\">範例</a>：</strong>說明文字</li>",
            ),
            // 段落開頭、清單裡的「**名稱：**說明」
            ("**適用對象：**跨部門的專案", "<p><strong>適用對象：</strong>跨部門的專案</p>"),
            ("- **搜尋範圍：**標題與內文", "<li><strong>搜尋範圍：</strong>標題與內文</li>"),
            // 清單項目，收尾前是全形冒號
            ("- **桌機：**先用預設值，`optimize=False`；", "<li><strong>桌機：</strong>先用預設值，<code>optimize=False</code>；</li>"),
            ("- **小型專案、一般流程、可接受手動同步：**單一資料夾。", "<li><strong>小型專案、一般流程、可接受手動同步：</strong>單一資料夾。</li>"),
            // 中文夾著全形引號（開頭前面是中文、後面是「）
            (
                "更像是**「給團隊共用的標準作業程序（SOP）範本」**。詳細可以看",
                "<p>更像是<strong>「給團隊共用的標準作業程序（SOP）範本」</strong>。詳細可以看</p>",
            ),
            ("則是**「執行時才產生的流程」**。它是在背景自動跑的", "<p>則是<strong>「執行時才產生的流程」</strong>。它是在背景自動跑的</p>"),
            // 同上，收尾後面接中文或全形冒號
            ("這最適合放在**「定稿前」**的階段。", "<p>這最適合放在<strong>「定稿前」</strong>的階段。</p>"),
            ("這時候，建議**「先整理，再發布」**：", "<p>這時候，建議<strong>「先整理，再發布」</strong>：</p>"),
            // 收尾前面是句號、後面直接接字
            (
                "重點就是：**工作流程：由需求觸發、經人工確認的交付循環。**如果只取一個",
                "<p>重點就是：<strong>工作流程：由需求觸發、經人工確認的交付循環。</strong>如果只取一個</p>",
            ),
            // 整句粗體，收尾在句號後面
            ("需要特別注意：**這份資料僅供內部使用，不得對外提供。**若要對外", "<p>需要特別注意：<strong>這份資料僅供內部使用，不得對外提供。</strong>若要對外</p>"),
            ("**畫面切換之餘，也要適時停頓讓資訊被看清。**因此規範特別要求", "<p><strong>畫面切換之餘，也要適時停頓讓資訊被看清。</strong>因此規範特別要求</p>"),
            // 其他寫法：全形括號、半形符號貼著中文、斜體、粗斜體、表格格子
            ("前面**（括號）**後面", "<p>前面<strong>（括號）</strong>後面</p>"),
            ("用**“引號”**包起來", "<p>用<strong>“引號”</strong>包起來</p>"),
            ("先看**v0.1.26：**結果", "<p>先看<strong>v0.1.26：</strong>結果</p>"),
            ("這是*重點：*後面", "<p>這是<em>重點：</em>後面</p>"),
            ("***注意：***後面", "<p><em><strong>注意：</strong></em>後面</p>"),
            ("| a |\n|---|\n| **模型：**Qwen |", "<td><strong>模型：</strong>Qwen</td>"),
        ];
        for (md, want) in cases {
            let got = cjk(md);
            assert!(got.contains(want), "{md}\n得到 {got}");
            assert!(!got.contains("**"), "{md}\n{got}");
        }
    }

    /// pulldown-cmark 本來就配好的、英文、程式碼、網址、算式、跳脫：輸出和原本一模一樣
    #[test]
    fn leaves_everything_else_alone() {
        for md in [
            "**bold** and *em* and ***both***",
            "2*3*4 and 5 * 6 = 30 and a*b",
            "a * b * c",
            "`**作業系統：**Windows` 是行內程式碼",
            "```\n**作業系統：**Windows\n```",
            "    **縮排的程式碼：**Windows",
            "見 <https://a.com/**/b：**c> 和 [連結](https://a.com/**/x：**y)",
            "\\*\\*作業系統：\\*\\*Windows",
            "**中文[連結**：](https://a.test)後面",
            "第一，**RAM 同時是模型權重的儲存位置。** 未命中",
            "**下載大小、RAM 用量與總磁碟用量，要分開看。**[6][2]",
            "星號（*）一個",
            "- * 清單裡的星號",
            "**未收尾的粗體：後面沒有",
            "snake_case_name 和 __init__ 不動",
        ] {
            assert_eq!(cjk(md), plain(md), "{md}");
        }
    }

    #[test]
    fn flanking_rules() {
        // 收尾：前面是全形標點、後面接英文
        assert!(right_flanking(Some('：'), Some('W')));
        // 開頭：前面是中文、後面是全形引號
        assert!(left_flanking(Some('文'), Some('「')));
        // 開頭：前面是中文、後面是半形標點
        assert!(left_flanking(Some('用'), Some('“')));
        // 空白旁邊照舊不行
        assert!(!left_flanking(Some('a'), Some(' ')));
        assert!(!right_flanking(Some(' '), Some('a')));
        // 英文標點後面接英文字：照 CommonMark 不能收尾
        assert!(!right_flanking(Some('.'), Some('a')));
        assert!(is_cjk('：') && is_cjk('「') && is_cjk('中') && is_cjk('あ') && is_cjk('한') && !is_cjk('“') && !is_cjk('a'));
    }

    /// 刪除線（擴充語法）：貼著中文全形標點也要成立；英文、程式碼、跳脫、不一樣長的不變
    #[test]
    fn strikethrough_next_to_cjk_punctuation() {
        assert_eq!(cjk("~~刪除：~~後面"), "<p><del>刪除：</del>後面</p>\n");
        assert_eq!(cjk("先看~~「舊」~~再看"), "<p>先看<del>「舊」</del>再看</p>\n");
        assert_eq!(cjk("~~整句刪掉。~~再接字"), "<p><del>整句刪掉。</del>再接字</p>\n");
        assert_eq!(cjk("**~~粗刪：~~**後面"), "<p><strong><del>粗刪：</del></strong>後面</p>\n");
        assert_eq!(cjk("| a |\n|---|\n| ~~舊：~~新 |\n"), plain("| a |\n|---|\n| ~~舊：~~新 |\n").replace("~~舊：~~新", "<del>舊：</del>新"));
        for same in ["~~del~~ and ~~ x ~~", "`~~刪除：~~後面`", "\\~\\~刪除：\\~\\~後面", "~~~三個：~~~後面", "~~刪除：~後面", "a ~ b ~ c", "~/work/~"] {
            assert_eq!(cjk(same), plain(same), "{same}");
        }
    }

    /// pulldown-cmark 自己配錯的（記號旁邊有中文）：先還原再重配
    #[test]
    fn mispaired_by_pulldown_is_repaired() {
        assert_eq!(
            cjk("用**「引號」**包，先看**v0.1.26：**結果"),
            "<p>用<strong>「引號」</strong>包，先看<strong>v0.1.26：</strong>結果</p>\n"
        );
        assert_eq!(cjk("**甲：**乙**丙：**丁"), "<p><strong>甲：</strong>乙<strong>丙：</strong>丁</p>\n");
        assert_eq!(cjk("**甲：**乙，**「丙」**丁"), "<p><strong>甲：</strong>乙，<strong>「丙」</strong>丁</p>\n");
        assert_eq!(
            cjk("***注意：***後面，**「引號」**之後"),
            "<p><em><strong>注意：</strong></em>後面，<strong>「引號」</strong>之後</p>\n"
        );
        // 旁邊沒有中文的照舊
        assert_eq!(cjk("a **b** c *d* e"), plain("a **b** c *d* e"));
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;
    use pulldown_cmark::{html, Options, Parser};

    const OPTIONS: Options = Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS);

    fn render(src: &str) -> String {
        let mut out = String::new();
        html::push_html(&mut out, emphasis(src, Parser::new_ext(src, Options::ENABLE_TABLES).into_offset_iter()).into_iter());
        out
    }

    #[test]
    fn paired_highlights_and_literals() {
        for src in ["a == b", "a==b", "dGVzdA==", "== a ==", "`==碼==`", "<code>==碼==</code>", "```\n==碼==\n```", "[連結](https://example.test/==a==)", "==跨\n\n段=="] {
            assert!(highlight_marks(src).is_empty(), "{src}");
        }
        for (src, expected) in [("中文==mixed 中英==後", "中文<mark>mixed 中英</mark>後"), ("x==y==z", "x<mark>y</mark>z"), ("| 算式 |\n|---|\n| a == b |", "a == b")] {
            assert!(render(src).contains(expected), "{src}: {}", render(src));
        }
        assert_eq!(replace_highlight_marks("`==碼==` 和 ==重要==", "<mark>", "</mark>"), "`==碼==` 和 <mark>重要</mark>");
        assert_eq!(replace_highlight_marks("前==跨\n行==後", "", ""), "前跨\n行後");
    }

    /// 改成線性之前的配對（每個收尾往回一個一個看到區塊開頭），留著當對照組
    fn pair_reference(delims: &mut [Delim]) -> Pairs {
        let (mut marks, mut used) = (Vec::new(), Vec::new());
        let mut c = 0;
        while c < delims.len() {
            if !delims[c].can_close || delims[c].len() == 0 {
                c += 1;
                continue;
            }
            let group = delims[c].group;
            let mut found = None;
            for o in (0..c).rev() {
                let d = &delims[o];
                if d.group.0 != group.0 {
                    break;
                }
                if d.group != group || d.len() == 0 || !d.can_open || d.ch != delims[c].ch {
                    continue;
                }
                if matches!(d.ch, '~' | '=') && d.stars.len() != delims[c].stars.len() {
                    continue;
                }
                let (a, b) = (d.stars.len(), delims[c].stars.len());
                if d.ch == '*' && (d.can_close || delims[c].can_open) && (a + b) % 3 == 0 && !(a % 3 == 0 && b % 3 == 0) {
                    continue;
                }
                found = Some(o);
                break;
            }
            let Some(o) = found else {
                if !delims[c].can_open {
                    delims[c].hi = delims[c].lo;
                }
                c += 1;
                continue;
            };
            let n = if matches!(delims[c].ch, '~' | '=') || (delims[o].len() >= 2 && delims[c].len() >= 2) { delims[c].len().min(2) } else { 1 };
            let kind = match (delims[c].ch, n) {
                ('~', _) => Kind::Strike,
                ('=', _) => Kind::Highlight,
                (_, 2) => Kind::Strong,
                _ => Kind::Emphasis,
            };
            let opener = &mut delims[o];
            opener.hi -= n;
            let taken = &opener.stars[opener.hi..opener.hi + n];
            marks.push((taken[0], true, kind));
            used.extend_from_slice(taken);
            let closer = &mut delims[c];
            let taken = &closer.stars[closer.lo..closer.lo + n];
            marks.push((taken[0], false, kind));
            used.extend_from_slice(taken);
            closer.lo += n;
            for d in &mut delims[o + 1..c] {
                if d.group == group {
                    d.hi = d.lo;
                }
            }
        }
        (marks, used)
    }

    fn html_with(md: &str, pair: fn(&mut [Delim]) -> Pairs) -> String {
        let mut out = String::new();
        html::push_html(&mut out, emphasis_impl(md, Parser::new_ext(md, OPTIONS).into_offset_iter(), &mut Vec::new(), pair).into_iter().map(|(e, _)| e));
        out
    }

    /// 隨機拼出來的文字：線性的配對要跟原本的結果一模一樣
    #[test]
    fn linear_pairing_matches_the_reference() {
        const PIECES: &[&str] = &[
            "*", "**", "***", "~", "~~", "==", "a", "中", "：", "「", "」", "，", " ", "\n", "\n\n", "[x](u)", "[", "](v)", "`c`", ".", "\\*", "- ", "> ", "<ins>", "</ins>",
        ];
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = (next() % 40) as usize;
            let md: String = (0..len).map(|_| PIECES[(next() % PIECES.len() as u64) as usize]).collect();
            assert_eq!(html_with(&md, pair_all), html_with(&md, pair_reference), "{md:?}");
        }
    }

    /// 故意塞滿記號的段落：配對要是線性時間，不能卡住開檔
    #[test]
    fn hostile_marks_stay_linear() {
        let n = 100_000;
        let cases = [
            // 全部只能收尾、都配不到
            "a* ".repeat(n),
            // 一層包一層（pulldown-cmark 不配、這裡才配的寫法），每個收尾前面都堆著用過的記號
            format!("{}{}", "中*「".repeat(n), "」*中".repeat(n)),
            // 開頭和收尾是不同的記號
            format!("{}{}", "中*「".repeat(n), "」~中".repeat(n)),
            // 收尾都在連結裡（各自一組）
            format!("{}{}", "中*「".repeat(n), "[」*中](u)".repeat(n / 10)),
        ];
        for md in &cases {
            let start = std::time::Instant::now();
            let events = emphasis(md, Parser::new_ext(md, OPTIONS).into_offset_iter());
            assert!(!events.is_empty());
            assert!(start.elapsed() < std::time::Duration::from_secs(3), "{} 個字花了 {:?}", md.len(), start.elapsed());
        }
        // 一層包一層的那個真的有配起來
        let nested = format!("{}{}", "中*「".repeat(3), "」*中".repeat(3));
        assert_eq!(html_with(&nested, pair_all).matches("<em>").count(), 3);
    }
}
