# MD Viewer

<img src="icon.png" width="112" align="right" alt="MD Viewer">

**English** · [繁體中文](README.zh-TW.md)

[![Latest release](https://img.shields.io/github/v/release/ailazytech/mdview?style=flat&label=Release&color=7e8a57)](https://github.com/ailazytech/mdview/releases/latest) [![Downloads](https://img.shields.io/github/downloads/ailazytech/mdview/total?style=flat&label=Downloads&color=4caf50)](https://github.com/ailazytech/mdview/releases) [![GitHub stars](https://img.shields.io/github/stars/ailazytech/mdview?style=flat&logo=github&label=Stars)](https://github.com/ailazytech/mdview/stargazers) [![CI](https://github.com/ailazytech/mdview/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ailazytech/mdview/actions/workflows/ci.yml) [![Security](https://github.com/ailazytech/mdview/actions/workflows/security.yml/badge.svg?branch=main)](https://github.com/ailazytech/mdview/actions/workflows/security.yml) [![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE) [![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows&logoColor=white)](#download) [![Rust](https://img.shields.io/badge/Rust-1.96%2B-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org) [![No WebView](https://img.shields.io/badge/WebView-none-8e7cc3)](#why-its-fast) [![Languages: 4](https://img.shields.io/badge/UI%20languages-4-d3a752)](docs/i18n.md)

> **Double-click a `.md` file. It's already open.**

A minimal, fast, read-only viewer for Markdown and JSON on Windows. Written in Rust with [Slint](https://slint.dev)'s software renderer — no browser engine, no WebView, no installer.

- Two small `.exe` files, no installer, Windows 10 (1607+) / 11, x64
- Never edits your files and never goes online — links only open when you click them
- Interface in English, 繁體中文, 日本語 and 한국어 (follows Windows, switchable any time)
- Open source (MIT)

📦 Download: [latest release](https://github.com/ailazytech/mdview/releases/latest) · 📝 [Changelog](CHANGELOG.md) · 🤝 [Contributing](CONTRIBUTING.md)

![Markdown with a diagram, a table and CJK-friendly emphasis](docs/images/markdown.png)

![Two JSON files side by side with differences highlighted](docs/images/json-diff.png)

## Download

1. Download **`mdview-<version>-windows-x64.zip`** from the [latest release](https://github.com/ailazytech/mdview/releases/latest) (a `.sha256` file is next to it if you want to check it).
2. Unzip it somewhere permanent, e.g. `C:\Tools\mdview`. Keep `mdview.exe` and `mdview-open.exe` in the same folder.
3. Run `mdview.exe`. Nothing else to install — not even the VC++ runtime.

Windows SmartScreen may warn about an unrecognized app the first time, because the files are not code-signed. Choose **More info → Run anyway**, or build it yourself from source (see [Building](#building)).

### Make it the default for `.md`

1. In MD Viewer, click **T** (top right) → **Startup** → **Add to "Open with" list**.
2. Right-click any `.md` file → **Open with** → **Choose another app** → **MD Viewer**, and tick **Always use this app**.

Do the same for `.markdown` and `.json` if you like. If you move the folder later, repeat step 1. Windows does not allow apps to make themselves the default, so step 2 is always yours.

### Updating

Windows can't overwrite a program that is running, so quit MD Viewer first — right-click the tray icon → **Quit**, or press **Ctrl+Q** — then replace the files.

From 1.2.0 on, if you start a newer `mdview.exe` (for example from another folder) while an older copy is still in the tray, the new one takes over: the old copy quits and your windows and tabs open in the new one.

### Uninstalling

If you added it to "Open with", run `mdview.exe --unregister` once. Quit the app, then delete its folder and `%APPDATA%\mdview\`.

## Features

### Markdown

- CommonMark with tables, task lists and strikethrough, plus `==highlight==`, `<mark>`, `<ins>` / `<u>` underline, text colors, cell alignment and merged table cells
- **CJK-friendly emphasis**: `**作業系統：**Windows` and `中文**「重點」**中文` become bold, where strict CommonMark leaves the asterisks as text
- **Mermaid diagrams** drawn natively and redrawn at the exact pixel size on screen, so thin strokes stay sharp at any zoom
- Images (PNG, JPEG, GIF, WebP, BMP) relative to the document; links to headings, to other `.md` / `.json` files, and to web pages
- **Select and copy across the whole document** — paragraphs, lists, quotes, code and tables in one drag (it scrolls at the edges); double-click a word, triple-click a paragraph, Shift+click to extend. Copy what you see (Ctrl+C) or the **Markdown source** behind it (Ctrl+Shift+C)
- **Source view** (Ctrl+U) with line numbers, selection and search; it keeps your place when you switch back
- Long documents show the first screen first and fill in the rest in the background
- Word count in the status bar, counted like Microsoft Word (each CJK character is a word); hover for characters and paragraphs, select text to count the selection

### JSON

- Collapsible tree that only draws the rows you can see; large files (up to 1 GB) are parsed in the background, and syntax errors show the line, column and an excerpt
- Click to expand / collapse (Alt+click for all children), arrow keys and Enter, expand to a depth, expand / collapse all
- Right-click to copy a key, value, whole node or path (Ctrl+C value, Ctrl+Shift+C path)
- Drag across rows to copy that part of the tree as formatted JSON (or as plain text); the source view can be selected by character
- **Source view** — one-line (minified) files are pretty-printed by default, with a switch back to the original
- **Source + tree** side by side from a single parse: click a node to jump to its text, click the text to reveal its node
- **Compare two JSON files**: changed values in amber, added / removed in green / red, a dot on collapsed nodes that hide differences; F7 / Shift+F7 for next / previous

### Reading

- Tabs at the very top (in a custom title bar), reopen closed tabs, middle-click to close
- **Split view** (Ctrl+\\) with linked scrolling — Markdown by proportion, JSON by path
- **Multiple windows**: drag a tab out to open a new window, drag it onto another window's tab bar to merge; everything is restored next time
- **Search** (Ctrl+F) as you type in Markdown and JSON, with highlighted matches, case sensitivity and "matches only" for JSON
- Light and dark themes, serif / sans-serif, font size, line spacing, zoom 50%–300%

### Why it's fast

- Software rendering with Slint — no WebView or GPU context to spin up
- Stays in the tray after you close the window (optional), so the next file appears instantly
- File associations point at `mdview-open.exe` (about 400 KB, no UI libraries), which hands the path to the running copy or starts `mdview.exe`
- The window is shown only after the first frame is drawn; DLLs that aren't needed at startup are delay-loaded; the C runtime is linked statically

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+O | Open a file (or drop files on the window) |
| Ctrl+W / Ctrl+Shift+T | Close tab / reopen closed tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+\\ | Split view on / off |
| Ctrl+C / Ctrl+A | Copy / select all |
| Ctrl+Shift+C | Markdown: copy the selection as Markdown source · JSON: copy the path |
| Ctrl+U | Markdown source view on / off |
| Ctrl+F | Search — Enter / F3 next, Shift+Enter / Shift+F3 previous, Esc close |
| F7 / Shift+F7 | Next / previous JSON difference |
| Ctrl+wheel, Ctrl+= / Ctrl+- / Ctrl+0 | Zoom in / out / reset |
| Ctrl+Shift+L | Light / dark |
| ↑ ↓ PageUp PageDown Space Home End | Scroll |
| Ctrl+Q | Quit completely (all windows and the tray icon) |

Right-click a tab for **Open to the side**, **Open source to the side**, **Open in new window**, **Open containing folder**, **Copy file path**, **Close**, **Close other tabs** and **Close tabs to the left / right**. When tabs don't fit, scroll the tab bar with the mouse wheel; hover a tab for its full name.

## Command line

```text
mdview [file.md | file.json] …    open files (as new tabs if it's already running)
mdview --register                 add to the "Open with" list (same as the settings switch)
mdview --unregister               remove every registry entry it created
```

Settings and the session (open tabs and windows) are stored in `%APPDATA%\mdview\` (`~/.config/mdview/` on Linux). Set `MDVIEW_DATA_DIR` to use another folder. `perf.log` there records startup timings (last 200 lines only) and can be deleted.

## Building

Requirements: Rust **1.96 or newer** (MSVC toolchain on Windows).

```sh
cargo build --release      # target/release/mdview.exe and mdview-open.exe
cargo test --release
```

Windows is the main platform. The code also has Linux paths (GTK file dialog, KSNI tray icon, `~/.config`), but they get far less testing.

Developer switches:

```sh
mdview --render out.png --open a.md [--dark] [--lang en] …   # draw off-screen to a PNG; all options in src/offscreen.rs
MDVIEW_PERF=1 mdview a.md                                     # print first-frame timing to stderr
MDVIEW_CLOSE_AFTER=1500 mdview a.md                           # act as if the window was closed after 1.5 s
MDVIEW_LANG=ja mdview                                         # force an interface language
```

Point `MDVIEW_DATA_DIR` at a temporary folder when testing so your real settings are not touched.

## Translations

The source strings are Traditional Chinese; English, Japanese and Korean are compiled into the executable. Every new interface string needs all four languages:

- `.slint` files: write `@tr("…")` and add an entry to each `translations/{en,ja,ko}/LC_MESSAGES/mdview.po`
- Rust: add a row to the table in `src/i18n.rs` (four languages side by side) and read it with `i18n::t` / `i18n::f`
- Update the table in [docs/i18n.md](docs/i18n.md)

The tests fail on empty strings, mismatched `{0}` placeholders, untranslated Chinese in `.slint` files, and missing or extra `.po` entries. See [CONTRIBUTING.md](CONTRIBUTING.md) for adding a new language.

## Patched Slint in `vendor/`

`Cargo.toml` patches four Slint 1.18.1 crates (`[patch.crates-io]`); each folder has a `PATCHED.md` with the details.

| Crate | What changed | Why |
|---|---|---|
| i-slint-backend-winit | Windows redraw region; wait for `DwmFlush` before presenting; keep tracking the pointer while the app handles a drag itself | Restoring from the taskbar redraws fully; scrolling doesn't tear; clicking right after a selection lands in the right place |
| i-slint-renderer-software | Synthetic italic for CJK fonts | Otherwise `*italic*` is invisible in Chinese text |
| i-slint-core | StyledText only takes mouse events on links; `font@line-height`; inline highlight backgrounds; app-defined background ranges; which text element and character is under the pointer; shortcuts still work after the focused element is removed | Selecting across blocks, line spacing, `<mark>`, search, shortcuts after switching tabs |
| i-slint-common | Background color style for StyledText | Highlights |

The folders also carry a few measurement probes and input tweaks that this app does not use; they are left in place to keep future Slint upgrades easy to compare.

## Credits

- [Slint](https://slint.dev) — UI toolkit, used under the Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0

  [<img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60">](https://slint.dev)
- [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark), [mermaid-rs-renderer](https://crates.io/crates/mermaid-rs-renderer), [resvg](https://github.com/linebender/resvg), [image](https://github.com/image-rs/image)
- Interface icons from [Lucide](https://lucide.dev) (ISC). The ribbon app icon is original.

## License

[MIT](LICENSE) for MD Viewer itself. The patched Slint crates in `vendor/` keep Slint's own license (GPL-3.0-only OR Slint Royalty-free 2.0 OR Slint Software 3.0); see [NOTICE](NOTICE).
