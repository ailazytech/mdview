MD Viewer — a minimal, fast, read-only Markdown / JSON viewer
Windows 10 (1607 or later) / 11, 64-bit. https://github.com/ailazytech/mdview

[English]

Install
  No installer. Put this whole folder somewhere permanent (e.g. C:\Tools\mdview) and run mdview.exe.
  Keep mdview.exe and mdview-open.exe in the same folder. No VC++ runtime needed.

Make it the default for .md (recommended — the fastest way to open files)
  1. In MD Viewer, click "T" (top right) -> Startup -> Add to "Open with" list.
  2. Right-click any .md file -> Open with -> Choose another app -> MD Viewer, and tick "Always use this app".
  Do the same for .markdown and .json if you like. Repeat step 1 after moving the folder.

Updating
  Windows can't overwrite a running program: quit first (right-click the tray icon -> Quit,
  or Ctrl+Q in a window), then replace the files.
  From 1.2.0 on, starting a newer mdview.exe while an older one is in the tray takes over from it:
  the old one quits and your windows and tabs open in the new one.

Everyday use
  Ctrl+O open, Ctrl+W close tab, Ctrl+Shift+T reopen; tabs are at the very top
  The close button keeps it in the tray so the next file opens instantly; quit with the tray menu or Ctrl+Q
  Ctrl+wheel zoom; "T" (top right): language, font, size, line spacing, startup options; moon / sun: dark / light
  Ctrl+F search (Markdown and JSON), Enter / F3 next, Shift+Enter previous, Esc close
  Select across the whole document; Ctrl+C copy, Ctrl+Shift+C copy as Markdown source, Ctrl+A select all
  Ctrl+U Markdown source view (line numbers, selection, search)
  Split view: right-click a tab -> Open to the side, or Ctrl+\ ; the chain icon links scrolling
  JSON: collapsible tree, right-click to copy key / value / node / path; Source; Source + tree side by side
  JSON: drag across rows to copy that part as formatted JSON
  Two JSON files side by side: "Show diff", F7 / Shift+F7 next / previous difference
  Drag a tab out to open a new window; drag it onto another window's tab bar to merge
  Status bar: word count for Markdown (hover for details), node count and size for JSON
  Languages: English, 繁體中文, 日本語, 한국어 (follows Windows at first, change it under "T")

Data
  Settings and last session: %APPDATA%\mdview\ (settings.json, session.json).
  perf.log there is a startup-speed log (last 200 lines only) and can be deleted.
  Uninstall: if you added it to "Open with", run "mdview.exe --unregister" once; then quit the app
  and delete this folder and %APPDATA%\mdview\.

What's new: see CHANGELOG.md. License: MIT (see LICENSE).


[繁體中文]

MD 閱讀器：極簡、開得很快、只看不改的 Markdown／JSON 閱讀器。

安裝
  不用安裝。把整個資料夾放到固定位置（例如 C:\Tools\mdview），雙擊 mdview.exe 就能用。
  mdview.exe 和 mdview-open.exe 要放在同一個資料夾。不需要另外安裝 VC++ 執行環境。

設成 .md 的預設開啟程式（建議，點了最快）
  1. 開 mdview，右上角「T」→「啟動」→「加入「開啟方式」清單」。
  2. 在任一個 .md 檔按右鍵 →「開啟檔案」→「選擇其他應用程式」→ 選「MD 閱讀器」（英文介面時叫 MD Viewer），勾「一律使用此應用程式」。
  .markdown、.json 也可以照同樣方式設定。搬動資料夾後要重做第 1 步。

更新舊版
  Windows 不能覆蓋正在執行的程式：先在右下角系統匣的圖示上按右鍵 →「結束」（或在視窗按 Ctrl+Q），再換成新的檔案。
  從 1.2.0 開始，舊版還在系統匣時直接開比較新的 mdview.exe，新版會接手：舊版結束，視窗和分頁在新版裡開回來。

常用操作
  Ctrl+O 開檔、Ctrl+W 關分頁、Ctrl+Shift+T 重開；分頁在最上面
  按 × 會留在系統匣待命，下次開檔瞬間出來；真的要結束用系統匣右鍵「結束」或 Ctrl+Q
  Ctrl＋滾輪：縮放；右上角「T」：語言、字型、字級、行距、啟動選項；月亮／太陽：黑夜／白日
  Ctrl+F：搜尋（md 和 JSON 都標螢光），Enter／F3 下一個、Shift+Enter 上一個、Esc 關閉
  整份文件都能框選；Ctrl+C 複製、Ctrl+Shift+C 複製成 Markdown 原文、Ctrl+A 全選
  Ctrl+U：Markdown 原文模式（行號、框選、搜尋）
  左右分割：分頁右鍵「在右側開啟」或 Ctrl+\；鏈條圖示切換同步捲動
  JSON：可收合的樹，右鍵複製鍵／值／整個節點／路徑；原文；「原文＋樹」左右對照
  JSON：在樹上跨列拖曳，選到的部分複製成格式化的 JSON
  兩個 JSON 並排時按「標示差異」，F7／Shift+F7 跳下一個／上一個差異
  把分頁拖出分頁列會開新視窗；拖到另一個視窗的分頁列放開就併進去
  底部：md 顯示字數（滑過看細項），JSON 顯示節點數和檔案大小
  語言：繁體中文、English、日本語、한국어（第一次跟著 Windows，之後在「T」切換）

資料位置
  設定和上次開的分頁存在 %APPDATA%\mdview\（settings.json、session.json）。
  perf.log 是開啟速度紀錄，只留最後 200 行，可以刪。
  完全移除：有加入「開啟方式」的話，先在命令列執行 mdview.exe --unregister；再結束程式，刪掉程式資料夾和 %APPDATA%\mdview\。

更新紀錄見 CHANGELOG.md。授權：MIT（見 LICENSE）。
