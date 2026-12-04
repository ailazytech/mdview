//! 視窗和系統匣的圖示：用執行檔裡的圖示資源（`app.rc`），Windows 依要的大小挑 `icon.ico` 裡對的那一張。

/// `app.rc` 裡的編號
pub const RESOURCE: u16 = 1;

/// 96 DPI 時 `size` 像素的圖示，在目前系統 DPI 下是幾像素
pub fn scaled(size: u32) -> u32 {
    #[link(name = "user32")]
    extern "system" { fn GetDpiForSystem() -> u32; }
    // SAFETY：沒有參數、只回傳一個數字
    let dpi = unsafe { GetDpiForSystem() }.max(96);
    (size * dpi + 48) / 96
}
