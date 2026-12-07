# 參與 MD 閱讀器的開發

[English](CONTRIBUTING.md) · **繁體中文**

謝謝你願意幫忙！這份說明怎麼回報問題、怎麼改程式，以及一個 PR 需要什麼。
參與就代表你同意遵守[行為準則](CODE_OF_CONDUCT.md)。

## 回報問題與建議

- **Bug**：用「Bug 回報」範本，附上 Windows 版本、螢幕縮放和重現步驟。能重現問題的小 `.md`／`.json` 檔很有幫助（先確認裡面沒有私人內容）
- **新功能**：先開「功能建議」，方向談好再寫程式
- **翻譯**：用「翻譯」範本，寫哪個語言、哪些字
- **安全性問題**（能讓程式當掉或卡住的檔案、會執行東西的連結、本機交接埠……）：**不要開公開 issue**，照 [SECURITY.md](SECURITY.md) 私下回報

## 分支與 PR

- `main` 隨時都能發版。開一個分支（`feat/…`、`fix/…`、`docs/…`），PR 開到 `main`
- PR 標題用 [Conventional Commits](https://www.conventionalcommits.org/zh-hant/)：`feat(json): …`、`fix(search): …`、`docs: …`
- 一個 PR 做一件事；使用者感覺得到的改動，在 `CHANGELOG.md` 的 `[Unreleased]` 加一行

## 開發環境

需要 Windows 10／11 和 Rust **1.96 以上**（MSVC 工具鏈）。

```sh
cargo test --release       # 全部測試（約一分鐘，含不開視窗的介面事件測試）
cargo build --release      # 產生 target/release/mdview.exe 和 mdview-open.exe
```

測試時設 `MDVIEW_DATA_DIR=<暫存資料夾>`，才不會動到真的設定和分頁紀錄。不開視窗也能看畫面，直接畫成 PNG：

```sh
mdview --render shot.png --size 1100x720 --lang zh-TW --open docs/samples/welcome.zh-TW.md
```

`--render` 的所有參數（按鍵、點擊、捲動、分割、分頁……）寫在 `src/offscreen.rs` 開頭。

## 程式結構

| 路徑 | 內容 |
|---|---|
| `src/main.rs` | 啟動：單一執行個體、註冊／取消註冊、截圖模式 |
| `src/app.rs` | 控制器：分頁、開檔、重新載入、設定、連結 |
| `src/loader.rs`、`src/chunks.rs` | 開檔：先解析第一屏，其餘在空檔補 |
| `src/preview.rs` | Markdown 拆成區塊交給 Slint 畫（標題、清單、表格、圖片、流程圖） |
| `src/cjk.rs` | 在 pulldown-cmark 之上補中日韓友善的強調 |
| `src/formats.rs`、`formats/formats.json` | 擴充格式：底線、螢光、字色、對齊、合併儲存格 |
| `src/diagram.rs`、`src/diagram/` | mermaid 圖與圖片：背景繪製、快取、照實際像素重畫、滾輪縮放 |
| `src/json/` | JSON：單次掃描解析器（`tree`）、樹狀檢視（`view`）、原文（`raw`）、比對（`diff`） |
| `src/search.rs` | Ctrl+F 搜尋與標示 |
| `src/select.rs`、`src/blocks.rs`、`src/json/select.rs` | 框選與複製：Markdown 跨區塊、JSON 原文和樹 |
| `src/srcmap.rs`、`src/source.rs` | 預覽對回 Markdown 原文；Ctrl+U 原文模式 |
| `src/columns.rs`、`src/windows.rs` | 左右分割、同步捲動、多視窗、分頁在視窗之間搬移 |
| `src/wordcount.rs`、`src/counts.rs` | 字數（照 Word 的算法）與狀態列 |
| `src/instance.rs`、`src/handover.rs`、`src/takeover.rs`、`src/bin/mdview-open.rs` | 單一執行個體、把路徑交給常駐的程式、新版接手舊版常駐 |
| `src/resident.rs`、`src/tray.rs`、`src/startup.rs` | 背景常駐、系統匣圖示、第一個畫面之後才做的事 |
| `src/shell.rs` | Windows「開啟方式」註冊、登入時啟動（只寫 HKCU） |
| `src/i18n.rs`、`translations/` | 介面語言 |
| `src/perf.rs` | 啟動計時與 `perf.log` |
| `src/offscreen.rs` | 離屏截圖與介面事件測試 |
| `ui/*.slint` | 介面 |
| `vendor/` | 修補過的 Slint（見各資料夾的 `PATCHED.md`） |

## 守住 MD 閱讀器的原則

違反下面任何一條的 PR 不會合併：

1. **只看不改**：絕不寫入正在看的檔案
2. **不連網路**：連結只有使用者點了才交給瀏覽器開，而且只限 `http`、`https`、`mailto`
3. **第一個畫面要快**：第一屏用不到的事，一律排到 `startup.rs` 或背景執行緒；改之前、改之後都看一下 `MDVIEW_PERF=1` 或 `perf.log`
4. **不可信的輸入不能讓它卡住或當掉**：檔案可能很大、巢狀很深、或是故意做壞的：不能依輸入的深度遞迴、不能有隨輸入大小變平方的迴圈、重的工作不放在介面執行緒
5. **四種語言**：新的介面文字要有繁中、英、日、韓（測試會檢查）
6. **不需要系統管理員**：登錄檔只寫 `HKEY_CURRENT_USER`

## 翻譯

介面文字的原文是繁體中文。

- **修正翻譯**：改 `translations/<語言>/LC_MESSAGES/mdview.po`（介面）或 `src/i18n.rs` 表裡那一行（訊息），並更新 `docs/i18n.md` 的對照表
- **新增文字**：`.slint` 寫 `@tr("…")`，並在每個 `.po` 各加一條；或在 `src/i18n.rs` 的表裡加一行（四語並排）
- **新增語言**：在 `src/i18n.rs` 的 `Lang` 加一個值（含代號、`from_tag`、`from_langid`、`bundle`、`ui_font`），字串表加一欄，新增 `translations/<代號>/LC_MESSAGES/mdview.po`（每一條都要有），`ui/settings.slint` 的語言選單加上名稱（`src/i18n.rs` 最後的 `.slint` 測試白名單也要加），`docs/i18n.md` 加一欄。建議先開「翻譯」issue，我們可以幫忙

## 發版（維護者）

1. 改 `Cargo.toml` 和 `app.rc`（`FILEVERSION`、`PRODUCTVERSION` 和兩個版本字串）的版本號，跑一次 `cargo build` 讓 `Cargo.lock` 跟上
2. 把 `CHANGELOG.md` 的 `[Unreleased]` 移到新版本和日期底下
3. 合併到 `main`、等 CI 通過，在 `main` 上推 `v<版本>` tag
4. `.github/workflows/release.yml` 會編譯、測試，把 `mdview-<版本>-windows-x64.zip`（＋`.sha256`）放進一個**草稿** Release
5. 下載 zip、核對雜湊並實際試用，再把更新紀錄貼進說明後發佈

發佈用的執行檔一律由 CI 編譯，不在個人電腦上建置。
