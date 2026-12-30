# MD 閱讀器（MD Viewer）

<img src="icon.png" width="112" align="right" alt="MD 閱讀器">

[English](README.md) · **繁體中文**

[![最新版本](https://img.shields.io/github/v/release/ailazytech/mdview?style=flat&label=Release&color=7e8a57)](https://github.com/ailazytech/mdview/releases/latest) [![下載次數](https://img.shields.io/github/downloads/ailazytech/mdview/total?style=flat&label=Downloads&color=4caf50)](https://github.com/ailazytech/mdview/releases) [![GitHub stars](https://img.shields.io/github/stars/ailazytech/mdview?style=flat&logo=github&label=Stars)](https://github.com/ailazytech/mdview/stargazers) [![CI](https://github.com/ailazytech/mdview/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ailazytech/mdview/actions/workflows/ci.yml) [![Security](https://github.com/ailazytech/mdview/actions/workflows/security.yml/badge.svg?branch=main)](https://github.com/ailazytech/mdview/actions/workflows/security.yml) [![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE) [![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows&logoColor=white)](#下載) [![Rust](https://img.shields.io/badge/Rust-1.96%2B-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org) [![No WebView](https://img.shields.io/badge/WebView-none-8e7cc3)](#為什麼快) [![介面語言 4 種](https://img.shields.io/badge/UI%20languages-4-d3a752)](docs/i18n.md)

> **雙擊 `.md`，它已經開好了。**

Windows 上極簡、開得很快、只看不改的 Markdown／JSON 閱讀器。用 Rust 和 [Slint](https://slint.dev) 的軟體繪圖寫成：沒有瀏覽器核心、沒有 WebView、不用安裝。

- 兩個小小的 `.exe`，不用安裝，Windows 10（1607 以後）／11，64 位元
- 絕不改動你的檔案，也不連網路：連結只有你點了才會開
- 介面有繁體中文、English、日本語、한국어（第一次跟著 Windows，隨時可以切換）
- 開源（MIT）

📦 下載：[最新版本](https://github.com/ailazytech/mdview/releases/latest) · 📝 [更新紀錄](CHANGELOG.md) · 🤝 [參與開發](CONTRIBUTING.zh-TW.md)

![Markdown：流程圖、表格、中文友善的粗體](docs/images/markdown.zh-TW.png)

![兩個 JSON 並排比對，差異標上顏色](docs/images/json-diff.zh-TW.png)

## 下載

1. 到[最新版本](https://github.com/ailazytech/mdview/releases/latest)下載 **`mdview-<版本>-windows-x64.zip`**（旁邊的 `.sha256` 可以用來核對檔案）。
2. 解壓縮到固定的位置，例如 `C:\Tools\mdview`。`mdview.exe` 和 `mdview-open.exe` 要放在同一個資料夾。
3. 執行 `mdview.exe`。不用另外安裝任何東西，連 VC++ 執行環境都不用。

執行檔沒有程式碼簽章，第一次開啟時 Windows SmartScreen 可能會跳出「無法辨識的應用程式」，按「其他資訊 → 仍要執行」即可；也可以自己從原始碼編譯（見[編譯](#編譯)）。

### 設成 `.md` 的預設開啟程式

1. 在 MD 閱讀器按右上角「T」→「啟動」→「加入「開啟方式」清單」。
2. 在任一個 `.md` 檔按右鍵 →「開啟檔案」→「選擇其他應用程式」→ 選「MD 閱讀器」（英文介面時叫 MD Viewer），勾「一律使用此應用程式」。

`.markdown`、`.json` 也可以照同樣方式設定。之後搬動資料夾要重做第 1 步。Windows 不准程式自己設成預設程式，所以第 2 步一定要你自己點。

### 更新

Windows 不能覆蓋正在執行的程式，所以要先結束：在系統匣圖示按右鍵 →「結束」（或在視窗按 **Ctrl+Q**），再換成新的檔案。

從 1.2.0 開始，舊版還在系統匣時直接開比較新的 `mdview.exe`（例如放在別的資料夾），新版會接手：舊版結束，視窗和分頁在新版裡開回來。

### 移除

有加入「開啟方式」的話，先執行一次 `mdview.exe --unregister`。再結束程式，刪掉程式資料夾和 `%APPDATA%\mdview\`。

## 功能

### Markdown

- CommonMark，加上表格、待辦清單、刪除線，以及 `==螢光==`、`<mark>`、`<ins>`／`<u>` 底線、字色、儲存格對齊與合併儲存格
- **中文友善的強調**：`**作業系統：**Windows`、`中文**「重點」**中文` 都會變粗體（嚴格照 CommonMark 會留下星號）
- **Mermaid 流程圖**直接畫，照螢幕上實際的像素大小重畫，怎麼縮放細線和中文筆畫都清楚
- 圖片（PNG、JPEG、GIF、WebP、BMP）照文件所在位置找；可以連到標題、其他 `.md`／`.json` 檔和網頁
- **整份文件框選複製**：段落、清單、引言、程式碼、表格一次拖過去（拖到邊緣會自動捲）；雙擊選詞、三擊選段、Shift＋點延伸。可以複製畫面上的字（Ctrl+C），也可以複製背後的 **Markdown 原文**（Ctrl+Shift+C）
- **原文模式**（Ctrl+U）：有行號，可以框選和搜尋，切回來時位置接得上
- 長文件先畫第一屏，其餘在背景補上
- 狀態列字數照 Word 的算法（中日韓的字一個算一個）；滑過看字元數和段落數，選取文字時顯示選了幾個字

### JSON

- 可收合的樹，只畫看得到的列；大檔（最大 1 GB）在背景解析；格式錯誤會標出第幾行第幾欄和那一段原文
- 點列展開／收合（Alt＋點連子節點）、方向鍵與 Enter、展開到第幾層、全部展開／收合
- 右鍵複製鍵、值、整個節點或路徑（Ctrl+C 值、Ctrl+Shift+C 路徑）
- 在樹上跨列拖曳，選到的部分複製成格式化的 JSON（也可以複製成純文字）；原文可以逐字框選
- **原文**：壓成一行的檔案預設顯示格式化後的內容，可以切回原樣
- **原文＋樹**左右對照，只解析一次：點節點，原文捲過去並標出範圍；點原文，樹展開到那裡
- **比對兩個 JSON**：值不同標琥珀色，只有一邊有的標綠／紅，收合的節點裡有差異會在旁邊點一下；F7／Shift+F7 跳下一個／上一個差異

### 閱讀

- 分頁在最上面（標題列是程式自己畫的），可以重開剛關的分頁、中鍵關閉
- **左右分割**（Ctrl+\\），兩欄連動捲動：Markdown 照比例，JSON 照路徑
- **多視窗**：把分頁拖出去開新視窗，拖到別的視窗分頁列上就併進去；下次開啟照原樣還原
- **搜尋**（Ctrl+F）打字就搜，Markdown 和 JSON 都標螢光，可以區分大小寫，JSON 可以只顯示命中
- 白日／黑夜、襯線／無襯線、字級、行距、縮放 50%–300%

### 為什麼快

- Slint 軟體繪圖：不用啟動 WebView，也不用建 GPU 環境
- 關掉視窗後留在系統匣（可以關掉這個選項），下次開檔瞬間出現
- 檔案關聯指向 `mdview-open.exe`（約 400 KB、不連介面函式庫）：有常駐就把路徑交給它，沒有才啟動 `mdview.exe`
- 第一個畫面畫好才露出視窗；啟動用不到的 DLL 延遲載入；C 執行階段靜態連結

## 快捷鍵

| 按鍵 | 功能 |
|---|---|
| Ctrl+O | 開檔（也可以把檔案拖進視窗） |
| Ctrl+W／Ctrl+Shift+T | 關閉分頁／重開剛關的分頁 |
| Ctrl+Tab／Ctrl+Shift+Tab | 下一個／上一個分頁 |
| Ctrl+\\ | 左右分割開／關 |
| Ctrl+C／Ctrl+A | 複製／全選 |
| Ctrl+Shift+C | Markdown：把選取範圍複製成 Markdown 原文 · JSON：複製路徑 |
| Ctrl+U | Markdown 原文模式開／關 |
| Ctrl+F | 搜尋：Enter／F3 下一個、Shift+Enter／Shift+F3 上一個、Esc 關閉 |
| F7／Shift+F7 | JSON 下一個／上一個差異 |
| Ctrl＋滾輪、Ctrl+=／Ctrl+-／Ctrl+0 | 放大／縮小／還原 |
| Ctrl+Shift+L | 白日／黑夜 |
| ↑ ↓ PageUp PageDown 空白鍵 Home End | 捲動 |
| Ctrl+Q | 完全結束（所有視窗和系統匣圖示） |

分頁按右鍵有「在右側開啟」「在右側開原文」「在新視窗開啟」「開啟所在資料夾」「複製檔案路徑」「關閉」「關閉其他分頁」「關閉左邊的分頁」「關閉右邊的分頁」。分頁太多放不下時，在分頁列上用滑鼠滾輪左右捲；滑過分頁會顯示完整檔名。

## 命令列

```text
mdview [檔案.md | 檔案.json] …    開檔（已經開著就開成新分頁）
mdview --register                 加進「開啟方式」清單（等於設定裡的開關）
mdview --unregister               刪掉它寫過的所有登錄機碼
```

設定和工作階段（開著的分頁與視窗）存在 `%APPDATA%\mdview\`（Linux 是 `~/.config/mdview/`），環境變數 `MDVIEW_DATA_DIR` 可以改位置。裡面的 `perf.log` 是開啟速度紀錄，只留最後 200 行，可以刪。

## 編譯

需要 Rust **1.96 以上**（Windows 用 MSVC 工具鏈）。

```sh
cargo build --release      # 產生 target/release/mdview.exe 和 mdview-open.exe
cargo test --release
```

主要平台是 Windows。程式裡也有 Linux 的部分（GTK 開檔對話框、KSNI 系統匣、`~/.config`），但測得少很多。

開發用的開關：

```sh
mdview --render out.png --open a.md [--dark] [--lang zh-TW] …   # 不開視窗畫成 PNG，參數見 src/offscreen.rs
MDVIEW_PERF=1 mdview a.md                                        # 在 stderr 印出第一個畫面的時間
MDVIEW_CLOSE_AFTER=1500 mdview a.md                              # 1.5 秒後當作關了視窗（量常駐用）
MDVIEW_LANG=ja mdview                                            # 指定介面語言
```

測試時把 `MDVIEW_DATA_DIR` 指到暫存資料夾，才不會動到真的設定。

## 翻譯

介面文字的原文是繁體中文，英、日、韓三種編譯時打包進執行檔。**新增介面文字要四語一起補**：

- `.slint`：寫 `@tr("…")`，並在 `translations/{en,ja,ko}/LC_MESSAGES/mdview.po` 各補一條
- Rust：在 `src/i18n.rs` 的表裡加一行（四語並排），用 `i18n::t`／`i18n::f` 取
- 跟著更新 [docs/i18n.md](docs/i18n.md) 的對照表

測試會擋：空字串、`{0}` 代入位置不一致、`.slint` 有沒包 `@tr` 的中文、翻譯檔缺條目或多條目。新增一種語言的做法見 [CONTRIBUTING.zh-TW.md](CONTRIBUTING.zh-TW.md)。

## `vendor/` 裡的 Slint 修補

`Cargo.toml` 的 `[patch.crates-io]` 修補了四個 Slint 1.18.1 的 crate，細節見各資料夾的 `PATCHED.md`。

| crate | 改了什麼 | 為什麼 |
|---|---|---|
| i-slint-backend-winit | Windows 重畫更新範圍；貼圖前等 `DwmFlush`；程式自己處理拖曳時仍記住游標位置 | 從工作列叫回來不會只畫一塊一塊；捲動不撕裂；框選完馬上點一下會點在對的地方 |
| i-slint-renderer-software | 中文字型的假斜體 | 否則中文的 `*斜體*` 看不出來 |
| i-slint-core | StyledText 只在連結上接滑鼠；「字型@行距」；行內螢光底色；程式端加底色區間；查游標下是哪個文字元件的第幾個字；焦點元件被拆掉後仍收得到快捷鍵 | 跨區塊框選、行距設定、`<mark>`、搜尋、切分頁後的快捷鍵 |
| i-slint-common | StyledText 的背景色樣式 | 螢光底色 |

各資料夾裡另有一些本程式用不到的量測探針與輸入相關修改，沒有逐一拆掉，免得之後升級 Slint 時難以對照。

## 致謝

- [Slint](https://slint.dev)：介面工具組，依 Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0 使用

  [<img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60">](https://slint.dev)
- [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark)、[mermaid-rs-renderer](https://crates.io/crates/mermaid-rs-renderer)、[resvg](https://github.com/linebender/resvg)、[image](https://github.com/image-rs/image)
- 介面圖示來自 [Lucide](https://lucide.dev)（ISC）；程式的緞帶圖示是自己畫的。

## 授權

MD 閱讀器本身採 [MIT](LICENSE) 授權。`vendor/` 裡修補過的 Slint crate 維持 Slint 原本的授權（GPL-3.0-only 或 Slint Royalty-free 2.0 或 Slint Software 3.0 擇一），見 [NOTICE](NOTICE)。
