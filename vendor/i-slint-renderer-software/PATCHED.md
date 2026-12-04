# 修改過的 i-slint-renderer-software 1.18.1

來源：crates.io 的 `i-slint-renderer-software` 1.18.1，含假斜體修正（`lib.rs` 的 `draw_glyph_run`、`fonts/vectorfont.rs`）與下方僅供量測的探針。

原因：軟體繪圖的 `draw_glyph_run` 把 fontique 的 `synthesis`（假斜體的傾斜角）整個忽略，
所以 Markdown 的 `*斜體*` 在沒有斜體字面的字型（中文字型幾乎都沒有，PingFang、Songti、微軟正黑體…）上完全看不出來。
修正：字型沒有斜體字面、而文字要斜體時，`synthesis.skew()` 會給一個角度（約 14 度），
用 swash 的 `Render::transform` 把字形傾斜（字形快取鍵也加上角度）。中英文、任何字型都一樣斜。

**之後**：上游已修，會隨 Slint 1.19.0 發布（CHANGELOG：`Fixed font-italic for fonts without an italic face, such as most CJK fonts`，#10178、#8788；2026-11-05 查 1.19.0 還沒發布）。升到 1.19 後，評估是否仍需要下方量測探針，再決定是否刪掉這個資料夾和根目錄 `Cargo.toml` 的對應 `[patch.crates-io]` 項目。

## 拖曳量測探針

`drag-profile` 功能只供離屏基準使用：`lib.rs` 分別計量髒區、字形及圖片處理，計數器在 `i-slint-core/drag_profile.rs`。需同時編譯該功能並設定 `MDVIEW_DRAG_PROFILE`，由離屏基準印出每步資料；正式版未啟用這個功能。升級 Slint 時若仍要量測，需一併移植兩個 vendor 的探針及 Cargo 功能。
