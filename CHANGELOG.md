# Changelog · 更新紀錄

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

格式依照 [Keep a Changelog](https://keepachangelog.com/zh-TW/1.1.0/)，版本號依照[語意化版本](https://semver.org/lang/zh-TW/)。新的變更先寫在最上面的 `[Unreleased]`，發版時改成版本號和日期。

## [Unreleased]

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

[Unreleased]: https://github.com/ailazytech/mdview/compare/v1.1.1...HEAD
[1.1.1]: https://github.com/ailazytech/mdview/releases/tag/v1.1.1
[1.1.0]: https://github.com/ailazytech/mdview/blob/main/CHANGELOG.md#110---2026-12-04
[1.0.0]: https://github.com/ailazytech/mdview/blob/main/CHANGELOG.md#100---2026-12-04
