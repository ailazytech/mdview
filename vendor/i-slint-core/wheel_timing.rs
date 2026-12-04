//! 滾輪期間的繪圖、背景工作與清單高度調整診斷。
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    since: Option<Instant>,
    wheel: Option<Instant>,
    switch: Option<Instant>,
    switch_frames: u64,
    last_layout: HashMap<(i64, i64), (usize, i64, i64, i64)>,
    last_frame: Option<Instant>,
    frames: u64,
    frame_max: Duration,
    gap_max: Duration,
    diagram: u64,
    picture: u64,
    sharp: u64,
    corrections: u64,
    displacement: f64,
}

fn state() -> Option<&'static Mutex<State>> {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    ENABLED.get_or_init(|| std::env::var_os("MDVIEW_TIMING").is_some()).then(|| STATE.get_or_init(|| Mutex::new(State::default())))
}

fn active(s: &State, now: Instant) -> bool {
    s.wheel.is_some_and(|t| now.duration_since(t) <= Duration::from_secs(1))
}

/// 收到滾輪時啟動計數，每秒輸出一次。
pub fn wheel() {
    let Some(state) = state() else { return };
    let now = Instant::now();
    let Ok(mut s) = state.lock() else { return };
    if !active(&s, now) {
        let (switch, switch_frames, last_layout) = (s.switch, s.switch_frames, std::mem::take(&mut s.last_layout));
        *s = State { since: Some(now), wheel: Some(now), switch, switch_frames, last_layout, ..State::default() };
        return;
    }
    if s.since.is_some_and(|t| now.duration_since(t) >= Duration::from_secs(1)) {
        std::eprintln!("滾輪彙總：幀數 {}、最長一幀 {:.2}ms、幀間隔最大 {:.2}ms、背景完成 流程圖 {}／圖片 {}／流程圖重畫 {}、清單高度調整 {} 次／座標累計位移 {:.2}px", s.frames, s.frame_max.as_secs_f64() * 1000.0, s.gap_max.as_secs_f64() * 1000.0, s.diagram, s.picture, s.sharp, s.corrections, s.displacement);
        let (last_frame, switch, switch_frames, last_layout) = (s.last_frame, s.switch, s.switch_frames, std::mem::take(&mut s.last_layout));
        *s = State { since: Some(now), wheel: Some(now), last_frame, switch, switch_frames, last_layout, ..State::default() };
    } else {
        s.wheel = Some(now);
    }
}

/// 繪圖開始時間；未啟用時不讀取時鐘。
pub fn frame_start() -> Option<Instant> { state().map(|_| Instant::now()) }

/// 記錄一幀的耗時與前一幀起點的間隔。
pub fn frame_done(start: Option<Instant>) {
    let (Some(start), Some(state)) = (start, state()) else { return };
    let Ok(mut s) = state.lock() else { return };
    if s.switch.is_some_and(|t| start.checked_duration_since(t).is_some_and(|d| d <= Duration::from_secs(2))) { s.switch_frames += 1; }
    if !active(&s, start) { return; }
    s.frames += 1;
    s.frame_max = s.frame_max.max(start.elapsed());
    if let Some(last) = s.last_frame { s.gap_max = s.gap_max.max(start.duration_since(last)); }
    s.last_frame = Some(start);
}

/// 分頁切換後追蹤清單位置兩秒。
pub fn switch() {
    let Some(state) = state() else { return };
    let Ok(mut s) = state.lock() else { return };
    s.switch = Some(Instant::now());
    s.switch_frames = 0;
    s.last_layout.clear();
}

/// 首列的內容座標與螢幕位置；只記大清單，並標示尺寸以辨認預覽。
pub fn layout(index: usize, row_y: f64, content_y: f64, screen_y: f64, width: f64, height: f64) {
    if width < 300.0 || height < 200.0 { return; }
    let Some(state) = state() else { return };
    let Ok(mut s) = state.lock() else { return };
    let Some(start) = s.switch else { return };
    let elapsed = start.elapsed();
    if elapsed > Duration::from_secs(2) { return; }
    let size = (width as i64, height as i64);
    let position = (index, (row_y * 10.0) as i64, (content_y * 10.0) as i64, (screen_y * 10.0) as i64);
    if s.last_layout.get(&size) == Some(&position) { return; }
    s.last_layout.insert(size, position);
    std::eprintln!("切換後清單 {:.0}ms、第 {} 幀：尺寸 {:.0}×{:.0}、首個可見區塊 {}、區塊 y {:.2}px、content-y {:.2}px、畫面 y {:.2}px", elapsed.as_secs_f64() * 1000.0, s.switch_frames + 1, width, height, index, row_y, content_y, screen_y);
}

/// 背景流程圖、圖片或縮放後重畫完成。
pub fn background(kind: &str) {
    let Some(state) = state() else { return };
    let Ok(mut s) = state.lock() else { return };
    if !active(&s, Instant::now()) { return; }
    match kind { "picture" => s.picture += 1, "sharp" => s.sharp += 1, _ => s.diagram += 1 }
}

/// 記錄虛擬清單重新估算時的座標調整；這不等於畫面內容的實際位移。
pub fn correction(delta: f64) {
    let Some(state) = state() else { return };
    let Ok(mut s) = state.lock() else { return };
    if active(&s, Instant::now()) && delta.abs() > 0.01 {
        s.corrections += 1;
        s.displacement += delta.abs();
    }
}

/// mdview：建系統字型清單花的微秒數（`context.rs` 寫入）
pub static FONT_COLLECTION_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// mdview：啟動時間點的收集函式（應用程式設定）
pub static STARTUP_MARK: std::sync::OnceLock<fn(&'static str)> = std::sync::OnceLock::new();

/// mdview：記一個啟動時間點
pub fn startup_mark(name: &'static str) {
    if let Some(f) = STARTUP_MARK.get() { f(name); }
}
