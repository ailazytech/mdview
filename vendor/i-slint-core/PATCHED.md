# 修改過的 i-slint-core 1.18.1

來源：crates.io 的 `i-slint-core` 1.18.1。`items/text.rs` 修改 `StyledTextItem::input_event`（下面第一段）與
`StyledTextItem` 的 `font_request`（行距）；`textlayout/sharedparley/` 的繪圖與排版修改見文末。

原因：`StyledText`（格式化文字）本身不能選取，而且不管滑鼠在不在連結上都把事件吃掉，
放在它底下的元件（TouchArea、TextInput）完全收不到滑鼠。
預覽要能拖曳選取文字：每段在 `StyledText` 底下墊一個文字透明的唯讀 `TextInput`（同樣的純文字、字型、字級、換行），
選取的底色由 `TextInput` 畫、字由上面的 `StyledText` 畫。

修正：只有滑鼠在連結上時 `StyledText` 才接事件（游標變手指、放開時觸發 `link-clicked`），
其他位置回 `EventIgnored`，事件往下交給底下的元件。

## 行距

`StyledText` 沒有 `line-height-factor` 屬性（`Text`、`TextInput` 有），字型請求寫死行距 1.0，
所以預覽的內文永遠是字型原本的行高，跟用了設定行距的編輯器差很多。
加屬性要連編譯器一起改，所以改成借 `default-font-family`：寫成「字型名稱@行距」（例如 `Noto Serif TC@1.6`，
只要行距就寫 `@1.6`），`font_request` 拆開，行距交給排版；沒有 `@` 或解析不出來就照原本的 1.0。

**之後**（2026-11-05 查 Slint master，1.19.0 還沒發布）：選取方面，上游的 `StyledText` 新增了 `selectable`，但非連結的位置仍然會吃掉事件，所以要把預覽改成 `selectable: true` 才能拿掉這段修改（先確認軟體繪圖下可用，它的條件是 `text_has_parley_layout`）。行距方面，上游還沒有屬性，升 1.19 時要把 `font_request` 的修改重新套上，所以這個資料夾和根目錄 `Cargo.toml` 的對應 `[patch.crates-io]` 項目先留著。
等上游也有行距屬性，才能整個刪掉，預覽改回只用 `StyledText`、行距改用正式的屬性。

## 行內螢光底色

`textlayout/sharedparley/shaping.rs` 收集 `Style::Background` 的區間與色彩；`draw.rs` 的水平範圍沿用 Parley 選取幾何，垂直範圍依每行基線、上升與下降高度加少量內距，並限制於行框內，避免多行底色連成一片。此做法保留連字、雙向文字及縮放座標，原本的行內程式碼膠囊畫法保留。升級 Slint 時需配合 `i-slint-common/PATCHED.md` 重套，並驗證跨行間距、選取、搜尋標亮與 50%～300% 縮放。

## 拖曳量測探針

`drag-profile` 功能只供離屏基準使用：`drag_profile.rs` 保存執行緒內時間，`textlayout/sharedparley.rs` 記錄文字排版；需同時設定 `MDVIEW_DRAG_PROFILE`，正式版未啟用。這些區段可能與軟體繪圖器的髒區計時重疊，不可相加。升級 Slint 時若仍需這項量測，須連同 `i-slint-renderer-software/PATCHED.md` 的探針重套。

## 焦點元件被拆掉後的按鍵

`window.rs` 的 `process_key_input` 在焦點元件已被拆掉、未設焦點，或原焦點不可見而被清除時，從目前作用中的彈出視窗（沒有時從主視窗）尋找最外層可見且啟用的 `FocusScope`，以程式設定焦點後沿原有路徑傳遞同一個按鍵。原有焦點仍有效時完全不介入。預覽文字使用的唯讀 `TextInput` 會在切文或重建預覽時被拆掉；沒有焦點的話，外層快捷鍵捕捉與 Ctrl＋滾輪便收不到按鍵。升級 Slint 時應先確認上游是否已處理失效焦點，否則重套此修改，並驗證彈出視窗、對話框、已隱藏與停用的範圍，以及拆除焦點後的快捷鍵。

## 搜尋用的小介面（mdview）

- `styled_text.rs`：`StyledText::raw_text`（畫面上的字）與 `StyledText::highlighted`（在那串字的位元組區間加 `Style::Background`）。
- `textlayout/sharedparley/draw.rs`：底色帶了透明度就照它畫，沒帶照原本的淡度。

## 跨區塊框選（mdview）

- `textlayout/sharedparley.rs`：`tagged_texts`（列出畫面上 `max-lines` 帶編號的文字元件和位置）、`text_offset_at`（某個點是那個元件裡第幾個位元組）。
  編號借 `max-lines`：夠大的值不會裁掉任何一行。升級 Slint 時重套，上游若有可選取的 `StyledText` 也要先確認能不能跨元件。
