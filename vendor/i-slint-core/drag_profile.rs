//! 拖曳基準專用探針；正式版沒有編入。
use std::cell::Cell;
use std::time::Instant;

std::thread_local! {
    static TOTALS: Cell<[u64; 4]> = const { Cell::new([0; 4]) };
}

/// 開啟一段計時；編譯此功能後仍須設定環境變數。
pub fn scope(index: usize) -> Option<Scope> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ENABLED
        .get_or_init(|| std::env::var_os("MDVIEW_DRAG_PROFILE").is_some())
        .then(|| Scope { index, start: Instant::now() })
}

/// 計時區段。
pub struct Scope {
    index: usize,
    start: Instant,
}

impl Drop for Scope {
    fn drop(&mut self) {
        TOTALS.with(|v| {
            let mut a = v.get();
            a[self.index] += self.start.elapsed().as_nanos() as u64;
            v.set(a);
        });
    }
}

/// 清除本執行緒的計數。
pub fn reset() {
    TOTALS.with(|v| v.set([0; 4]));
}

/// 取得本執行緒的奈秒數：估髒區、文字布局、字形、圖片。各項可能互相重疊。
pub fn read() -> [u64; 4] {
    TOTALS.with(Cell::get)
}
