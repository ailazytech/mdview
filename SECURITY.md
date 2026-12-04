# Security Policy · 安全性政策

## Supported versions · 支援的版本

Only the latest release gets security fixes. Please update to the newest version from the
[releases page](https://github.com/ailazytech/mdview/releases/latest).

只有最新版會收到安全性修正，請從 [Releases](https://github.com/ailazytech/mdview/releases/latest) 更新到最新版。

## Reporting a vulnerability · 回報漏洞

**Please don't open a public issue.** Report privately in one of these ways:

1. GitHub: **[Report a vulnerability](https://github.com/ailazytech/mdview/security/advisories/new)**
   (Security tab → "Report a vulnerability") — preferred
2. Email **ailazytech@gmail.com** with the subject `[mdview security]`

**請不要開公開 issue。** 用下面任一方式私下回報：

1. GitHub：**[回報漏洞](https://github.com/ailazytech/mdview/security/advisories/new)**（Security 分頁 →「Report a vulnerability」），優先用這個
2. 寄信到 **ailazytech@gmail.com**，主旨寫 `[mdview security]`

Please include · 請附上：

- what is affected and how bad it is · 影響範圍和嚴重程度
- steps or a proof of concept (a sample file is ideal) · 重現步驟或概念驗證（最好附範例檔）
- the MD Viewer version and Windows version · MD 閱讀器和 Windows 版本

## What to expect · 處理流程

| | |
|---|---|
| Acknowledgement · 確認收到 | within 2 weeks · 2 週內 |
| First assessment · 初步評估 | within 3 weeks · 3 週內 |
| Fix released · 發佈修正 | as soon as possible · 越快越好 |

We'll credit you in the release notes and the advisory unless you'd rather stay anonymous.

修好後會在更新說明和安全公告中致謝，不想具名也可以。

## Scope · 範圍

In scope · 在範圍內：

- the app (`src/`, `ui/`) — parsing Markdown, JSON and images from untrusted files, opening links,
  the single-instance handoff (`instance.rs`, `handover.rs`, `mdview-open`), registry writes (`shell.rs`)
  · 程式本身：解析不可信的 Markdown、JSON、圖片，開啟連結，單一執行個體的交接，登錄檔寫入
- our patches to Slint in `vendor/` · `vendor/` 裡我們對 Slint 的修補
- the release workflow and published binaries · 發版流程與發佈的執行檔

Out of scope · 不在範圍內：

- bugs in upstream dependencies (Slint, pulldown-cmark, resvg, image…) — please report them upstream;
  tell us too if MD Viewer needs a workaround · 上游套件本身的問題請回報給上游；需要我們先繞過的話也告訴我們
- attacks that already need control of your user account or the program folder
  · 已經能控制你的使用者帳號或程式資料夾才做得到的攻擊

## What MD Viewer does and doesn't do · 程式會做與不會做的事

- Never writes to the files you open · 不會寫入你打開的檔案
- No network access; links open in your browser only when you click them, and only `http`, `https`, `mailto`
  · 不連網路；連結只有你點了才交給瀏覽器開，而且只限 `http`、`https`、`mailto`
- Links to other files only open `.md`, `.markdown` and `.json` in the viewer itself — never other programs
  · 連到其他檔案的連結只會在閱讀器裡開 `.md`、`.markdown`、`.json`，不會啟動其他程式
- The running copy listens on `127.0.0.1` only, and accepts paths only with a random token kept in your own
  `%APPDATA%\mdview\` folder · 常駐程式只在 `127.0.0.1` 等待，而且要帶存在你自己 `%APPDATA%\mdview\` 裡的隨機 token 才收路徑
- Registry changes stay under `HKEY_CURRENT_USER`, and `--unregister` removes them all
  · 登錄檔只寫 `HKEY_CURRENT_USER`，`--unregister` 會全部刪掉
