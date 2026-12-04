use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: Option<bool>,
    pub serif: bool,
    pub font_size: f32,
    pub line_height: f32,
    pub zoom: f32,
    pub window: Option<WindowState>,
    /// 關掉視窗後留在背景
    pub resident: bool,
    /// 登入 Windows 時在背景啟動
    pub autostart: bool,
    /// 介面語言（`zh-TW`、`en`、`ja`、`ko`）；沒選過就跟系統
    pub language: Option<String>,
}
impl Default for Settings {
    fn default() -> Self { Self { dark: None, serif: true, font_size: 15.0, line_height: 1.7, zoom: 1.0, window: None, resident: true, autostart: false, language: None } }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState { pub x: i32, pub y: i32, pub width: f32, pub height: f32, pub maximized: bool }

/// 螢幕或視窗的範圍（實體像素）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }

impl WindowState {
    /// Windows 把最小化的視窗放在 (-32000, -32000)：這種位置不能存、讀到也不能用
    pub fn position_ok(&self) -> bool { self.x > -30000 && self.y > -30000 && self.x < 100_000 && self.y < 100_000 }
    pub fn size_ok(&self) -> bool { (200.0..=20_000.0).contains(&self.width) && (150.0..=20_000.0).contains(&self.height) }

    /// 關閉時要記的視窗狀態。`now`＝目前的位置和大小。
    /// 最小化、藏起來時系統給的位置大小是假的：維持原本記的
    pub fn remember(prev: Option<WindowState>, now: WindowState, minimized: bool, hidden: bool) -> Option<WindowState> {
        let prev = prev.filter(|p| p.position_ok() && p.size_ok());
        if minimized || hidden || !now.position_ok() { return prev; }
        // 放大中：記住放大這件事，位置大小留著還原用的
        if now.maximized { return Some(WindowState { maximized: true, ..prev.unwrap_or(WindowState { x: 80, y: 60, width: 1000.0, height: 720.0, maximized: true }) }); }
        if !now.size_ok() { return prev; }
        Some(now)
    }
}

const TITLE: i32 = 36;

fn overlap(a: Rect, b: Rect) -> (i64, i64) {
    ((a.x.saturating_add(a.w).min(b.x + b.w) - a.x.max(b.x)).max(0) as i64, (a.y.saturating_add(a.h).min(b.y + b.h) - a.y.max(b.y)).max(0) as i64)
}

/// 視窗該不該搬：標題列抓得到就不動（跨兩個螢幕也算）；只露出一點就推回那個螢幕裡；完全看不到就置中在主螢幕。
/// 回傳 None＝不用搬
pub fn place(win: Rect, screens: &[Rect], primary: usize) -> Option<(i32, i32)> {
    let reachable = screens.iter().any(|&s| {
        let (w, _) = overlap(win, s);
        w >= i64::from(100.min(win.w)) && win.y >= s.y - 8 && win.y <= s.y + s.h - TITLE
    });
    if reachable { return None; }
    let best = screens.iter().copied().map(|s| { let (w, h) = overlap(win, s); (w * h, s) }).filter(|(a, _)| *a > 0).max_by_key(|(a, _)| *a);
    let to = match best {
        Some((_, s)) => (win.x.clamp(s.x, s.x + (s.w - win.w).max(0)), win.y.clamp(s.y, s.y + (s.h - win.h).max(0))),
        None => { let s = screens.get(primary).or_else(|| screens.first())?; (s.x + (s.w - win.w).max(0) / 2, s.y + (s.h - win.h).max(0) / 2) }
    };
    (to != (win.x, win.y)).then_some(to)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TabState {
    pub path: PathBuf,
    pub scroll: f32,
    /// 右欄的捲動位置；兩欄的 JSON 模式
    pub scroll_r: f32,
    pub raw: u8,
    pub raw_r: u8,
}
impl Default for TabState { fn default() -> Self { Self { path: PathBuf::new(), scroll: 0.0, scroll_r: 0.0, raw: 0, raw_r: 0 } } }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<TabState>,
    /// 左欄（單欄）的分頁
    pub active: usize,
    /// 左右分割：右欄的分頁、焦點欄、左欄占的比例、兩欄連動
    pub split: bool,
    pub other: usize,
    pub focus: usize,
    pub ratio: f32,
    pub sync: bool,
    /// 這個視窗的位置、大小、是否放大
    pub window: Option<WindowState>,
}
impl Default for Session { fn default() -> Self { Self { tabs: Vec::new(), active: 0, split: false, other: 0, focus: 0, ratio: 0.5, sync: true, window: None } } }

/// `session.json`：最後用過的視窗寫在最外層（跟以前單一視窗的格式一樣，舊版讀得到它），其他視窗放 `more`（越前面越近用過）
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionFile {
    #[serde(flatten)]
    pub first: Session,
    pub more: Vec<Session>,
}

impl SessionFile {
    pub fn new(windows: Vec<Session>) -> Self {
        let mut windows = windows.into_iter();
        Self { first: windows.next().unwrap_or_default(), more: windows.collect() }
    }

    /// 要開的視窗（至少一個，第一個是最後用過的）和找不到的檔案數。沒有分頁可開的視窗不還原
    pub fn restore(self) -> (Vec<Session>, usize) {
        let mut missing = 0;
        let mut all: Vec<Session> = std::iter::once(self.first).chain(self.more).map(|s| { let (s, m) = restore(s); missing += m; s }).collect();
        if all.iter().any(|s| !s.tabs.is_empty()) { all.retain(|s| !s.tabs.is_empty()); } else { all.truncate(1); }
        (all, missing)
    }
}

/// 整個視窗收進一個螢幕裡（重疊最多的那個；完全沒重疊就主螢幕）。比螢幕大的靠左上。沒有螢幕資訊就不動
pub fn clamp_into(win: Rect, screens: &[Rect], primary: usize) -> (i32, i32) {
    let best = screens.iter().copied().map(|s| { let (w, h) = overlap(win, s); (w * h, s) }).filter(|(a, _)| *a > 0).max_by_key(|(a, _)| *a).map(|(_, s)| s);
    let Some(s) = best.or_else(|| screens.get(primary).or_else(|| screens.first()).copied()) else { return (win.x, win.y) };
    (win.x.clamp(s.x, s.x + (s.w - win.w).max(0)), win.y.clamp(s.y, s.y + (s.h - win.h).max(0)))
}

pub use crate::handover::data_dir;
pub fn load<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}
pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let data = serde_json::to_vec_pretty(value)?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, data)?;
    #[cfg(windows)]
    if path.exists() { std::fs::remove_file(path)?; }
    std::fs::rename(temp, path)
}
/// Windows 的 `canonicalize` 會加上 `\\?\`：狀態列、複製的檔案路徑、分頁紀錄都改用一般的寫法（std::fs 遇到長路徑會自己補回去）。
/// 拿掉前綴後指的不是同一個檔案（檔名結尾有點或空白這類只能用 `\\?\` 開的）就保留原樣
pub fn plain_path(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(s) = p.to_str() {
        let plain = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{rest}"))
        } else if let Some(rest) = s.strip_prefix(r"\\?\").filter(|r| r.as_bytes().get(1) == Some(&b':')) {
            PathBuf::from(rest)
        } else {
            return p;
        };
        if std::fs::canonicalize(&plain).is_ok_and(|c| c == p) { return plain; }
    }
    p
}
pub fn restore(mut session: Session) -> (Session, usize) {
    // 以前的版本存的是帶 `\\?\` 的路徑：換成現在開檔用的寫法，同一個檔案才不會開成兩個分頁
    for t in &mut session.tabs { t.path = plain_path(std::mem::take(&mut t.path)); }
    let active_path = session.tabs.get(session.active).map(|t| t.path.clone());
    let other_path = session.tabs.get(session.other).map(|t| t.path.clone());
    let count = session.tabs.len();
    let tabs: Vec<_> = session.tabs.into_iter().filter(|t| t.path.is_file()).collect();
    let active = active_path.and_then(|path| tabs.iter().position(|t| t.path == path)).unwrap_or(0);
    let found = other_path.and_then(|path| tabs.iter().position(|t| t.path == path));
    let missing = count - tabs.len();
    // 右欄的檔案不在了就回到單欄
    (Session { tabs, active, split: session.split && found.is_some(), other: found.unwrap_or(0), ..session }, missing)
}
#[derive(Debug, PartialEq)]
pub enum Link { External(String), Markdown(PathBuf, Option<String>), Anchor(String), Unsupported }
pub fn resolve_link(base: &Path, url: &str) -> Link {
    if let Some(anchor) = url.strip_prefix('#') { return Link::Anchor(decode(anchor)); }
    if ["https:", "http:", "mailto:"].iter().any(|scheme| url.to_ascii_lowercase().starts_with(scheme)) { return Link::External(encode_unsafe(url)); }
    if url.contains(':') { return Link::Unsupported; }
    let (path, anchor) = url.split_once('#').map_or((url, None), |(p, a)| (p, Some(decode(a))));
    let path = PathBuf::from(decode(path));
    if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("md") || x.eq_ignore_ascii_case("markdown") || x.eq_ignore_ascii_case("json")) { return Link::Unsupported; }
    Link::Markdown(base.parent().unwrap_or(Path::new(".")).join(path), anchor)
}
/// `%XX` → 位元組（照位元組看：`%` 後面接中文時不能切在字的中間）
fn decode(s: &str) -> String {
    let hex = |c: Option<&u8>| c.and_then(|&c| char::from(c).to_digit(16));
    let b = s.as_bytes();
    let (mut bytes, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if let (b'%', Some(h), Some(l)) = (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            bytes.push((h * 16 + l) as u8);
            i += 3;
        } else {
            bytes.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
/// 交給系統開的網址：空白、引號、角括號、控制字元這些網址裡本來就不能直接出現的字先編碼（瀏覽器也是這樣編），
/// 交給 rundll32／ShellExecute 時才不會被拆成別的參數
fn encode_unsafe(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        if c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>') {
            for b in c.encode_utf8(&mut [0; 4]).bytes() { out.push_str(&format!("%{b:02X}")); }
        } else {
            out.push(c);
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn links() {
        assert_eq!(resolve_link(Path::new("/book/a.md"), "other%20file.md#title"), Link::Markdown(PathBuf::from("/book/other file.md"), Some("title".into())));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "#hello"), Link::Anchor("hello".into()));
        assert!(matches!(resolve_link(Path::new("/book/a.md"), "https://example.org"), Link::External(_)));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "javascript:bad"), Link::Unsupported);
    }
    /// 畫面上、剪貼簿裡的路徑不帶 `\\?\`
    #[cfg(windows)]
    #[test] fn verbatim_prefix_is_dropped() {
        let dir = std::env::temp_dir().join(format!("mdview-plain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a b.md");
        std::fs::write(&file, "x").unwrap();
        let verbatim = std::fs::canonicalize(&file).unwrap();
        assert!(verbatim.to_str().unwrap().starts_with(r"\\?\"));
        let plain = plain_path(verbatim.clone());
        assert!(!plain.to_str().unwrap().starts_with(r"\\?\"), "{}", plain.display());
        assert_eq!(std::fs::canonicalize(&plain).unwrap(), verbatim);
        // 已經是一般寫法、不存在的：原樣
        assert_eq!(plain_path(plain.clone()), plain);
        assert_eq!(plain_path(PathBuf::from(r"\\?\Z:\nope\x.md")), PathBuf::from(r"\\?\Z:\nope\x.md"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// 故意做壞的連結：不能讓程式當掉，網址也不能被拆成別的參數
    #[test] fn hostile_links() {
        // `%` 後面接中文、不完整的 `%`、不是十六進位的
        assert_eq!(resolve_link(Path::new("/book/a.md"), "#%標題"), Link::Anchor("%標題".into()));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "a%中.md"), Link::Markdown(PathBuf::from("/book/a%中.md"), None));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "#%e4%b8%ad%"), Link::Anchor("中%".into()));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "#%+1%G0"), Link::Anchor("%+1%G0".into()));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "https://example.org/a b\"c<d>\u{7}"), Link::External("https://example.org/a%20b%22c%3Cd%3E%07".into()));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "https://例子.測試/路徑?q=1&r=2"), Link::External("https://例子.測試/路徑?q=1&r=2".into()));
        assert_eq!(resolve_link(Path::new("/book/a.md"), "file:///C:/Windows/System32/calc.exe"), Link::Unsupported);
        assert_eq!(resolve_link(Path::new("/book/a.md"), "calc.exe"), Link::Unsupported);
    }
    #[test] fn minimized_or_hidden_window_is_not_saved() {
        let good = WindowState { x: 200, y: 100, width: 900.0, height: 700.0, maximized: false };
        let minimized = WindowState { x: -32000, y: -32000, width: 160.0, height: 28.0, maximized: false };
        assert_eq!(WindowState::remember(Some(good), minimized, true, false), Some(good));
        // 就算系統沒說它最小化，這種座標也不存
        assert_eq!(WindowState::remember(Some(good), minimized, false, false), Some(good));
        let moved = WindowState { x: 5, y: 6, ..good };
        assert_eq!(WindowState::remember(Some(good), moved, false, true), Some(good));
        assert_eq!(WindowState::remember(Some(good), moved, true, false), Some(good));
        assert_eq!(WindowState::remember(Some(good), moved, false, false), Some(moved));
        assert_eq!(WindowState::remember(Some(good), WindowState { x: 0, y: 0, width: 1920.0, height: 1040.0, maximized: true }, false, false), Some(WindowState { maximized: true, ..good }));
        // 原本記的就是壞的：不留
        assert_eq!(WindowState::remember(Some(minimized), minimized, true, false), None);
    }
    #[test] fn broken_saved_position_is_fixed() {
        let s: Settings = serde_json::from_str(r#"{"window":{"x":-32000,"y":-32000,"width":900.0,"height":700.0,"maximized":false}}"#).unwrap();
        let w = s.window.unwrap();
        assert!(!w.position_ok() && w.size_ok());
        let screens = [Rect { x: 0, y: 0, w: 1920, h: 1080 }, Rect { x: -1280, y: 0, w: 1280, h: 1024 }];
        let at = |x, y| Rect { x, y, w: 900, h: 700 };
        // 完全看不到：置中在主螢幕
        assert_eq!(place(at(-32000, -32000), &screens, 0), Some((510, 190)));
        assert_eq!(place(at(5000, 100), &screens, 0), Some((510, 190)));
        // 正常位置、第二個螢幕、跨兩個螢幕：不動
        assert_eq!(place(at(100, 100), &screens, 0), None);
        assert_eq!(place(at(-1200, 50), &screens, 0), None);
        assert_eq!(place(at(-400, 50), &screens, 0), None);
        // 只露出一角、標題列在螢幕上面：推回來
        assert_eq!(place(at(1900, 1000), &screens, 0), Some((1020, 380)));
        assert_eq!(place(at(100, -400), &screens, 0), Some((100, 0)));
        // 比螢幕大的視窗靠左上
        assert_eq!(place(Rect { x: 9000, y: 9000, w: 3000, h: 2000 }, &screens, 0), Some((0, 0)));
        assert_eq!(place(at(0, 0), &[], 0), None);
    }
    #[test] fn missing_files_and_old_format() {
        let old: Session = serde_json::from_str("{}").unwrap(); assert!(old.tabs.is_empty());
        let session = Session { tabs: vec![TabState { path: "nonexistent.md".into(), scroll: 20.0, ..Default::default() }], split: true, ..Default::default() };
        let (restored, missing) = restore(session); assert_eq!(missing, 1); assert!(restored.tabs.is_empty() && !restored.split);
        // 分割狀態、比例、兩欄各自的分頁和模式存讀
        let here = std::env::current_exe().unwrap();
        let saved = Session { tabs: vec![TabState { path: here.clone(), raw_r: 1, scroll_r: 7.0, ..Default::default() }], split: true, ratio: 0.3, focus: 1, sync: false, ..Default::default() };
        let (back, _) = restore(serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap());
        assert!(back.split && !back.sync && back.focus == 1 && back.ratio == 0.3 && back.tabs[0].raw_r == 1 && back.tabs[0].scroll_r == 7.0);
        assert!(old.sync && old.ratio == 0.5 && !old.split);
    }
    #[test] fn session_with_several_windows() {
        let here = std::env::current_exe().unwrap();
        let tab = |scroll| TabState { path: here.clone(), scroll, ..Default::default() };
        let at = WindowState { x: -900, y: 40, width: 700.0, height: 500.0, maximized: true };
        let saved = SessionFile::new(vec![
            Session { tabs: vec![tab(1.0)], ..Default::default() },
            Session { tabs: vec![tab(2.0)], split: true, ratio: 0.3, window: Some(at), ..Default::default() },
            // 沒有分頁的、檔案都不在了的視窗不還原
            Session::default(),
            Session { tabs: vec![TabState { path: "nonexistent.md".into(), ..Default::default() }], ..Default::default() },
        ]);
        let text = serde_json::to_string(&saved).unwrap();
        // 舊版讀得到最後用過的視窗
        assert_eq!(serde_json::from_str::<Session>(&text).unwrap().tabs[0].scroll, 1.0);
        let (back, missing) = serde_json::from_str::<SessionFile>(&text).unwrap().restore();
        assert_eq!((back.len(), missing), (2, 1));
        assert!(back[1].split && back[1].ratio == 0.3 && back[1].window == Some(at) && back[1].tabs[0].scroll == 2.0);
        // 舊格式（v1.0.0 寫的）：一個視窗，沒有視窗位置
        let old = format!(r#"{{"tabs":[{{"path":{},"scroll":5.0,"scroll_r":0.0,"raw":0,"raw_r":0}}],"active":0,"split":false,"other":0,"focus":0,"ratio":0.4,"sync":false}}"#, serde_json::to_string(&here).unwrap());
        let (one, missing) = serde_json::from_str::<SessionFile>(&old).unwrap().restore();
        assert_eq!((one.len(), missing), (1, 0));
        assert!(one[0].tabs[0].scroll == 5.0 && one[0].ratio == 0.4 && !one[0].sync && one[0].window.is_none());
        let (empty, _) = serde_json::from_str::<SessionFile>("{}").unwrap().restore();
        assert!(empty.len() == 1 && empty[0].tabs.is_empty());
    }
    #[test] fn new_window_stays_on_screen() {
        let screens = [Rect { x: 0, y: 0, w: 1920, h: 1080 }, Rect { x: 1920, y: 0, w: 1280, h: 1024 }];
        let at = |x, y| Rect { x, y, w: 900, h: 700 };
        assert_eq!(clamp_into(at(100, 100), &screens, 0), (100, 100));
        assert_eq!(clamp_into(at(1100, 500), &screens, 0), (1020, 380));
        assert_eq!(clamp_into(at(2600, -20), &screens, 0), (2300, 0));
        assert_eq!(clamp_into(at(9000, 9000), &screens, 1), (2300, 324));
        assert_eq!(clamp_into(at(5, 6), &[], 0), (5, 6));
    }
    #[test] fn settings_roundtrip() { let x = Settings::default(); let y: Settings = serde_json::from_str(&serde_json::to_string(&x).unwrap()).unwrap(); assert_eq!(y.line_height, 1.7); assert_eq!(y.dark, None); }
}
