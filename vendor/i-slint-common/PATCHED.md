# 修改過的 i-slint-common 1.18.1

`styled_text.rs` 的 `Style` 新增 `Background`，並讓 `parse_interpolated` 讀取內部用的 `<mark color="#rrggbb">`。這讓預覽把色碼傳給文字排版，而不改變原始 Markdown。

升級 Slint 時，從新版 crate 重建這個 vendor 目錄，再重套 `Style::Background` 與 `<mark color>` 解析及收尾處理；同步重套 `i-slint-core/PATCHED.md` 的繪圖改動，檢查上游是否已有等價功能及標記衝突。
