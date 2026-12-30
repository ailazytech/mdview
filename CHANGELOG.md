# Changelog · 更新紀錄

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

格式依照 [Keep a Changelog](https://keepachangelog.com/zh-TW/1.1.0/)，版本號依照[語意化版本](https://semver.org/lang/zh-TW/)。新的變更先寫在最上面的 `[Unreleased]`，發版時改成版本號和日期。

## [Unreleased]

## [1.3.0] - 2026-12-30

### Added

- Right-click a tab → **Close**, **Close other tabs**, **Close tabs to the left**, **Close tabs to the right**. Ctrl+Shift+T brings them back one by one in their original order, and up to 100 closed tabs are remembered (was 20).
- Hover a tab to see its full file name.

### Changed

- Tabs no longer shrink until only "…" is left: each keeps room for at least three CJK characters. When they don't fit, the tab bar scrolls with the mouse wheel and the current tab is always brought into view.
- On narrow tabs the × appears on hover, so the title gets the space. Right- and middle-clicking the × now work like on the tab itself.

### 新增

- 分頁右鍵選單加上「關閉」「關閉其他分頁」「關閉左邊的分頁」「關閉右邊的分頁」。Ctrl+Shift+T 可以照原本的順序一個一個開回來，記得的數量從 20 個加到 100 個。
- 滑過分頁會顯示完整檔名。

### 變更

- 分頁不會再縮到只剩「…」：至少看得到三個中文字。放不下時分頁列可以用滑鼠滾輪左右捲，目前的分頁會自動捲進畫面。
- 窄的分頁滑過去才顯示 ×，位置讓給標題。在 × 上按右鍵、中鍵也跟按分頁一樣。

## [1.2.0] - 2026-12-07

### Added

- **Select and copy across a Markdown document**: drag across paragraphs, lists, quotes, code blocks and tables, and the view scrolls when you reach the edge. Shift+click extends the selection, double-click selects a word, triple-click a paragraph, Ctrl+A everything.
- Right-click → **Copy** (Ctrl+C, the text as you see it) or **Copy Markdown source** (Ctrl+Shift+C, the original Markdown behind the selection). With nothing selected the menu offers **Copy whole Markdown source**. Copied text uses Windows line endings, so it pastes correctly everywhere.
- **Markdown source view** (Ctrl+U, or the button in the status bar), with line numbers, selection and search. Switching back and forth keeps your place, and the view is remembered with the session. Right-click a tab → **Open source to the side** now works for Markdown too.
- JSON source view can be selected by character. In the JSON tree, a selection inside one row copies its text, while a selection across rows copies that part as formatted JSON (or **Copy as plain text**). Very large copies are prepared in the background while the status bar shows "Copying…".
- **A newer version replaces an older one that is still running in the tray**: start the new `mdview.exe` and the old copy saves its session and quits, then your windows and tabs come back in the new one. Copies from 1.1.1 and earlier don't understand the request, so they are closed from outside — only after checking that the program listening on the handoff port really is `mdview.exe`. `mdview-open.exe` starts the `mdview.exe` next to it instead of handing files to an older copy.

### Security

- The new "which version are you" and "please quit" handoff requests need the same per-start token as opening files. Requests without it get `denied`.
- Updated `serde_json` to 1.0.157 for [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649) and [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650).

### 新增

- **Markdown 跨區塊框選複製**：段落、清單、引言、程式碼、表格都能連續選取，拖到邊緣會自動捲動。Shift＋點延伸選取，雙擊選詞，三擊選段，Ctrl+A 全選。
- 右鍵「複製」（Ctrl+C，照畫面上看到的字）或「複製 Markdown 原文」（Ctrl+Shift+C，選取範圍背後的原文）。沒有選取時，選單有「複製整份 Markdown 原文」。複製出去的文字用 Windows 的換行，貼到哪裡都正常。
- **Markdown 原文模式**（Ctrl+U，或狀態列的按鈕）：有行號，可以框選和搜尋。切來切去位置接得上，工作階段會記住。分頁右鍵「在右側開原文」現在 Markdown 也能用。
- JSON 原文可以逐字框選。JSON 樹的選取在同一列裡時複製那一列的文字，跨列時複製成格式化的 JSON 結構（也可以選「複製為純文字」）。很大的內容在背景準備，狀態列顯示「複製中…」。
- **新版會接手還在系統匣的舊版**：直接開新的 `mdview.exe`，舊版會先存好工作階段再結束，視窗和分頁在新版裡還原。1.1.1 以前的版本聽不懂這個請求，改從外面結束，但會先確認在交接埠上聽的真的是 `mdview.exe`。`mdview-open.exe` 遇到舊版常駐時，改啟動它旁邊的 `mdview.exe`，不把檔案交給舊版。

### 安全性

- 新增的「問版本」「請結束」兩個交接請求，跟開檔一樣要帶每次啟動產生的 token，沒帶的一律回 `denied`。
- `serde_json` 升到 1.0.157，修正 [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649) 和 [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650)。

## [1.1.1] - 2026-12-04

First public release (open source under MIT). · 第一個公開版本（MIT 開源）。

### Security

- The background copy only accepts files from its own launcher: the local handoff port now requires a random token that is created at every start and kept in your own `%APPDATA%\mdview\` folder. Other programs, or other users on the same PC, can no longer make it open files or jump to the front.
- Web links containing spaces, quotes, angle brackets or control characters are percent-encoded before they are handed to Windows, so they can't be split into extra arguments.

### Fixed

- Clicking a link with `%` followed by a non-ASCII character (for example `[x](#%標題)`) crashed the app.
- A paragraph packed with thousands of unmatched `*`, `~` or `==` made opening the file slow (8 s for 100,000 of them, 44 s for 200,000); emphasis matching now takes linear time.
- Hostile files could freeze the window: 100,000 levels of nested emphasis took over 5 minutes, and a paragraph with 100,000 styled spans several seconds. Inline styles now stop nesting after 16 levels, and a single paragraph with more than 20,000 style marks is shown as plain text.
- The status bar and **Copy file path** showed paths with a `\\?\` prefix (for example `\\?\C:\docs\a.md`).

### Changed

- Developer timing switches renamed to `MDVIEW_TIMING`, `MDVIEW_DWMFLUSH` and `MDVIEW_DRAG_PROFILE`.
- Documentation in English and Traditional Chinese; the release zip includes a bilingual `README.txt`.

### 安全性

- 背景常駐的程式只收自己人交來的檔案：本機交接埠改成要帶一組每次啟動隨機產生、存在你自己 `%APPDATA%\mdview\` 裡的 token。其他程式、或同一台電腦的其他使用者，不能再叫它開檔或跳到最前面。
- 網址裡的空白、引號、角括號、控制字元先編碼再交給 Windows，不會被拆成額外的參數。

### 修正

- 點到 `%` 後面接中文的連結（例如 `[x](#%標題)`）會讓程式閃退。
- 一段裡塞滿幾千個配不起來的 `*`、`~`、`==` 時開檔很慢（10 萬個 8 秒、20 萬個 44 秒）；強調記號的配對改成線性時間。
- 故意做壞的檔案會讓視窗卡住：10 萬層巢狀強調超過 5 分鐘、一段有 10 萬個樣式區間要好幾秒。行內樣式最多疊 16 層，一段裡樣式記號超過 2 萬個時改用純文字顯示。
- 狀態列和「複製檔案路徑」的路徑前面多了 `\\?\`（例如 `\\?\C:\docs\a.md`）。

### 變更

- 開發用的計時開關改名為 `MDVIEW_TIMING`、`MDVIEW_DWMFLUSH`、`MDVIEW_DRAG_PROFILE`。
- 說明文件有英文和繁體中文；發佈的 zip 附中英文 `README.txt`。

## [1.1.0] - 2026-12-04

### Added

- Multiple windows: right-click a tab → **Open in new window**; drag tabs to reorder; drag a tab out to open a new window and onto another window's tab bar to merge (a window with a single tab can be dragged as a whole). Settings and language are shared by all windows; files open in the last used window; every window is restored next time.

### 新增

- 多視窗：分頁右鍵「在新視窗開啟」；拖曳分頁排序；把分頁拖出去開新視窗、拖到別的視窗分頁列上併進去（只有一個分頁的視窗可以整個拖過去）。設定和語言全部視窗共用；開檔進最後用過的視窗；下次開啟還原所有視窗。

## [1.0.0] - 2026-12-04

First stable version. · 第一個正式版。

### Added

- Markdown viewing with CJK-friendly emphasis, extended formats (highlight, underline, text color, alignment, merged cells), images and natively drawn Mermaid diagrams.
- JSON tree with background parsing, copy key / value / node / path, source view, source + tree side by side, and comparing two files.
- Tabs, split view with linked scrolling, Ctrl+F search, Word-compatible word count, light / dark themes, zoom.
- Fast opening: tray-resident mode, the small `mdview-open.exe` launcher, first screen drawn before the rest.
- Interface in Traditional Chinese, English, Japanese and Korean.

### 新增

- Markdown：中文友善的強調、擴充格式（螢光、底線、字色、對齊、合併儲存格）、圖片、直接畫的 Mermaid 流程圖。
- JSON：背景解析的樹、複製鍵／值／節點／路徑、原文、原文＋樹對照、比對兩個檔案。
- 分頁、左右分割與同步捲動、Ctrl+F 搜尋、照 Word 算法的字數、白日／黑夜、縮放。
- 開得快：常駐系統匣、小小的 `mdview-open.exe` 轉交程式、先畫第一屏。
- 介面有繁體中文、英文、日文、韓文。

[Unreleased]: https://github.com/ailazytech/mdview/compare/v1.3.0...HEAD
[1.3.0]: https://github.com/ailazytech/mdview/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/ailazytech/mdview/compare/v1.1.1...v1.2.0
[1.1.1]: https://github.com/ailazytech/mdview/releases/tag/v1.1.1
[1.1.0]: https://github.com/ailazytech/mdview/blob/main/CHANGELOG.md#110---2026-12-04
[1.0.0]: https://github.com/ailazytech/mdview/blob/main/CHANGELOG.md#100---2026-12-04
