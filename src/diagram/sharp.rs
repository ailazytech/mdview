//! 流程圖照「實際顯示的像素」重畫。
//!
//! 為什麼要重畫：Slint 的軟體繪圖縮放點陣圖用最近點取樣（`vendor/i-slint-renderer-software/draw_functions.rs` 的 `draw_texture_line`，
//! 只取 `pos.truncate()` 那一個像素，不做平均）。原本流程圖畫成固定 2 倍的圖，預覽縮小到欄寬、Windows 顯示比例 125%／150%、
//! 大圖檢視放大到 200% 以上，圖跟螢幕像素都不是 1:1，細的中文筆畫就被跳過或重複取樣（斷掉、發灰、粗細不一）。
//!
//! 作法：留著解析好的 `usvg::Tree`（向量資料，不是點陣圖），畫面需要多大就用 resvg 直接畫那個大小，點陣圖跟螢幕像素 1:1。
//! - 整張圖（預覽、大圖檢視）：大小＝Image 實際顯示的寬高（邏輯像素）× 視窗的顯示比例，四捨五入成整數像素。
//!   大小改變（拖欄寬、縮放）時先用手上最接近的圖頂著，停下來 [`DEBOUNCE`] 之後才在背景畫新的（連續拖曳只畫最後一次）。
//! - 放大到整張超過 [`FULL_MAX_PIXELS`]（大圖檢視 300%～400% 的寬圖）：只畫看得到的那一塊（上下左右各多留 1/4，對齊 [`GRID`] 像素），
//!   平移到這塊的邊緣之外才補畫。
//! - 重畫的圖放在快取該圖的項目底下（每張最多 [`MAX_FULLS`] 個大小＋一塊可見區），跟原本的圖共用 `CACHE_PIXELS` 的上限；超過先丟最久沒用的重畫圖。
//!
//! 沒有背景執行緒的環境（`--render` 截圖、測試）當場畫，結果是確定的。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use resvg::{tiny_skia, usvg};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use super::{key_of, send, Cache, Job, Work, CACHE, ON_READY, WORKER_FAILED};
use crate::{AppWindow, DiagramView, DvRegion};

/// 整張重畫最多幾個像素（800 萬＝約 2800×2800，32MB）。再大就只畫可見的那一塊
pub(super) const FULL_MAX_PIXELS: u64 = 8_000_000;
/// 只畫可見區塊時，連邊一起最多幾個像素；超過就不留邊，視窗本身比這還大才會超過 [`REGION_HARD_MAX_PIXELS`]
const REGION_MAX_PIXELS: u64 = 12_000_000;
const REGION_HARD_MAX_PIXELS: u64 = 24_000_000;
/// 可見區塊的座標對齊到幾像素（平移一點點不用重畫）
pub(super) const GRID: u32 = 64;
/// 大小停下來多久才開始畫（縮放、拖曳視窗過程中先用舊圖）
const DEBOUNCE: Duration = Duration::from_millis(130);
/// 每張圖最多留幾個「整張」的重畫大小（再多丟最久沒用的）
const MAX_FULLS: usize = 3;
/// 整張重畫的寬、高往上湊到幾像素的倍數（1＝照實際大小，點陣圖跟螢幕像素 1:1；調大＝分級，少畫幾次但不再 1:1。量測見 docs 的報告）
const LEVEL: u32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PxSize {
    pub w: u32,
    pub h: u32,
}

impl PxSize {
    pub fn pixels(self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

/// 實際像素的矩形（相對於整張圖的左上角）
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    pub fn pixels(self) -> u64 {
        self.w as u64 * self.h as u64
    }
    fn contains(self, o: PxRect) -> bool {
        o.x >= self.x && o.y >= self.y && o.x + o.w <= self.x + self.w && o.y + o.h <= self.y + self.h
    }
}

/// 邏輯像素的顯示大小 × 顯示比例＝實際要多少像素（四捨五入；不合理的大小回 `None`）
pub fn target_px(w: f32, h: f32, scale: f32) -> Option<PxSize> {
    let (pw, ph) = ((w * scale).round(), (h * scale).round());
    let ok = |v: f32| v.is_finite() && (1.0..100_000.0).contains(&v);
    (ok(pw) && ok(ph)).then_some(PxSize { w: pw as u32, h: ph as u32 })
}

/// 可見區域（實際像素，相對於整張圖左上角，可以超出圖）跟整張圖相交的部分；沒有交集回 `None`
pub(super) fn visible_px(full: PxSize, vx: f32, vy: f32, vw: f32, vh: f32) -> Option<PxRect> {
    let x0 = vx.floor().max(0.0);
    let y0 = vy.floor().max(0.0);
    let x1 = (vx + vw).ceil().min(full.w as f32);
    let y1 = (vy + vh).ceil().min(full.h as f32);
    (x1 > x0 && y1 > y0).then_some(PxRect { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

/// 整張圖（`full` 像素）要畫哪一塊才夠看：可見區域上下左右各多留 1/4，座標對齊 [`GRID`]，限制在圖內。
/// 連邊太大（超過 [`REGION_MAX_PIXELS`]）就不留邊；視窗本身就超過 [`REGION_HARD_MAX_PIXELS`] 回 `None`
pub fn region_for(full: PxSize, vx: f32, vy: f32, vw: f32, vh: f32) -> Option<PxRect> {
    let v = visible_px(full, vx, vy, vw, vh)?;
    let aligned = |mx: u32, my: u32| {
        let x0 = v.x.saturating_sub(mx) / GRID * GRID;
        let y0 = v.y.saturating_sub(my) / GRID * GRID;
        let x1 = ((v.x + v.w + mx).div_ceil(GRID) * GRID).min(full.w);
        let y1 = ((v.y + v.h + my).div_ceil(GRID) * GRID).min(full.h);
        PxRect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    };
    let with_margin = aligned(v.w / 4, v.h / 4);
    if with_margin.pixels() <= REGION_MAX_PIXELS {
        return Some(with_margin);
    }
    let bare = aligned(0, 0);
    (bare.pixels() <= REGION_HARD_MAX_PIXELS).then_some(bare)
}

/// 把像素數往上湊到 `step` 的倍數（`step` 是 1 就是照實際大小，不分級）
pub fn level(px: u32, step: u32) -> u32 {
    px.div_ceil(step.max(1)) * step.max(1)
}

/// 用 resvg 把向量圖畫成 `full` 大小的點陣圖（`clip`＝只畫那一塊）。直接畫進 Slint 的像素緩衝，不多複製一份
pub(super) fn rasterize(tree: &usvg::Tree, full: PxSize, clip: Option<PxRect>) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let area = clip.unwrap_or(PxRect { x: 0, y: 0, w: full.w, h: full.h });
    let size = tree.size();
    let tf = tiny_skia::Transform::from_scale(full.w as f32 / size.width(), full.h as f32 / size.height()).post_translate(-(area.x as f32), -(area.y as f32));
    render_into(tree, tf, area.w, area.h)
}

/// 照 `tf` 畫成 `w`×`h` 的點陣圖（預乘 alpha，Slint 要的格式）
pub(super) fn render_into(tree: &usvg::Tree, tf: tiny_skia::Transform, w: u32, h: u32) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    if w == 0 || h == 0 || w as u64 * h as u64 > REGION_HARD_MAX_PIXELS.max(super::MAX_PIXELS as u64) {
        return Err(crate::i18n::t(crate::i18n::Key::ImageTooLarge).into());
    }
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let mut pm = tiny_skia::PixmapMut::from_bytes(buf.make_mut_bytes(), w, h).ok_or_else(|| crate::i18n::t(crate::i18n::Key::ImageTooLarge))?;
    resvg::render(tree, tf, &mut pm);
    Ok(buf)
}

/// 向量圖大約佔多少記憶體（以 4 位元組為一個單位，跟點陣圖的像素數一起算進快取的上限）：
/// 路徑的線段數（中文字畫成路徑，一個字幾十段）為主
pub(super) fn tree_cost(tree: &usvg::Tree) -> usize {
    fn group(g: &usvg::Group) -> usize {
        g.children()
            .iter()
            .map(|n| match n {
                usvg::Node::Group(g) => 64 + group(g),
                usvg::Node::Path(p) => 64 + p.data().len() * 2 + p.data().points().len() * 2,
                usvg::Node::Text(t) => 32 + group(t.flattened()),
                usvg::Node::Image(_) => 64,
            })
            .sum()
    }
    group(tree.root())
}

// ═════════════ 快取：每張圖底下的重畫圖 ═════════════

/// 一張重畫好的圖：`clip`＝`None` 是整張（`size` 大小），有值是 `size` 這麼大的整張圖裡的那一塊
pub(super) struct Sharp {
    pub size: PxSize,
    pub clip: Option<PxRect>,
    pub image: Image,
    pub seq: u64,
    pub pass: u64,
}

impl Sharp {
    pub(super) fn pixels(&self) -> usize {
        self.clip.map_or(self.size.pixels(), PxRect::pixels) as usize
    }
}

impl Cache {
    pub(super) fn tree_of(&self, key: &str) -> Option<Arc<usvg::Tree>> {
        self.map.get(key)?.out.as_ref().ok()?.tree.clone()
    }

    /// 用到這張圖：記下這一輪、這個順序（快取滿了不丟正在用的），回傳它和這一輪、順序
    fn touch(&mut self, key: &str) -> Option<(&mut super::Entry, u64, u64)> {
        self.seq += 1;
        let (pass, seq) = (self.pass, self.seq);
        let e = self.map.get_mut(key)?;
        (e.pass, e.seq) = (pass, seq);
        Some((e, pass, seq))
    }

    /// 剛好這個大小的整張圖
    fn sharp_exact(&mut self, key: &str, size: PxSize) -> Option<Image> {
        let (e, pass, seq) = self.touch(key)?;
        let s = e.sharps.iter_mut().find(|s| s.clip.is_none() && s.size == size)?;
        (s.pass, s.seq) = (pass, seq);
        Some(s.image.clone())
    }

    /// 沒有剛好的大小時，手上最接近的整張圖（含畫圖時的 2 倍圖）：比要的大的裡面取最小，沒有就取最大的
    fn sharp_best(&mut self, key: &str, want: PxSize) -> Option<Image> {
        let (e, pass, seq) = self.touch(key)?;
        let mut best: Option<(u32, Option<usize>)> = None;
        let mut consider = |w: u32, at: Option<usize>| {
            let better = match best {
                None => true,
                Some((bw, _)) => match (w >= want.w, bw >= want.w) {
                    (true, true) => w < bw,
                    (true, false) => true,
                    (false, true) => false,
                    (false, false) => w > bw,
                },
            };
            if better {
                best = Some((w, at));
            }
        };
        if let Ok(d) = &e.out {
            consider(d.image.size().width, None);
        }
        for (i, s) in e.sharps.iter().enumerate() {
            if s.clip.is_none() {
                consider(s.size.w, Some(i));
            }
        }
        match best?.1 {
            Some(i) => {
                let s = &mut e.sharps[i];
                (s.pass, s.seq) = (pass, seq);
                Some(s.image.clone())
            }
            None => e.out.as_ref().ok().map(|d| d.image.clone()),
        }
    }

    /// 這張圖目前那一塊可見區的圖（每張圖只留一塊）
    fn sharp_region(&mut self, key: &str) -> Option<(PxSize, PxRect, Image)> {
        let (e, pass, seq) = self.touch(key)?;
        let s = e.sharps.iter_mut().find(|s| s.clip.is_some())?;
        (s.pass, s.seq) = (pass, seq);
        Some((s.size, s.clip?, s.image.clone()))
    }

    /// 放進一張重畫好的圖。整張的同一個大小換掉舊的、最多留 [`MAX_FULLS`] 個；可見區只留最新一塊
    pub(super) fn add_sharp(&mut self, key: &str, size: PxSize, clip: Option<PxRect>, image: Image) {
        let Some((e, pass, seq)) = self.touch(key) else { return };
        e.sharps.retain(|s| if clip.is_some() { s.clip.is_none() } else { s.clip.is_some() || s.size != size });
        e.sharps.push(Sharp { size, clip, image, seq, pass });
        while e.sharps.iter().filter(|s| s.clip.is_none()).count() > MAX_FULLS {
            let oldest = e.sharps.iter().enumerate().filter(|(_, s)| s.clip.is_none()).min_by_key(|(_, s)| s.seq).map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    drop(e.sharps.remove(i));
                    note_evicted(1, 0);
                }
                None => break,
            }
        }
        self.evict();
    }
}

// ═════════════ 要圖、排程 ═════════════

/// 要一張什麼樣的圖
#[derive(Clone, Debug)]
pub(super) struct Want {
    key: String,
    size: PxSize,
    clip: Option<PxRect>,
}

impl Want {
    /// 同一張圖、同一種（整張／可見區）只留最新的一個要求
    fn slot(&self) -> String {
        format!("{}#{}", self.key, if self.clip.is_some() { "region" } else { "full" })
    }
    /// 紀錄用：這張圖的前 8 碼（雜湊）、大小、可見區
    fn describe(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.key.hash(&mut h);
        let clip = self.clip.map_or(String::new(), |c| format!("（可見區 {}×{}@{},{}）", c.w, c.h, c.x, c.y));
        format!("#{:08x} {}×{}{clip}", h.finish() >> 32, self.size.w, self.size.h)
    }
    fn job(&self) -> String {
        format!("{}#{}x{}{}", self.key, self.size.w, self.size.h, self.clip.map_or(String::new(), |c| format!("@{},{},{},{}", c.x, c.y, c.w, c.h)))
    }
}

/// 計數（`--bench-*` 和 `MDVIEW_PERF` 的彙總用；只是幾個整數，平常不花成本）
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    /// 背景載入完成的流程圖與圖片（含失敗）。
    pub diagram_done: u64,
    pub picture_done: u64,
    /// `bump()`：通知畫面重算的次數
    pub bumps: u64,
    /// 送去背景重畫的次數（整張、可見區）
    pub sent: u64,
    /// 背景畫好的次數、畫了多少像素
    pub done: u64,
    pub drawn_px: u64,
    /// 快取淘汰掉的重畫圖、整張圖各幾個
    pub evicted_sharps: u64,
    pub evicted_diagrams: u64,
    /// 背景畫好的圖裡，「同一張圖、同一個大小」先前已經畫過、被快取丟掉又重畫的次數（這個數字一直長＝快取在反覆丟、重畫）
    pub again: u64,
}

thread_local! {
    static STATS: Cell<Stats> = const { Cell::new(Stats { diagram_done: 0, picture_done: 0, bumps: 0, sent: 0, done: 0, drawn_px: 0, evicted_sharps: 0, evicted_diagrams: 0, again: 0 }) };
    /// 彙總印到哪一秒、上次彙總時的計數（`MDVIEW_PERF` 時每秒最多印一行）
    static SUMMARY: Cell<(Option<std::time::Instant>, Stats)> = const { Cell::new((None, Stats { diagram_done: 0, picture_done: 0, bumps: 0, sent: 0, done: 0, drawn_px: 0, evicted_sharps: 0, evicted_diagrams: 0, again: 0 })) };
    static WINDOWS: RefCell<Vec<slint::Weak<AppWindow>>> = const { RefCell::new(Vec::new()) };
    /// 排隊中、還沒送去背景的要求（停下來 [`DEBOUNCE`] 才送）
    static WANT: RefCell<HashMap<String, Want>> = RefCell::new(HashMap::new());
    /// 已經送去背景、還沒回來的
    static INFLIGHT: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// 畫失敗的（不要一直重試）
    static FAILED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static WAIT: Timer = Timer::default();
    /// 畫過的要求（重畫同一個要求算 `Stats::again`）；太多就清掉重來
    static DRAWN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static WATCH: Timer = Timer::default();
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static LAST_SCALE: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

pub fn stats() -> Stats {
    STATS.with(Cell::get)
}

/// 快取裡每張圖留著哪些大小的重畫圖（`--bench` 看用）：「#雜湊 寬×高,…」
pub fn cache_dump() -> String {
    use std::hash::{Hash, Hasher};
    CACHE.with(|c| {
        let c = c.borrow();
        let mut rows: Vec<String> = c
            .map
            .iter()
            .filter(|(_, e)| !e.sharps.is_empty())
            .map(|(k, e)| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                k.hash(&mut h);
                let sizes: Vec<String> = e.sharps.iter().map(|s| format!("{}×{}{}", s.size.w, s.size.h, if s.clip.is_some() { "區" } else { "" })).collect();
                format!("#{:08x} {}", h.finish() >> 32, sizes.join(","))
            })
            .collect();
        rows.sort();
        rows.join("｜")
    })
}

fn count(f: impl FnOnce(&mut Stats)) {
    STATS.with(|s| {
        let mut v = s.get();
        f(&mut v);
        s.set(v);
    });
}

pub(super) fn note_loaded(picture: bool) {
    count(|s| if picture { s.picture_done += 1 } else { s.diagram_done += 1 });
}

/// 快取淘汰了 `sharps` 個重畫圖、`diagrams` 張整張圖（[`Cache::evict`] 呼叫）
pub(super) fn note_evicted(sharps: u64, diagrams: u64) {
    count(|s| {
        s.evicted_sharps += sharps;
        s.evicted_diagrams += diagrams;
    });
}

/// `MDVIEW_PERF=1` 時每秒最多印一行彙總（上一秒做了幾次 bump、送出、畫好、淘汰）
fn summary() {
    if !crate::perf::verbose() {
        return;
    }
    let now = std::time::Instant::now();
    let (since, was) = SUMMARY.with(Cell::get);
    if since.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
        return;
    }
    let s = stats();
    if since.is_some() {
        eprintln!(
            "流程圖彙總 這一秒：通知重算 {}、送出重畫 {}、畫好 {}（{} 萬像素）、淘汰重畫圖 {}／整張圖 {}、其中重複重畫 {}",
            s.bumps - was.bumps,
            s.sent - was.sent,
            s.done - was.done,
            (s.drawn_px - was.drawn_px) / 10_000,
            s.evicted_sharps - was.evicted_sharps,
            s.evicted_diagrams - was.evicted_diagrams,
            s.again - was.again
        );
    }
    SUMMARY.with(|c| c.set((Some(now), s)));
}

/// 還開著的視窗
fn windows() -> Vec<AppWindow> {
    WINDOWS.with(|w| { let mut w = w.borrow_mut(); let mut open = Vec::new(); w.retain(|x| x.upgrade().map(|ui| open.push(ui)).is_some()); open })
}

/// 每個視窗的顯示比例
fn scales() -> Vec<f32> { windows().iter().map(|ui| ui.window().scale_factor()).collect() }

/// 通知畫面重算（背景畫好一張、顯示比例變了）
fn bump() {
    count(|s| s.bumps += 1);
    for ui in windows() {
        let g = ui.global::<DiagramView>();
        g.set_epoch(g.get_epoch().wrapping_add(1));
    }
}

fn background() -> bool {
    ON_READY.with(|r| r.borrow().is_some()) && !WORKER_FAILED.with(Cell::get)
}

fn store(want: &Want, buf: SharedPixelBuffer<Rgba8Pixel>) -> Image {
    let again = DRAWN.with(|d| {
        let mut d = d.borrow_mut();
        if d.len() > 4096 {
            d.clear();
        }
        !d.insert(want.job())
    });
    count(|s| {
        s.again += u64::from(again);
        s.done += 1;
        s.drawn_px += buf.width() as u64 * buf.height() as u64;
    });
    let image = Image::from_rgba8_premultiplied(buf);
    CACHE.with(|c| c.borrow_mut().add_sharp(&want.key, want.size, want.clip, image.clone()));
    image
}

/// 要這個大小的圖。沒有背景執行緒就當場畫、回傳；有就排進去（停下來才送出），先回 `None`
fn request(want: Want) -> Option<Image> {
    let job = want.job();
    if FAILED.with(|f| f.borrow().contains(&job)) {
        return None;
    }
    if !background() {
        let tree = CACHE.with(|c| c.borrow().tree_of(&want.key))?;
        return match rasterize(&tree, want.size, want.clip) {
            Ok(buf) => Some(store(&want, buf)),
            Err(_) => {
                FAILED.with(|f| f.borrow_mut().insert(job));
                None
            }
        };
    }
    // 已經在畫、或同樣的要求已經排著了：不用重新計時（不然每次背景畫好、畫面重問一輪，就把還在排的又往後推）
    let queued = WANT.with(|m| m.borrow().get(&want.slot()).is_some_and(|w| w.job() == job));
    if !queued && !INFLIGHT.with(|i| i.borrow().contains(&job)) {
        WANT.with(|m| m.borrow_mut().insert(want.slot(), want));
        WAIT.with(|t| t.start(TimerMode::SingleShot, DEBOUNCE, flush));
    }
    None
}

/// 停下來了：把排隊中的要求送去背景畫
fn flush() {
    let wants: Vec<Want> = WANT.with(|m| m.borrow_mut().drain().map(|(_, w)| w).collect());
    for want in wants {
        let job = want.job();
        let Some(tree) = CACHE.with(|c| c.borrow().tree_of(&want.key)) else { continue };
        INFLIGHT.with(|i| i.borrow_mut().insert(job.clone()));
        count(|s| s.sent += 1);
        if send(Job { key: job.clone(), work: Work::Sharp(tree, want) }).is_err() {
            INFLIGHT.with(|i| i.borrow_mut().remove(&job));
            WORKER_FAILED.with(|f| f.set(true));
        }
    }
}

/// 背景執行緒做的事
pub(super) fn run(tree: &usvg::Tree, want: &Want) -> (Result<SharedPixelBuffer<Rgba8Pixel>, String>, Duration) {
    let t = std::time::Instant::now();
    let out = rasterize(tree, want.size, want.clip);
    (out, t.elapsed())
}

/// 背景畫好了（回到介面執行緒）
pub(super) fn done(job: String, want: Want, out: Result<SharedPixelBuffer<Rgba8Pixel>, String>, took: Duration) {
    i_slint_core::wheel_timing::background("sharp");
    INFLIGHT.with(|i| i.borrow_mut().remove(&job));
    match out {
        Ok(buf) => {
            let (evicted, again) = (stats().evicted_sharps, stats().again);
            store(&want, buf);
            if crate::perf::verbose() {
                let (px, shown) = (CACHE.with(|c| c.borrow().pixels), want.describe());
                let repeat = if stats().again > again { "（先前畫過、被丟掉又重畫）" } else { "" };
                eprintln!("流程圖重畫 {shown}{repeat}：花 {:.1}ms，淘汰重畫圖 {} 張，快取 {} 萬像素", took.as_secs_f64() * 1000.0, stats().evicted_sharps - evicted, px / 10_000);
            }
            bump();
            summary();
        }
        Err(_) => {
            FAILED.with(|f| f.borrow_mut().insert(job));
        }
    }
}

/// 整張圖：顯示 `w`×`h`（邏輯像素）、顯示比例 `scale` 的點陣圖。沒有剛好的就先回手上最接近的、同時排程重畫；沒有這張圖回 `None`
pub(super) fn pick_full(src: &str, w: f32, h: f32, scale: f32) -> Option<Image> {
    if src.is_empty() {
        return None;
    }
    let size = target_px(w, h, scale)?;
    let size = PxSize { w: level(size.w, LEVEL), h: level(size.h, LEVEL) };
    let (key, _) = key_of(src);
    if let Some(hit) = CACHE.with(|c| c.borrow_mut().sharp_exact(&key, size)) {
        return Some(hit);
    }
    if size.pixels() <= FULL_MAX_PIXELS {
        if let Some(now) = request(Want { key: key.clone(), size, clip: None }) {
            return Some(now);
        }
    }
    CACHE.with(|c| c.borrow_mut().sharp_best(&key, size))
}

/// [`pick_region`] 的結果：`image` 只是整張圖的一塊，`x`、`y`、`w`、`h` 是它在「現在這個放大倍率的整張圖」裡的位置（邏輯像素）
pub(super) struct Region {
    pub image: Image,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn place(full: PxSize, clip: PxRect, image: Image, w: f32, h: f32) -> Region {
    let (fw, fh) = (full.w as f32, full.h as f32);
    Region { image, x: clip.x as f32 / fw * w, y: clip.y as f32 / fh * h, w: clip.w as f32 / fw * w, h: clip.h as f32 / fh * h }
}

/// 大圖檢視放得很大（整張超過 [`FULL_MAX_PIXELS`]）時，只畫看得到的那一塊。
/// `w`×`h`＝放大後整張圖的顯示大小，`vx`、`vy`、`vw`、`vh`＝可見區域（相對於整張圖左上角，邏輯像素）。整張畫得下就回 `None`（用 [`pick_full`]）
pub(super) fn pick_region(src: &str, (w, h): (f32, f32), (vx, vy, vw, vh): (f32, f32, f32, f32), scale: f32) -> Option<Region> {
    if src.is_empty() {
        return None;
    }
    let full = target_px(w, h, scale)?;
    if full.pixels() <= FULL_MAX_PIXELS {
        return None;
    }
    let (key, _) = key_of(src);
    let need = visible_px(full, vx * scale, vy * scale, vw * scale, vh * scale)?;
    let current = CACHE.with(|c| c.borrow_mut().sharp_region(&key));
    if let Some((f, clip, image)) = &current {
        if *f == full && clip.contains(need) {
            return Some(place(*f, *clip, image.clone(), w, h));
        }
    }
    let clip = region_for(full, vx * scale, vy * scale, vw * scale, vh * scale)?;
    if let Some(image) = request(Want { key, size: full, clip: Some(clip) }) {
        return Some(place(full, clip, image, w, h));
    }
    // 新的還沒好：舊的那塊先頂著（放大倍率不同也照比例放在對的位置，只是糊一點）
    current.map(|(f, clip, image)| place(f, clip, image, w, h))
}

/// 接上視窗：Slint 端的 `DiagramView.pick`／`region` 由這裡回答；視窗的顯示比例變了（換螢幕）要重問
pub fn attach(ui: &AppWindow) {
    WINDOWS.with(|w| w.borrow_mut().push(ui.as_weak()));
    super::gesture::attach(ui);
    let g = ui.global::<DiagramView>();
    // 沒有視窗（正在拆）當 1.0
    let weak = ui.as_weak();
    let scale = move |weak: &slint::Weak<AppWindow>| weak.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
    g.on_pick(move |code, w, h, _| {
        watch_scale();
        pick_full(&code, w, h, scale(&weak)).unwrap_or_default()
    });
    let weak = ui.as_weak();
    g.on_region(move |code, w, h, vx, vy, vw, vh, _| match pick_region(&code, (w, h), (vx, vy, vw, vh), scale(&weak)) {
        Some(r) => DvRegion { image: r.image, x: r.x, y: r.y, w: r.w, h: r.h },
        None => DvRegion::default(),
    });
}

/// 第一次有流程圖要畫才開始：每秒看一次顯示比例有沒有變（拖到另一個螢幕）；沒有流程圖的人不會多一個計時器
fn watch_scale() {
    if WATCHING.with(|w| w.replace(true)) {
        return;
    }
    LAST_SCALE.with(|l| *l.borrow_mut() = scales());
    WATCH.with(|t| {
        t.start(TimerMode::Repeated, Duration::from_secs(1), || {
            let now = scales();
            if LAST_SCALE.with(|l| *l.borrow() != now) {
                LAST_SCALE.with(|l| *l.borrow_mut() = now);
                bump();
            }
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "flowchart LR\n  A[開始] --> B{要不要}\n  B -->|要| C[做]\n  B -->|不要| D[休息]";

    #[test]
    fn target_size_follows_display_size_and_scale() {
        assert_eq!(target_px(612.4, 200.0, 1.0), Some(PxSize { w: 612, h: 200 }));
        assert_eq!(target_px(612.4, 200.0, 1.25), Some(PxSize { w: 766, h: 250 }));
        assert_eq!(target_px(612.4, 200.0, 1.5), Some(PxSize { w: 919, h: 300 }));
        // 預覽縮小到欄寬：照縮小後的大小
        assert_eq!(target_px(376.0, 123.0, 1.5), Some(PxSize { w: 564, h: 185 }));
        assert_eq!(target_px(0.2, 10.0, 1.0), None);
        assert_eq!(target_px(f32::NAN, 10.0, 1.0), None);
        assert_eq!(target_px(10.0, 10.0, 0.0), None);
    }

    #[test]
    fn levels_round_up_to_the_step() {
        assert_eq!((level(1, 64), level(64, 64), level(65, 64), level(700, 64)), (64, 64, 128, 704));
        assert_eq!((level(613, 1), level(613, 0)), (613, 613), "1（或 0）＝不分級");
    }

    #[test]
    fn region_is_visible_part_plus_margin_on_the_grid() {
        let full = PxSize { w: 6000, h: 4000 };
        // 視窗 1000×600 在圖的中間：每邊多留 1/4，座標都是 64 的倍數
        let r = region_for(full, 2000.0, 1000.0, 1000.0, 600.0).unwrap();
        assert_eq!((r.x % GRID, r.y % GRID), (0, 0));
        assert!(r.x <= 2000 - 250 && r.x > 2000 - 250 - GRID);
        assert!(r.x + r.w >= 3000 + 250 && r.x + r.w < 3000 + 250 + GRID);
        assert!(r.y <= 1000 - 150 && r.y + r.h >= 1600 + 150);
        assert!(r.contains(visible_px(full, 2000.0, 1000.0, 1000.0, 600.0).unwrap()));
        // 超出圖的邊：貼在圖裡
        let r = region_for(full, -300.0, -200.0, 1000.0, 600.0).unwrap();
        assert_eq!((r.x, r.y), (0, 0));
        assert!(r.x + r.w <= full.w && r.y + r.h <= full.h);
        let r = region_for(full, 5500.0, 3800.0, 1000.0, 600.0).unwrap();
        assert_eq!((r.x + r.w, r.y + r.h), (full.w, full.h));
        // 完全在圖外：沒有要畫的
        assert_eq!(region_for(full, 7000.0, 0.0, 100.0, 100.0), None);
        assert_eq!(region_for(full, -500.0, 0.0, 400.0, 100.0), None);
    }

    #[test]
    fn region_drops_the_margin_when_it_would_be_too_big() {
        let full = PxSize { w: 20_000, h: 20_000 };
        // 3000×3000 的視窗連邊 4500×4500＝2000 萬 > 1200 萬 → 不留邊（只對齊格子）
        let r = region_for(full, 1000.0, 1000.0, 3000.0, 3000.0).unwrap();
        assert!(r.pixels() <= REGION_MAX_PIXELS);
        assert!(r.contains(visible_px(full, 1000.0, 1000.0, 3000.0, 3000.0).unwrap()));
        assert!(r.w <= 3000 + 2 * GRID && r.h <= 3000 + 2 * GRID);
        // 視窗本身就太大：不畫
        assert_eq!(region_for(full, 0.0, 0.0, 8000.0, 8000.0), None);
    }

    #[test]
    fn moving_inside_the_margin_needs_no_new_region() {
        let full = PxSize { w: 6000, h: 4000 };
        let r = region_for(full, 2000.0, 1000.0, 1000.0, 600.0).unwrap();
        // 平移 200px（< 邊 250）還在這塊裡；平移 400px 就出去了
        assert!(r.contains(visible_px(full, 2200.0, 1000.0, 1000.0, 600.0).unwrap()));
        assert!(!r.contains(visible_px(full, 2400.0, 1000.0, 1000.0, 600.0).unwrap()));
    }

    #[test]
    fn drawing_without_a_background_thread_gives_exactly_the_display_size() {
        let d = super::super::render(SRC).unwrap();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (w, h) = (d.w * 0.6, d.h * 0.6);
            let img = pick_full(SRC, w, h, scale).expect("畫得出來");
            let want = target_px(w, h, scale).unwrap();
            assert_eq!((img.size().width, img.size().height), (want.w, want.h), "顯示比例 {scale}");
        }
    }

    #[test]
    fn region_is_only_used_when_the_whole_picture_is_too_big() {
        let d = super::super::render(SRC).unwrap();
        // 一般大小：整張畫得下，不用可見區
        assert!(pick_region(SRC, (d.w, d.h), (0.0, 0.0, 800.0, 600.0), 1.0).is_none());
        // 放大到 40 倍：整張約 1 億像素以上，只畫可見的那一塊
        let (w, h) = (d.w * 40.0, d.h * 40.0);
        let r = pick_region(SRC, (w, h), (w / 2.0 - 400.0, h / 2.0 - 300.0, 800.0, 600.0), 1.0).expect("畫得出可見區");
        assert!(r.image.size().width >= 800 && r.image.size().width <= 1200 + 2 * GRID, "{}", r.image.size().width);
        assert!(r.x <= w / 2.0 - 400.0 && r.x + r.w >= w / 2.0 + 400.0);
        assert!(r.y <= h / 2.0 - 300.0 && r.y + r.h >= h / 2.0 + 300.0);
        // 同一塊再問（平移一點點）：用同一張，不重畫
        let again = pick_region(SRC, (w, h), (w / 2.0 - 380.0, h / 2.0 - 300.0, 800.0, 600.0), 1.0).unwrap();
        assert_eq!((again.x, again.y, again.w, again.h), (r.x, r.y, r.w, r.h));
    }

    fn img(px: u32) -> Image {
        Image::from_rgba8(SharedPixelBuffer::new(px, 1))
    }

    fn cache_with_entry(budget: usize) -> Cache {
        let mut c = Cache { budget, ..Cache::default() };
        c.pass = 1;
        c.insert("k".into(), Ok(super::super::Diagram { image: img(10), w: 1.0, h: 1.0, tree: None, tree_cost: 0 }));
        c
    }

    #[test]
    fn sharp_sizes_are_limited_per_diagram_and_the_region_keeps_only_the_latest() {
        let mut c = cache_with_entry(1_000_000);
        for w in [100, 200, 300, 400] {
            c.add_sharp("k", PxSize { w, h: 1 }, None, img(w));
        }
        let sizes: Vec<u32> = c.map["k"].sharps.iter().map(|s| s.size.w).collect();
        assert_eq!(sizes, [200, 300, 400], "最多留 3 個大小，丟最舊的");
        c.add_sharp("k", PxSize { w: 5000, h: 5000 }, Some(PxRect { x: 0, y: 0, w: 64, h: 64 }), img(64));
        c.add_sharp("k", PxSize { w: 5000, h: 5000 }, Some(PxRect { x: 64, y: 0, w: 64, h: 64 }), img(64));
        assert_eq!(c.map["k"].sharps.iter().filter(|s| s.clip.is_some()).count(), 1);
        assert_eq!(c.map["k"].sharps.iter().filter(|s| s.clip.is_none()).count(), 3);
        // 同一個大小再放：換掉，不是多一個
        c.add_sharp("k", PxSize { w: 300, h: 1 }, None, img(300));
        assert_eq!(c.map["k"].sharps.iter().filter(|s| s.size.w == 300 && s.clip.is_none()).count(), 1);
    }

    #[test]
    fn eviction_drops_the_oldest_redrawn_images_before_the_diagram_itself() {
        let mut c = cache_with_entry(400);
        c.add_sharp("k", PxSize { w: 100, h: 1 }, None, img(100));
        c.add_sharp("k", PxSize { w: 150, h: 1 }, None, img(150));
        assert_eq!(c.pixels, 10 + 100 + 150);
        // 下一輪預覽開始（上面兩張算舊的），再放一張 200：超過 400 → 丟最舊的重畫圖，原圖留著
        c.pass = 2;
        c.add_sharp("k", PxSize { w: 200, h: 1 }, None, img(200));
        assert!(c.map.contains_key("k"));
        let sizes: Vec<u32> = c.map["k"].sharps.iter().map(|s| s.size.w).collect();
        assert_eq!(sizes, [150, 200]);
        assert_eq!(c.pixels, 10 + 150 + 200);
        // 這一輪正在用的不丟（跟原本的規則一樣；只是 150 是上一輪的，還是被丟）
        c.add_sharp("k", PxSize { w: 250, h: 1 }, None, img(250));
        let sizes: Vec<u32> = c.map["k"].sharps.iter().map(|s| s.size.w).collect();
        assert_eq!(sizes, [200, 250]);
    }

    #[test]
    fn best_available_prefers_the_smallest_that_is_big_enough() {
        let mut c = cache_with_entry(1_000_000);
        for w in [100, 300, 600] {
            c.add_sharp("k", PxSize { w, h: 1 }, None, img(w));
        }
        assert_eq!(c.sharp_best("k", PxSize { w: 250, h: 1 }).unwrap().size().width, 300);
        assert_eq!(c.sharp_best("k", PxSize { w: 9000, h: 1 }).unwrap().size().width, 600, "都不夠大：取最大的");
        assert_eq!(c.sharp_best("k", PxSize { w: 5, h: 1 }).unwrap().size().width, 10, "連原圖（寬 10）都算候選");
        assert!(c.sharp_exact("k", PxSize { w: 300, h: 1 }).is_some());
        assert!(c.sharp_exact("k", PxSize { w: 301, h: 1 }).is_none());
    }

    #[test]
    fn a_cache_that_cannot_fit_what_is_in_use_keeps_it_and_does_not_churn() {
        // 預算比正在用的還小：正在用的一張都不丟，再整理也不會有變化（不會因為丟了又要重畫、重畫又丟）
        let mut c = cache_with_entry(50);
        let before = stats();
        for w in [100, 200, 300] {
            c.add_sharp("k", PxSize { w, h: 1 }, None, img(w));
        }
        assert!(c.pixels > c.budget);
        let sizes: Vec<u32> = c.map["k"].sharps.iter().map(|s| s.size.w).collect();
        assert_eq!(sizes, [100, 200, 300]);
        let at = c.pixels;
        for _ in 0..5 {
            c.evict();
            for w in [100, 200, 300] {
                assert!(c.sharp_exact("k", PxSize { w, h: 1 }).is_some(), "要的大小都還在，不用重畫");
            }
        }
        assert_eq!(c.pixels, at);
        assert_eq!(stats().evicted_sharps, before.evicted_sharps, "沒有淘汰任何一張");
    }

    #[test]
    fn viewer_sizes_do_not_push_out_the_size_the_preview_keeps_using() {
        let mut c = cache_with_entry(1_000_000);
        let preview = PxSize { w: 810, h: 65 };
        c.add_sharp("k", preview, None, img(810));
        // 大圖檢視一路放大，每張都是新大小；預覽那一張每輪（通知重算）都會被問到一次
        for w in [2111, 2428, 2792, 3211, 3693, 4247, 4884] {
            c.add_sharp("k", PxSize { w, h: 1 }, None, img(w));
            assert!(c.sharp_exact("k", preview).is_some());
        }
        assert!(c.sharp_exact("k", preview).is_some());
        assert_eq!(c.map["k"].sharps.iter().filter(|s| s.clip.is_none()).count(), MAX_FULLS);
    }

    #[test]
    fn after_the_viewer_the_big_images_go_first_when_the_cache_is_full() {
        let mut c = cache_with_entry(5_000);
        let preview = PxSize { w: 800, h: 1 };
        c.add_sharp("k", preview, None, img(800));
        c.add_sharp("k", PxSize { w: 2000, h: 1 }, None, img(2000));
        c.add_sharp("k", PxSize { w: 4000, h: 1 }, None, img(4000));
        // 下一輪預覽：只有預覽那張被問到；放進另一張新的 → 超過上限，丟的是沒再用的大圖，不是預覽那張
        c.pass += 1;
        assert!(c.sharp_exact("k", preview).is_some());
        c.add_sharp("k", PxSize { w: 900, h: 1 }, None, img(900));
        let sizes: Vec<u32> = c.map["k"].sharps.iter().map(|s| s.size.w).collect();
        assert!(sizes.contains(&800) && sizes.contains(&900), "{sizes:?}");
        assert!(!sizes.contains(&4000), "{sizes:?}");
        assert!(c.pixels <= c.budget);
    }

    #[test]
    fn drawing_the_same_request_again_is_counted_as_a_repeat() {
        let want = Want { key: "k-repeat".into(), size: PxSize { w: 4, h: 4 }, clip: None };
        let was = stats();
        store(&want, SharedPixelBuffer::new(4, 4));
        assert_eq!(stats().again, was.again, "第一次畫不算重複");
        store(&want, SharedPixelBuffer::new(4, 4));
        assert_eq!(stats().again, was.again + 1);
        assert_eq!(stats().done, was.done + 2);
    }

    #[test]
    fn a_size_too_big_for_a_full_redraw_is_never_requested() {
        // 超過 FULL_MAX_PIXELS 的大小：不排重畫（只有可見區），所以不會一直問、一直畫
        let (before, sent) = (stats(), WANT.with(|m| m.borrow().len()));
        let _ = pick_full("flowchart TD\nA-->B", 9000.0, 9000.0, 1.0);
        assert_eq!(WANT.with(|m| m.borrow().len()), sent);
        assert_eq!(stats().sent, before.sent);
        assert_eq!(stats().done, before.done);
    }
}
