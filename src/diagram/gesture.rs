//! 預覽裡的流程圖用滾輪就地放大縮小（不用點開大圖檢視）。
//!
//! 問題：預覽是一頁很長的文章，使用者用滾輪捲頁面，流程圖剛好經過滑鼠底下時不能卡住（突然變成縮放圖、頁面不動）。
//! 解法：「這一串滾輪是在圖上開始的」才縮放。畫面端（`diagrambox.slint`）每當圖在畫面上的位置改變（＝頁面在捲）就叫 [`page_moved`]，
//! 這裡記下時間；滾輪事件進來時，離上一次頁面捲動不到 [`PAGE_HOLD`] 就當成同一串，交給頁面。
//!
//! 判斷（[`wheel`]，純函式，時間由呼叫端給）：
//! 1. 橫向（|dx| 比 |dy| 大，或按著 Shift）：圖放大時左右移動圖，沒放大交給頁面
//! 2. 上一次頁面捲動不到 [`PAGE_HOLD`]：交給頁面
//! 3. 往縮小方向、已經是最小（[`MIN_ZOOM`]，剛好符合欄寬的原本大小）：交給頁面
//! 4. 往放大方向、已經是最大（[`MAX_ZOOM`]）：吃掉，不捲頁面
//! 5. 其他：以滑鼠為中心縮放（[`zoom_about`]），一格（[`NOTCH`]）乘 [`NOTCH_FACTOR`]
//!
//! 座標：圖的「框」（顯示寬 `w`×高 `h`，邏輯像素）裡面放著放大 `z` 倍的內容，內容左上角相對框的位置是 `(x, y)`（≤ 0），
//! 內容永遠蓋滿框（[`clamp_pan`]）。放大後字的清晰度由 `sharp.rs` 照實際像素重畫。

use std::cell::RefCell;
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use crate::{AppWindow, DiagramView, DvWheel, DvZoom};

/// 最小倍率：剛好符合欄寬的原本大小
pub const MIN_ZOOM: f32 = 1.0;
/// 最大倍率（400%）
pub const MAX_ZOOM: f32 = 4.0;
/// 頁面捲動之後多久之內的滾輪都當成同一串（交給頁面）。停手超過這麼久才在圖上滾才算縮放。
/// 為什麼是 800 ms：Slint 的 `Flickable` 在每次捲動後 800 ms 內（滑鼠移動不到 2 px）會自己攔截滾輪、不給子元件
/// （vendor/i-slint-core/items/flickable.rs 的 `SCROLL_FILTER_DURATION`），這段時間圖根本收不到滾輪，
/// 所以門檻取跟它一樣；更短也沒有意義。Slint 那個常數改值（例如升級 Slint）時，這裡要跟著改。
pub const PAGE_HOLD: Duration = Duration::from_millis(800);
/// 一個滾輪格的 delta（winit 一格約 60，見 app/zoom.rs 的 `WHEEL_NOTCH`）；高解析滾輪、觸控板的 delta 比較小，照比例累進
pub const NOTCH: f32 = 60.0;
/// 一格放大幾倍（往下滾縮小就除以它）
pub const NOTCH_FACTOR: f32 = 1.25;
/// 縮到這個倍率以下就吸附回 100%（避免浮點誤差留下 1.003 倍）
const SNAP: f32 = 1.005;

/// 一張圖現在的放大狀態
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub z: f32,
    pub x: f32,
    pub y: f32,
}

impl View {
    pub const HOME: View = View { z: MIN_ZOOM, x: 0.0, y: 0.0 };
}

impl From<DvZoom> for View {
    fn from(v: DvZoom) -> Self {
        View { z: v.z, x: v.x, y: v.y }
    }
}

impl From<View> for DvZoom {
    fn from(v: View) -> Self {
        DvZoom { z: v.z, x: v.x, y: v.y }
    }
}

/// 這一串滾輪該誰處理
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wheel {
    /// 交給頁面捲動
    Page,
    /// 圖吃掉了（不捲頁面），圖變成這樣（可能沒變，例如已經放到最大）
    Used(View),
}

/// 記頁面最後一次捲動的時間
#[derive(Default)]
pub struct Gate {
    last_page: Option<Instant>,
}

impl Gate {
    pub fn page_moved(&mut self, now: Instant) {
        self.last_page = Some(now);
    }

    /// 頁面是不是剛捲過（這一串滾輪算頁面的）
    pub fn page_is_scrolling(&self, now: Instant) -> bool {
        self.last_page.is_some_and(|t| now.saturating_duration_since(t) < PAGE_HOLD)
    }
}

/// 內容蓋滿框：`x` 在 `[w - w·z, 0]`，`y` 在 `[h - h·z, 0]`，倍率夾在 [`MIN_ZOOM`]～[`MAX_ZOOM`]
pub fn clamp_pan(v: View, w: f32, h: f32) -> View {
    let z = if v.z.is_finite() { v.z.clamp(MIN_ZOOM, MAX_ZOOM) } else { MIN_ZOOM };
    let lo = |size: f32| (size * (1.0 - z)).min(0.0);
    let x = if v.x.is_finite() { v.x.clamp(lo(w), 0.0) } else { 0.0 };
    let y = if v.y.is_finite() { v.y.clamp(lo(h), 0.0) } else { 0.0 };
    View { z, x, y }
}

/// 縮放到 `new_z`，框裡 `(mx, my)` 底下那一點留在原地
pub fn zoom_about(v: View, new_z: f32, mx: f32, my: f32, w: f32, h: f32) -> View {
    let nz = new_z.clamp(MIN_ZOOM, MAX_ZOOM);
    // 滑鼠底下是內容的哪一點（內容原本大小的座標）
    let (cx, cy) = ((mx - v.x) / v.z, (my - v.y) / v.z);
    clamp_pan(View { z: nz, x: mx - cx * nz, y: my - cy * nz }, w, h)
}

/// 拖曳：從 `start` 開始，滑鼠移動了 `(dx, dy)`，圖跟著動、不能拖出邊界
pub fn drag(start: View, dx: f32, dy: f32, w: f32, h: f32) -> View {
    clamp_pan(View { z: start.z, x: start.x + dx, y: start.y + dy }, w, h)
}

/// 滾輪一次的 delta 換成倍率：一格（[`NOTCH`]）乘 [`NOTCH_FACTOR`]，往上（delta > 0）放大
fn factor_of(delta: f32) -> f32 {
    NOTCH_FACTOR.powf(delta / NOTCH)
}

/// 一次滾輪事件：`d`＝(delta-x, delta-y)，`m`＝滑鼠在框裡的位置，`size`＝框的大小。`now` 由呼叫端給（測試用）
pub fn wheel(gate: &Gate, now: Instant, v: View, d: (f32, f32), shift: bool, m: (f32, f32), size: (f32, f32)) -> Wheel {
    let (dx, dy) = d;
    let (w, h) = size;
    if !(v.z.is_finite() && w > 0.0 && h > 0.0 && dx.is_finite() && dy.is_finite()) {
        return Wheel::Page;
    }
    let v = clamp_pan(v, w, h);
    // 1. 橫向：放大時拿來左右移動圖，沒放大交給頁面
    let horizontal = shift || dx.abs() > dy.abs();
    if horizontal {
        let amount = if dx != 0.0 { dx } else { dy };
        if v.z > MIN_ZOOM && amount != 0.0 && !gate.page_is_scrolling(now) {
            return Wheel::Used(clamp_pan(View { x: v.x + amount, ..v }, w, h));
        }
        return Wheel::Page;
    }
    if dy == 0.0 {
        return Wheel::Page;
    }
    // 2. 頁面剛捲過：同一串，交給頁面（圖剛好經過滑鼠底下也不卡住）
    if gate.page_is_scrolling(now) {
        return Wheel::Page;
    }
    let zoom_in = dy > 0.0;
    // 3. 已經最小還往縮小：交給頁面（一路捲過去）
    if !zoom_in && v.z <= MIN_ZOOM {
        return Wheel::Page;
    }
    // 4. 已經最大還往放大：吃掉
    if zoom_in && v.z >= MAX_ZOOM {
        return Wheel::Used(v);
    }
    // 5. 以滑鼠為中心縮放
    let mut nz = (v.z * factor_of(dy)).clamp(MIN_ZOOM, MAX_ZOOM);
    if nz < SNAP {
        nz = MIN_ZOOM;
    }
    Wheel::Used(zoom_about(v, nz, m.0, m.1, w, h))
}

thread_local! {
    static GATE: RefCell<Gate> = RefCell::new(Gate::default());
}

/// 接上畫面：`DiagramView.wheel`／`drag`／`page-moved` 由這裡回答
pub fn attach(ui: &AppWindow) {
    let g = ui.global::<DiagramView>();
    g.on_page_moved(|| GATE.with(|g| g.borrow_mut().page_moved(Instant::now())));
    g.on_wheel(|v, dx, dy, shift, mx, my, w, h| {
        let out = GATE.with(|g| wheel(&g.borrow(), Instant::now(), v.into(), (dx, dy), shift, (mx, my), (w, h)));
        match out {
            Wheel::Page => DvWheel { accept: false, view: View::HOME.into() },
            Wheel::Used(view) => DvWheel { accept: true, view: view.into() },
        }
    });
    g.on_drag(|start, dx, dy, w, h| drag(start.into(), dx, dy, w, h).into());
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (600.0, 200.0);
    const MID: (f32, f32) = (300.0, 100.0);

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    fn zoomed(z: f32) -> View {
        View { z, x: -(SIZE.0 * (z - 1.0)) / 2.0, y: -(SIZE.1 * (z - 1.0)) / 2.0 }
    }

    fn go(gate: &Gate, now: Instant, v: View, dy: f32) -> Wheel {
        wheel(gate, now, v, (0.0, dy), false, MID, SIZE)
    }

    // ───── 這串滾輪算捲頁面還是縮放 ─────

    #[test]
    fn wheel_up_on_idle_diagram_zooms_in_about_the_pointer() {
        let t0 = Instant::now();
        let gate = Gate::default();
        let Wheel::Used(v) = wheel(&gate, t0, View::HOME, (0.0, 60.0), false, (100.0, 50.0), SIZE) else { panic!("應該縮放") };
        assert!((v.z - 1.25).abs() < 1e-4, "一格＝×1.25：{v:?}");
        // 滑鼠底下那一點（原本的 (100, 50)）還在原地
        assert!((((100.0 - v.x) / v.z) - 100.0).abs() < 1e-3 && (((50.0 - v.y) / v.z) - 50.0).abs() < 1e-3, "{v:?}");
    }

    #[test]
    fn wheel_right_after_the_page_scrolled_goes_to_the_page() {
        let t0 = Instant::now();
        let mut gate = Gate::default();
        gate.page_moved(t0);
        // 頁面剛捲過（0 ms、799 ms）：往上往下都是頁面的，即使圖已經放大
        for ms in [0, 120, 799] {
            assert_eq!(go(&gate, at(t0, ms), View::HOME, 60.0), Wheel::Page, "{ms} ms 往上");
            assert_eq!(go(&gate, at(t0, ms), zoomed(2.0), -60.0), Wheel::Page, "{ms} ms 往下（已放大）");
            assert_eq!(go(&gate, at(t0, ms), zoomed(2.0), 60.0), Wheel::Page, "{ms} ms 往上（已放大）");
        }
        // 停手超過門檻才算縮放
        assert!(matches!(go(&gate, at(t0, 800), View::HOME, 60.0), Wheel::Used(v) if v.z > 1.0));
        assert!(matches!(go(&gate, at(t0, 900), View::HOME, 60.0), Wheel::Used(v) if v.z > 1.0));
    }

    #[test]
    fn a_continuous_page_scroll_never_zooms_while_the_diagram_passes_under_the_pointer() {
        let t0 = Instant::now();
        let mut gate = Gate::default();
        // 每 16 ms 一個滾輪事件、頁面每一格都動（畫面端每次位置改變就叫 page_moved），連續 2 秒，圖都在滑鼠底下
        for i in 0..125u64 {
            let now = at(t0, i * 16);
            gate.page_moved(now);
            assert_eq!(go(&gate, now, View::HOME, 60.0), Wheel::Page, "第 {i} 個事件");
        }
    }

    #[test]
    fn at_the_smallest_zoom_wheel_down_goes_to_the_page_and_at_the_largest_wheel_up_is_swallowed() {
        let t0 = Instant::now();
        let gate = Gate::default();
        assert_eq!(go(&gate, t0, View::HOME, -60.0), Wheel::Page, "最小還往縮小：交給頁面");
        assert_eq!(go(&gate, t0, View::HOME, -1.0), Wheel::Page, "最小還往縮小（很小一格）：交給頁面");
        let max = zoomed(MAX_ZOOM);
        assert_eq!(go(&gate, t0, max, 60.0), Wheel::Used(max), "最大還往放大：吃掉，圖不變");
        assert!(matches!(go(&gate, t0, max, -60.0), Wheel::Used(v) if v.z < MAX_ZOOM), "最大往縮小：縮小");
        assert!(matches!(go(&gate, t0, View::HOME, 60.0), Wheel::Used(v) if v.z > MIN_ZOOM), "最小往放大：放大");
    }

    #[test]
    fn zooming_out_stops_at_100_percent_and_the_next_notch_scrolls_the_page() {
        let t0 = Instant::now();
        let gate = Gate::default();
        let mut v = zoomed(1.2);
        let Wheel::Used(next) = go(&gate, t0, v, -60.0) else { panic!("1.2 倍還在縮小") };
        v = next;
        assert_eq!(v, View::HOME, "縮到底：吸附回 100%、位置歸零：{v:?}");
        assert_eq!(go(&gate, t0, v, -60.0), Wheel::Page);
    }

    #[test]
    fn zoom_steps_are_clamped_to_the_limits_and_proportional_to_delta() {
        let t0 = Instant::now();
        let gate = Gate::default();
        let mut v = View::HOME;
        let mut steps = 0;
        while let Wheel::Used(n) = go(&gate, t0, v, 60.0) {
            if n == v {
                break;
            }
            v = n;
            steps += 1;
            assert!(steps < 50);
        }
        assert_eq!(v.z, MAX_ZOOM);
        assert_eq!(steps, 7, "1.25^7 ≈ 4.77 → 7 格到 400%");
        // 細的滾輪（高解析滾輪、觸控板）delta 比較小，倍率照比例走
        let Wheel::Used(a) = go(&gate, t0, View::HOME, 12.0) else { panic!() };
        assert!((a.z - 1.25f32.powf(0.2)).abs() < 1e-4);
        // 一次轉很多也不會超過上限
        let Wheel::Used(b) = go(&gate, t0, View::HOME, 6000.0) else { panic!() };
        assert_eq!(b.z, MAX_ZOOM);
    }

    #[test]
    fn horizontal_scroll_moves_a_zoomed_diagram_and_otherwise_goes_to_the_page() {
        let t0 = Instant::now();
        let gate = Gate::default();
        let h = |v: View, dx: f32, dy: f32, shift: bool| wheel(&gate, t0, v, (dx, dy), shift, MID, SIZE);
        // 沒放大：橫向交給頁面（觸控板左右、Shift＋滾輪）
        assert_eq!(h(View::HOME, 40.0, 0.0, false), Wheel::Page);
        assert_eq!(h(View::HOME, 0.0, 60.0, true), Wheel::Page);
        // 放大：左右移動（delta 正＝內容往右＝x 變大）
        let v = View { z: 2.0, x: -300.0, y: -100.0 };
        assert_eq!(h(v, 40.0, 0.0, false), Wheel::Used(View { z: 2.0, x: -260.0, y: -100.0 }));
        assert_eq!(h(v, 0.0, -40.0, true), Wheel::Used(View { z: 2.0, x: -340.0, y: -100.0 }), "Shift＋滾輪也是左右");
        // 觸控板斜著滑：橫向比較多算橫向，縱向比較多算縮放
        assert!(matches!(h(v, 30.0, 5.0, false), Wheel::Used(n) if n.z == 2.0 && n.x == -270.0));
        assert!(matches!(h(v, 5.0, 30.0, false), Wheel::Used(n) if n.z > 2.0));
        // 移到邊就停在邊上
        assert_eq!(h(View { z: 2.0, x: -10.0, y: 0.0 }, 500.0, 0.0, false), Wheel::Used(View { z: 2.0, x: 0.0, y: 0.0 }));
    }

    #[test]
    fn horizontal_scroll_during_a_page_scroll_goes_to_the_page() {
        let t0 = Instant::now();
        let mut gate = Gate::default();
        gate.page_moved(t0);
        assert_eq!(wheel(&gate, at(t0, 100), zoomed(2.0), (40.0, 0.0), false, MID, SIZE), Wheel::Page);
    }

    #[test]
    fn nonsense_input_goes_to_the_page() {
        let t0 = Instant::now();
        let gate = Gate::default();
        assert_eq!(wheel(&gate, t0, View::HOME, (0.0, 0.0), false, MID, SIZE), Wheel::Page);
        assert_eq!(wheel(&gate, t0, View::HOME, (0.0, f32::NAN), false, MID, SIZE), Wheel::Page);
        assert_eq!(wheel(&gate, t0, View::HOME, (0.0, 60.0), false, MID, (0.0, 0.0)), Wheel::Page);
    }

    // ───── 以滑鼠為中心縮放的座標 ─────

    #[test]
    fn zoom_about_keeps_the_point_under_the_pointer_fixed() {
        let (w, h) = SIZE;
        for (mx, my) in [(300.0, 100.0), (150.0, 40.0), (450.0, 160.0)] {
            for (z0, z1) in [(1.0, 2.0), (1.0, 4.0), (2.0, 3.0)] {
                let v0 = zoom_about(View::HOME, z0, mx, my, w, h);
                let v1 = zoom_about(v0, z1, mx, my, w, h);
                // 內容座標（原本大小）：滑鼠底下那一點，前後一樣
                let before = ((mx - v0.x) / v0.z, (my - v0.y) / v0.z);
                let after = ((mx - v1.x) / v1.z, (my - v1.y) / v1.z);
                assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3, "{mx},{my} {z0}→{z1}：{before:?} vs {after:?}");
            }
        }
        // 200%、以 (150, 50) 為中心：左上角往左上移 (150, 50)
        let v = zoom_about(View::HOME, 2.0, 150.0, 50.0, w, h);
        assert_eq!((v.z, v.x, v.y), (2.0, -150.0, -50.0));
    }

    #[test]
    fn zoom_about_near_the_edge_is_clamped_so_the_content_always_covers_the_frame() {
        let (w, h) = SIZE;
        // 滑鼠在左上角：左上角不動
        assert_eq!(zoom_about(View::HOME, 3.0, 0.0, 0.0, w, h), View { z: 3.0, x: 0.0, y: 0.0 });
        // 滑鼠在右下角：右下角不動
        let v = zoom_about(View::HOME, 3.0, w, h, w, h);
        assert_eq!((v.x, v.y), (-1200.0, -400.0));
        // 縮回 100% 一定回到原位
        assert_eq!(zoom_about(zoomed(3.0), 1.0, 77.0, 33.0, w, h), View::HOME);
        // 滑鼠在框外（容錯）也不會讓內容離開框
        let v = zoom_about(View::HOME, 2.0, -500.0, 900.0, w, h);
        assert!(v.x <= 0.0 && v.x >= -w && v.y <= 0.0 && v.y >= -h, "{v:?}");
    }

    // ───── 拖曳不能拖出邊界 ─────

    #[test]
    fn dragging_moves_the_content_but_never_past_the_edges() {
        let (w, h) = SIZE;
        let start = View { z: 2.0, x: -300.0, y: -100.0 };
        assert_eq!(drag(start, 50.0, -20.0, w, h), View { z: 2.0, x: -250.0, y: -120.0 });
        // 往右下拖太多：停在左上角貼齊
        assert_eq!(drag(start, 5000.0, 5000.0, w, h), View { z: 2.0, x: 0.0, y: 0.0 });
        // 往左上拖太多：停在右下角貼齊（寬 600、200%：x 最小 -600；高 200：y 最小 -200）
        assert_eq!(drag(start, -5000.0, -5000.0, w, h), View { z: 2.0, x: -600.0, y: -200.0 });
        // 400%
        let big = View { z: 4.0, x: -1000.0, y: -300.0 };
        assert_eq!(drag(big, -9999.0, -9999.0, w, h), View { z: 4.0, x: -1800.0, y: -600.0 });
        assert_eq!(drag(big, 9999.0, 9999.0, w, h), View::HOME.with_z(4.0));
        // 沒放大就拖不動
        assert_eq!(drag(View::HOME, 80.0, 30.0, w, h), View::HOME);
        // 不合理的數字：不會產生 NaN
        assert!(drag(start, f32::NAN, 0.0, w, h).x.is_finite());
    }

    impl View {
        fn with_z(self, z: f32) -> View {
            View { z, ..self }
        }
    }

    #[test]
    fn clamp_pan_fixes_bad_values() {
        let (w, h) = SIZE;
        assert_eq!(clamp_pan(View { z: 9.0, x: 10.0, y: 10.0 }, w, h), View { z: 4.0, x: 0.0, y: 0.0 });
        assert_eq!(clamp_pan(View { z: 0.2, x: -50.0, y: -50.0 }, w, h), View::HOME);
        assert_eq!(clamp_pan(View { z: f32::NAN, x: f32::NAN, y: f32::INFINITY }, w, h), View::HOME);
    }

    #[test]
    fn gate_holds_for_exactly_the_threshold() {
        let t0 = Instant::now();
        let mut gate = Gate::default();
        assert!(!gate.page_is_scrolling(t0), "還沒捲過");
        gate.page_moved(t0);
        assert!(gate.page_is_scrolling(at(t0, 799)));
        assert!(!gate.page_is_scrolling(at(t0, 800)));
        assert_eq!(PAGE_HOLD, Duration::from_millis(800));
    }
}
