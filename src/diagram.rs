//! 預覽裡的 mermaid 圖（```mermaid 程式碼區塊）：mermaid-rs-renderer 排版成 SVG，resvg 畫成點陣圖交給 Slint。
//!
//! 顏色跟著紙張（前景、預覽區底色、調色盤，換紙張時由 `Ctl::apply_theme` 呼叫 `set_paper` 更新），字型用系統的中文字型；
//! 同一段原始碼、同一組顏色畫過就直接用快取（打字時預覽一直重建，圖不用每次重畫）。
//!
//! 預覽用 [`render_later`]：沒畫過的圖排進背景執行緒畫，畫好再請預覽重建（一篇十幾張心智圖時，介面不會卡住）。
//! 截圖、測試用 [`render`] 當場畫。
//! 文件裡的圖片檔（`![](相對路徑)`）也走同一套：[`picture_later`] 在背景解碼，快取、像素上限共用。
//!
//! 畫好的圖是 2 倍解析度的點陣圖（第一眼用、沒有合用的重畫圖時頂著），同時留著解析好的向量圖（`usvg::Tree`）：
//! 畫面實際顯示多大，[`sharp`] 就照那個像素大小重畫一張，不讓 Slint 縮放點陣圖（它用最近點取樣，細的中文筆畫會斷掉）。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use mermaid_rs_renderer::{render_with_options, RenderOptions, Theme};
use resvg::{tiny_skia, usvg};

mod gesture;
mod sharp;
pub use sharp::{attach, cache_dump, stats, Stats};

/// 畫好的圖：`w`／`h` 是原始大小（邏輯像素），圖本身用兩倍解析度畫（第一眼、重畫好之前頂著）；
/// 實際顯示的大小由 [`sharp`] 照像素重畫，向量圖就留在這裡
#[derive(Clone)]
pub struct Diagram {
    pub image: slint::Image,
    pub w: f32,
    pub h: f32,
    /// 解析好的向量圖（圖片檔沒有）
    tree: Option<Arc<usvg::Tree>>,
    /// 向量圖大約佔多少（4 位元組一個單位，算進快取上限）
    tree_cost: usize,
}

/// 背景執行緒畫好的點陣圖（`slint::Image` 不能跨執行緒，回到介面執行緒才轉）
struct Raw {
    buf: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    w: f32,
    h: f32,
    tree: Option<Arc<usvg::Tree>>,
    tree_cost: usize,
}

impl Raw {
    fn into_diagram(self) -> Diagram {
        Diagram { image: slint::Image::from_rgba8_premultiplied(self.buf), w: self.w, h: self.h, tree: self.tree, tree_cost: self.tree_cost }
    }
}

const SCALE: f32 = 2.0;
/// 點陣圖最多幾個像素（太大的圖降低解析度，不要吃掉幾百 MB）
const MAX_PIXELS: f32 = 24_000_000.0;
/// 快取最多留多少像素（約 200MB）。超過就丟最久沒用的，但這一輪預覽正在用的不丟
const CACHE_PIXELS: usize = 48_000_000;

struct Entry {
    out: Result<Diagram, String>,
    /// 原圖＋向量圖佔的（不含 `sharps`）
    pixels: usize,
    /// 照顯示大小重畫的圖（[`sharp`]）
    sharps: Vec<sharp::Sharp>,
    /// 最後一次被用到是第幾輪預覽
    pass: u64,
    /// 最後一次被用到的順序（丟的時候從最小的丟）
    seq: u64,
}

struct Cache {
    map: HashMap<String, Entry>,
    pixels: usize,
    /// 最多留多少像素（[`CACHE_PIXELS`]）
    budget: usize,
    /// 第幾輪預覽（[`new_pass`] 加一）
    pass: u64,
    seq: u64,
}

impl Default for Cache {
    fn default() -> Self {
        Cache { map: HashMap::new(), pixels: 0, budget: CACHE_PIXELS, pass: 0, seq: 0 }
    }
}

impl Entry {
    fn total(&self) -> usize {
        self.pixels + self.sharps.iter().map(sharp::Sharp::pixels).sum::<usize>()
    }
}

impl Cache {
    fn get(&mut self, key: &str) -> Option<Result<Diagram, String>> {
        self.seq += 1;
        let (pass, seq) = (self.pass, self.seq);
        self.map.get_mut(key).map(|e| {
            (e.pass, e.seq) = (pass, seq);
            e.out.clone()
        })
    }

    fn insert(&mut self, key: String, out: Result<Diagram, String>) {
        let pixels = out.as_ref().map_or(0, |d| (d.image.size().width * d.image.size().height) as usize + d.tree_cost);
        self.seq += 1;
        self.map.insert(key, Entry { out, pixels, sharps: Vec::new(), pass: self.pass, seq: self.seq });
        self.evict();
    }

    /// 畫失敗的丟掉（訊息裡的字是舊語言的），下次重做
    fn drop_errors(&mut self) {
        self.map.retain(|_, e| e.out.is_ok());
        self.pixels = self.map.values().map(Entry::total).sum();
    }

    /// 超過上限就丟：先丟最久沒用的重畫圖（要用再畫），再丟整張圖；這一輪預覽正在用的不丟
    fn evict(&mut self) {
        self.pixels = self.map.values().map(Entry::total).sum();
        while self.pixels > self.budget {
            let pass = self.pass;
            let stale_sharp = self
                .map
                .iter()
                .flat_map(|(k, e)| e.sharps.iter().filter(move |s| s.pass < pass).map(move |s| (k, s.seq)))
                .min_by_key(|&(_, seq)| seq)
                .map(|(k, seq)| (k.clone(), seq));
            if let Some((k, seq)) = stale_sharp {
                if let Some(e) = self.map.get_mut(&k) {
                    e.sharps.retain(|s| s.seq != seq);
                }
                sharp::note_evicted(1, 0);
            } else {
                let oldest = self.map.iter().filter(|(_, e)| e.pass < self.pass).min_by_key(|(_, e)| e.seq).map(|(k, _)| k.clone());
                let Some(k) = oldest else { break };
                self.map.remove(&k);
                sharp::note_evicted(0, 1);
            }
            self.pixels = self.map.values().map(Entry::total).sum();
        }
    }
}

#[derive(Clone, PartialEq)]
struct Paper {
    fg: [u8; 3],
    bg: [u8; 3],
    /// 心智圖各分支的顏色（跟介面同一組調色盤）
    accents: Vec<[u8; 3]>,
}

impl Default for Paper {
    fn default() -> Self {
        Paper { fg: [0x2b, 0x2a, 0x28], bg: [0xfb, 0xf9, 0xf4], accents: Vec::new() }
    }
}

/// 背景執行緒要做的事：畫 mermaid 圖，或解碼文件裡的圖片檔
enum Work {
    Mermaid { src: String, paper: Paper },
    Picture(PathBuf),
    /// 照顯示大小重畫（[`sharp`]；結果不是新的圖，走自己的回呼）
    Sharp(Arc<usvg::Tree>, sharp::Want),
}

impl Work {
    fn run(&self) -> Result<Raw, String> {
        match self {
            Work::Mermaid { src, paper } => draw(src, paper),
            Work::Picture(path) => decode(path),
            Work::Sharp(..) => Err("不是新的圖".into()),
        }
    }
}

struct Job {
    key: String,
    work: Work,
}

/// 一個控制器的主預覽（-1）或分割格子。
pub type PreviewOwner = (usize, i32);
type ReadyCallback = Rc<dyn Fn(&HashSet<PreviewOwner>)>;

#[derive(Default)]
struct Pending {
    jobs: HashMap<String, HashSet<PreviewOwner>>,
}

impl Pending {
    fn forget(&mut self, owner: PreviewOwner) {
        for owners in self.jobs.values_mut() { owners.remove(&owner); }
    }

    fn watch(&mut self, key: String, owner: Option<PreviewOwner>) {
        let owners = self.jobs.entry(key).or_default();
        if let Some(owner) = owner { owners.insert(owner); }
    }

    fn finish(&mut self, key: &str) -> HashSet<PreviewOwner> {
        self.jobs.remove(key).unwrap_or_default()
    }
}

thread_local! {
    static PAPER: RefCell<Paper> = RefCell::new(Paper::default());
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
    /// 背景畫好一張圖之後要做的事（重建預覽）；沒設就不用背景畫
    static ON_READY: RefCell<Option<ReadyCallback>> = RefCell::new(None);
    /// 已經排進背景、還沒畫好的圖
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
    static PREVIEW_OWNER: Cell<Option<PreviewOwner>> = const { Cell::new(None) };
    static WORKER: RefCell<Option<mpsc::Sender<Job>>> = const { RefCell::new(None) };
    static WORKER_FAILED: Cell<bool> = const { Cell::new(false) };
}

/// 系統字型：全程式共用一份，[`warm_up`] 在背景先載入（Windows 字型多，載入要 1 秒左右）
static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

/// 開程式後在背景先載入系統字型——我們畫點陣圖用的、mermaid 量字寬用的（它自己的全域快取）各一份。
/// 不然第一次打開有 mermaid 圖的文件，介面執行緒要等兩次載入（約 2 秒）。載入到一半就要畫圖的話會等它載完，不會載兩次
pub fn warm_up() {
    let _ = std::thread::Builder::new().name("diagram-fonts".into()).spawn(|| {
        let t = std::time::Instant::now();
        let _ = fonts();
        let _ = render_with_options("flowchart LR\n  A --> B", RenderOptions { theme: theme(&Paper::default()), ..RenderOptions::default() });
        if crate::perf::verbose() {
            eprintln!("背景載入畫圖字型：{:?}；流程圖字型：{}", t.elapsed(), font_report());
        }
    });
}

fn rgb(c: slint::Color) -> [u8; 3] {
    [c.red(), c.green(), c.blue()]
}

/// 把畫好的圖都丟掉（視窗藏起來時）
pub fn release() {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.map = HashMap::new();
        c.pixels = 0;
    });
}

/// 換紙張：記下前景、預覽區的底色、調色盤（之後畫的圖跟著變；快取的 key 含顏色，舊的自然用不到）。
/// 有變回傳 true，呼叫端要重建預覽
pub fn set_paper(fg: slint::Color, bg: slint::Color, accents: &[slint::Color]) -> bool {
    let new = Paper { fg: rgb(fg), bg: rgb(bg), accents: accents.iter().map(|&c| rgb(c)).collect() };
    PAPER.with(|p| {
        let changed = *p.borrow() != new;
        *p.borrow_mut() = new;
        changed
    })
}

fn key_of(src: &str) -> (String, Paper) {
    let paper = PAPER.with(|p| p.borrow().clone());
    (format!("{:?}{:?}{:?}|{src}", paper.fg, paper.bg, paper.accents), paper)
}

/// 新的一輪預覽開始（之後查到的圖算「正在用」，快取滿了也不丟）
pub fn new_pass() {
    CACHE.with(|c| c.borrow_mut().pass += 1);
}

/// 畫一張 mermaid 圖（當場畫）；語法錯誤、畫不出來時回傳原因
pub fn render(src: &str) -> Result<Diagram, String> {
    let (key, paper) = key_of(src);
    if let Some(hit) = CACHE.with(|c| c.borrow_mut().get(&key)) {
        return hit;
    }
    let out = draw(src, &paper).map(Raw::into_diagram);
    CACHE.with(|c| c.borrow_mut().insert(key, out.clone()));
    out
}

/// 背景畫好之後要做什麼（預覽重建）。設了之後 [`render_later`] 才會用背景執行緒
pub fn set_on_ready(f: impl Fn(&HashSet<PreviewOwner>) + 'static) {
    ON_READY.with(|r| *r.borrow_mut() = Some(Rc::new(f)));
}

/// 這個預覽不再等待舊一輪的結果；別格使用同一張圖時仍要保留通知。
pub fn forget_preview(owner: PreviewOwner) {
    PENDING.with(|p| p.borrow_mut().forget(owner));
}

/// 建立預覽時記下它等待哪些背景圖；同一個工作可以被多個預覽使用。
pub fn in_preview<T>(owner: PreviewOwner, f: impl FnOnce() -> T) -> T {
    forget_preview(owner);
    in_preview_more(owner, f)
}

/// 同 [`in_preview`]，但保留這個預覽已經在等的圖（長文件分段建立時用）
pub fn in_preview_more<T>(owner: PreviewOwner, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<PreviewOwner>);
    impl Drop for Restore {
        fn drop(&mut self) { PREVIEW_OWNER.with(|o| o.set(self.0)); }
    }
    let previous = PREVIEW_OWNER.with(|o| o.replace(Some(owner)));
    let _restore = Restore(previous);
    f()
}

/// 預覽用：畫過就回傳圖；還沒畫過就排進背景執行緒，先回 `None`（畫好會呼叫 [`set_on_ready`] 設的函式）。
/// 沒設 `set_on_ready`（截圖、測試）或開不了執行緒，就當場畫
pub fn render_later(src: &str) -> Option<Result<Diagram, String>> {
    let (key, paper) = key_of(src);
    later(key, Work::Mermaid { src: src.to_string(), paper })
}

/// 快取有就用；沒有就排進背景執行緒（沒設 `set_on_ready`、開不了執行緒就當場做）
fn later(key: String, work: Work) -> Option<Result<Diagram, String>> {
    if let Some(hit) = CACHE.with(|c| c.borrow_mut().get(&key)) {
        return Some(hit);
    }
    let now = |key: String, work: Work| {
        let out = work.run().map(Raw::into_diagram);
        CACHE.with(|c| c.borrow_mut().insert(key, out.clone()));
        Some(out)
    };
    if ON_READY.with(|r| r.borrow().is_none()) || WORKER_FAILED.with(Cell::get) {
        return now(key, work);
    }
    let owner = PREVIEW_OWNER.with(Cell::get);
    if PENDING.with(|p| p.borrow().jobs.contains_key(&key)) {
        PENDING.with(|p| p.borrow_mut().watch(key, owner));
        return None;
    }
    if let Err(job) = send(Job { key: key.clone(), work }) {
        WORKER_FAILED.with(|f| f.set(true));
        return now(job.key, job.work);
    }
    PENDING.with(|p| p.borrow_mut().watch(key, owner));
    None
}

/// 文件裡的圖片檔（`![](相對路徑)`）：跟 mermaid 圖共用快取與背景執行緒，檔案改過（修改時間、大小變了）就重新解碼
pub fn picture_later(path: &Path) -> Option<Result<Diagram, String>> {
    let Ok(meta) = std::fs::metadata(path) else { return Some(Err(crate::i18n::t(crate::i18n::Key::ImageMissing).into())) };
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    later(format!("pic|{}|{mtime}|{}", path.display(), meta.len()), Work::Picture(path.to_path_buf()))
}

/// 介面語言換了
pub fn forget_errors() { CACHE.with(|c| c.borrow_mut().drop_errors()); }

/// 交給背景執行緒（第一次才開）；開不了就把工作還回來
fn send(job: Job) -> Result<(), Job> {
    WORKER.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let spawned = std::thread::Builder::new().name("diagram".into()).spawn(move || {
                for job in rx {
                    if let Work::Sharp(tree, want) = &job.work {
                        let ((out, took), want, key) = (sharp::run(tree, want), want.clone(), job.key);
                        let _ = slint::invoke_from_event_loop(move || sharp::done(key, want, out, took));
                        continue;
                    }
                    let out = job.work.run();
                    let key = job.key;
                    let _ = slint::invoke_from_event_loop(move || finish(key, out));
                }
            });
            if spawned.is_err() {
                return Err(job);
            }
            *w = Some(tx);
        }
        match w.as_ref() {
            Some(tx) => tx.send(job).map_err(|e| e.0),
            None => Err(job),
        }
    })
}

/// 背景畫好一張（回到介面執行緒）：放進快取、請預覽重建
fn finish(key: String, out: Result<Raw, String>) {
    sharp::note_loaded(key.starts_with("pic|"));
    i_slint_core::wheel_timing::background(if key.starts_with("pic|") { "picture" } else { "diagram" });
    let owners = PENDING.with(|p| p.borrow_mut().finish(&key));
    CACHE.with(|c| c.borrow_mut().insert(key, out.map(Raw::into_diagram)));
    if owners.is_empty() { return; }
    if let Some(f) = ON_READY.with(|r| r.borrow().clone()) {
        f(&owners);
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// a 往 b 混：t＝0 是 a、1 是 b
fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> String {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    hex([m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])])
}

/// 前景往底色混：t＝0 是前景、1 是底色
fn mix(p: &Paper, t: f32) -> String {
    blend(p.fg, p.bg, t)
}

/// 圖裡的字實際會用哪個字型：`font_family()` 列的每個名稱在這台機器上有沒有、對到哪一個字型檔裡的哪個字面。
/// 設 `MDVIEW_PERF=1` 開程式，會跟「背景載入畫圖字型」一起印出來（Windows 上確認用的是不是微軟正黑體）
pub(crate) fn font_report() -> String {
    use usvg::fontdb::{Family, Query};
    let db = fonts();
    let mut lines = Vec::new();
    for name in font_family().split(',').map(|n| n.trim().trim_matches('"')) {
        let q = if name == "sans-serif" { Family::SansSerif } else { Family::Name(name) };
        let found = db.query(&Query { families: &[q], ..Query::default() }).and_then(|id| db.face(id));
        lines.push(match found {
            Some(f) => format!("{name} → {}（{}）", f.post_script_name, f.families.first().map_or("", |(n, _)| n.as_str())),
            None => format!("{name} → 沒有"),
        });
    }
    lines.join("；")
}

/// 系統的中文字型（圖裡的字要量寬度、也要畫得出中文）
fn font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "\"PingFang TC\", \"Heiti TC\", \"Helvetica Neue\", sans-serif"
    } else if cfg!(windows) {
        "\"Microsoft JhengHei UI\", \"Microsoft JhengHei\", \"Segoe UI\", sans-serif"
    } else {
        "\"Noto Sans CJK TC\", \"Noto Sans TC\", sans-serif"
    }
}

/// 照紙張配色：底色就是預覽區、字是前景，框線、連線、群組底色從前景往底色淡
fn theme(p: &Paper) -> Theme {
    let dark = (p.bg[0] as u32 + p.bg[1] as u32 + p.bg[2] as u32) < 3 * 128;
    let mut t = if dark { Theme::dark() } else { Theme::modern() };
    t.font_family = font_family().to_string();
    let (fg, bg) = (hex(p.fg), hex(p.bg));
    t.background = bg.clone();
    t.text_color = fg.clone();
    t.primary_text_color = fg.clone();
    t.primary_color = mix(p, 0.93);
    t.primary_border_color = mix(p, 0.55);
    t.secondary_color = mix(p, 0.86);
    t.tertiary_color = bg.clone();
    t.line_color = mix(p, 0.4);
    t.edge_label_background = bg.clone();
    t.cluster_background = mix(p, 0.96);
    t.cluster_border = mix(p, 0.7);
    t.sequence_actor_fill = mix(p, 0.93);
    t.sequence_actor_border = mix(p, 0.55);
    t.sequence_actor_line = mix(p, 0.4);
    t.sequence_activation_fill = mix(p, 0.86);
    t.sequence_activation_border = mix(p, 0.55);
    t.pie_title_text_color = fg.clone();
    t.pie_section_text_color = fg.clone();
    t.pie_legend_text_color = fg;
    t.pie_stroke_color = mix(p, 0.3);
    t.pie_outer_stroke_color = mix(p, 0.7);
    t
}

pub(crate) fn fonts() -> Arc<usvg::fontdb::Database> {
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// (缺的字, 已經用過的字型) → 替代字型
type FallbackKey = (char, Vec<usvg::fontdb::ID>);

/// 缺字（例如正黑體沒有的 ✓、✗）時改用哪個字型，查過就記住。usvg 預設每次都把所有系統字型翻一遍，
/// 一張圖裡同一個符號出現幾十次就要翻幾十遍
static FALLBACK: OnceLock<Mutex<HashMap<FallbackKey, Option<usvg::fontdb::ID>>>> = OnceLock::new();

pub(crate) fn cached_fallback() -> usvg::FallbackSelectionFn<'static> {
    let find = usvg::FontResolver::default_fallback_selector();
    Box::new(move |c, used, db| {
        let key = (c, used.to_vec());
        let cache = FALLBACK.get_or_init(Default::default);
        if let Some(hit) = cache.lock().ok().and_then(|m| m.get(&key).copied()) {
            return hit;
        }
        let found = find(c, used, db);
        if let Ok(mut m) = cache.lock() {
            m.insert(key, found);
        }
        found
    })
}

/// mermaid 排版成 SVG 文字
fn layout_svg(src: &str, paper: &Paper) -> Result<String, String> {
    let mut opts = RenderOptions { theme: theme(paper), ..RenderOptions::default() };
    // 心智圖：分支用調色盤的顏色（淡淡的底、原色的線），中心用前景色
    if !paper.accents.is_empty() {
        let mm = &mut opts.layout.mindmap;
        mm.section_colors = paper.accents.iter().map(|&a| blend(a, paper.bg, 0.72)).collect();
        mm.section_line_colors = paper.accents.iter().map(|&a| hex(a)).collect();
        mm.section_label_colors = paper.accents.iter().map(|_| hex(paper.fg)).collect();
        mm.root_fill = Some(hex(paper.fg));
        mm.root_text = Some(hex(paper.bg));
    }
    render_with_options(src, opts).map_err(|e| format!("{e}"))
}

/// 解析 SVG（文字在這裡就轉成路徑了：沒有字型微調〔hinting〕，`text-rendering` 只剩開關反鋸齒，見 [`font_report`]）。`tune` 可以改解析選項（量測用）
fn parse_svg(svg: &str, tune: impl FnOnce(&mut usvg::Options)) -> Result<usvg::Tree, String> {
    let mut opt = usvg::Options { font_family: "sans-serif".into(), ..Default::default() };
    opt.fontdb = fonts();
    opt.font_resolver.select_fallback = cached_fallback();
    tune(&mut opt);
    usvg::Tree::from_str(svg, &opt).map_err(|e| format!("SVG：{e}"))
}

/// 排版＋畫成點陣圖（不碰 Slint 的東西，背景執行緒也能用）
fn draw(src: &str, paper: &Paper) -> Result<Raw, String> {
    let svg = layout_svg(src, paper)?;
    let tree = parse_svg(&svg, |_| {})?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w >= 1.0 && h >= 1.0) {
        return Err(crate::i18n::t(crate::i18n::Key::ImageEmpty).into());
    }
    let scale = SCALE.min((MAX_PIXELS / (w * h)).sqrt());
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let buf = sharp::render_into(&tree, tiny_skia::Transform::from_scale(scale, scale), pw, ph)?;
    let tree_cost = sharp::tree_cost(&tree);
    Ok(Raw { buf, w, h, tree: Some(Arc::new(tree)), tree_cost })
}

/// 匯出用：照淺色紙張（白底）把 mermaid 畫成獨立的 SVG 文字，傳回（SVG, 寬, 高）。
/// 圖裡的字在這裡就轉成路徑（用的是預覽同一組字型），所以不管在哪台電腦、哪個瀏覽器打開，字型和字寬都不會跑掉，列印也清楚。
/// 不碰預覽的快取和紙張設定，背景執行緒也能用
pub fn export_svg(src: &str) -> Result<(String, f32, f32), String> {
    let accents = [[0xa9, 0x71, 0x4b], [0xb9, 0x6a, 0x5e], [0x7e, 0x8a, 0x57], [0xc2, 0x91, 0x3a], [0x7f, 0x9b, 0x8a], [0x96, 0x63, 0x7e], [0x8d, 0x8a, 0x82], [0x57, 0x53, 0x4a]];
    let paper = Paper { fg: [0x35, 0x32, 0x2c], bg: [0xff, 0xff, 0xff], accents: accents.to_vec() };
    let tree = parse_svg(&layout_svg(src, &paper)?, |_| {})?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w >= 1.0 && h >= 1.0) {
        return Err(crate::i18n::t(crate::i18n::Key::ImageEmpty).into());
    }
    Ok((tree.to_string(&usvg::WriteOptions::default()), w, h))
}

/// 解碼圖片檔（PNG、JPEG、GIF、WebP、BMP）成預乘 alpha 的點陣圖；顯示大小＝原始像素，太大的先縮小
fn decode(path: &Path) -> Result<Raw, String> {
    let img = image::open(path).map_err(|e| crate::i18n::f(crate::i18n::Key::ImageUnreadable, &[&e]))?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    if !(w >= 1.0 && h >= 1.0) {
        return Err(crate::i18n::t(crate::i18n::Key::ImageEmpty).into());
    }
    let img = if w * h > MAX_PIXELS {
        let s = (MAX_PIXELS / (w * h)).sqrt();
        img.resize((w * s) as u32, (h * s) as u32, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = img.into_rgba8();
    for p in rgba.pixels_mut() {
        let a = u16::from(p[3]);
        if a < 255 {
            for c in &mut p.0[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
    Ok(Raw { buf, w, h, tree: None, tree_cost: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_background_result_does_not_refresh_current_preview() {
        let mut pending = Pending::default();
        let main = (1, -1);
        let pane = (1, 7);
        pending.watch("舊圖".into(), Some(main));
        pending.watch("共用圖".into(), Some(main));
        pending.watch("共用圖".into(), Some(pane));
        pending.forget(main);
        pending.watch("新圖".into(), Some(main));
        assert!(pending.finish("舊圖").is_empty());
        assert_eq!(pending.finish("共用圖"), HashSet::from([pane]));
        assert_eq!(pending.finish("新圖"), HashSet::from([main]));
    }

    #[test]
    fn flowchart_and_mindmap_render_to_images() {
        for src in ["flowchart LR\n  A[開始] --> B{要不要}\n  B -->|要| C[做]\n  B -->|不要| D[休息]", "mindmap\n  root((專案))\n    設計\n      草圖\n    開發"] {
            let d = render(src).unwrap_or_else(|e| panic!("{src}: {e}"));
            assert!(d.w > 20.0 && d.h > 20.0, "{src}: {}x{}", d.w, d.h);
            assert!(d.image.size().width >= d.w as u32, "兩倍解析度");
        }
    }

    #[test]
    fn bad_syntax_is_an_error_and_cached() {
        let e = render("這不是 mermaid").err();
        assert!(e.is_some());
        assert_eq!(render("這不是 mermaid").err(), e);
    }

    #[test]
    fn missing_symbols_do_not_reread_every_font() {
        // 正黑體沒有 ✓、✗：以前每個字都把系統字型整個翻一遍、每排一段字重讀一次字型檔，這種圖一張要好幾秒
        let mut src = String::from("mindmap\n  root((測試大綱))\n");
        for i in 0..12 {
            src.push_str(&format!("    n{i}[\"✓ HOME-{i:02} 第一層項目文字\"]\n"));
            for j in 0..3 {
                src.push_str(&format!("      n{i}x{j}[\"✗ B0{j}-{i} 第二層項目文字（範例）\"]\n"));
            }
        }
        let _ = fonts();
        let t = std::time::Instant::now();
        let d = render(&src).unwrap();
        assert!(d.w > 100.0 && d.h > 100.0);
        assert!(t.elapsed() < std::time::Duration::from_secs(4), "畫一張 48 個節點的心智圖花了 {:?}", t.elapsed());
    }

    #[test]
    fn without_a_ready_callback_render_later_draws_right_away() {
        assert!(render_later("flowchart LR\n  甲 --> 乙").is_some_and(|r| r.is_ok()));
    }

    fn img(px: u32) -> Result<Diagram, String> {
        Ok(Diagram { image: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(px, 1)), w: 1.0, h: 1.0, tree: None, tree_cost: 0 })
    }

    #[test]
    fn cache_drops_old_diagrams_but_keeps_the_ones_on_screen() {
        let mut c = Cache { budget: 30, ..Cache::default() };
        c.pass = 1;
        for k in ["a", "b", "c", "d"] {
            c.insert(k.into(), img(10));
        }
        // 這一輪都在用：超過也不丟（不然預覽重建又要重畫，一直循環）
        assert_eq!(c.map.len(), 4);
        c.pass = 2;
        assert!(c.get("d").is_some());
        c.insert("e".into(), img(10));
        let mut left: Vec<&str> = c.map.keys().map(String::as_str).collect();
        left.sort();
        assert_eq!(left, ["c", "d", "e"]);
        assert_eq!(c.pixels, 30);
    }

    #[test]
    fn paper_change_is_reported_once() {
        let (fg, bg) = (slint::Color::from_rgb_u8(1, 2, 3), slint::Color::from_rgb_u8(250, 250, 250));
        set_paper(fg, bg, &[]);
        assert!(!set_paper(fg, bg, &[]));
        assert!(set_paper(fg, bg, &[fg]));
    }
}
