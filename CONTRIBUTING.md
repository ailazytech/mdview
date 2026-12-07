# Contributing to MD Viewer

**English** · [繁體中文](CONTRIBUTING.zh-TW.md)

Thanks for helping! This page explains how to report problems, how to change the code and what a pull request needs.
By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Reporting problems and ideas

- **Bugs**: use the "Bug report" template with your Windows version, display scale and steps to reproduce. A small `.md` / `.json` file that shows the problem helps a lot (check it has nothing private in it)
- **Features**: open a "Feature request" first and agree on the direction before writing code
- **Translations**: use the "Translation" template — which language, which strings
- **Security issues** (a file that crashes or hangs the app, links that run something, the local handoff port…): **don't open a public issue** — follow [SECURITY.md](SECURITY.md)

## Branches and pull requests

- `main` is always releasable. Cut a branch (`feat/…`, `fix/…`, `docs/…`) and open the PR against `main`
- PR titles follow [Conventional Commits](https://www.conventionalcommits.org/): `feat(json): …`, `fix(search): …`, `docs: …`
- One change per PR; add a line to `CHANGELOG.md` under `[Unreleased]` for anything users will notice

## Setup

You need Windows 10 / 11 and Rust **1.96 or newer** with the MSVC toolchain.

```sh
cargo test --release       # all tests (about a minute; includes off-screen UI event tests)
cargo build --release      # target/release/mdview.exe and mdview-open.exe
```

Use `MDVIEW_DATA_DIR=<temp folder>` while testing so your real settings and session aren't touched. To see the UI without opening a window, draw it to a PNG:

```sh
mdview --render shot.png --size 1100x720 --lang en --open docs/samples/welcome.md
```

All `--render` options (keys, clicks, scrolling, split view, tabs…) are listed at the top of `src/offscreen.rs`.

## Code layout

| Path | What's there |
|---|---|
| `src/main.rs` | Startup: single instance, register / unregister, render mode |
| `src/app.rs` | Controller: tabs, opening files, reload, settings, links |
| `src/loader.rs`, `src/chunks.rs` | Loading: parse the first screen first, the rest in idle time |
| `src/preview.rs` | Markdown → blocks drawn by Slint (headings, lists, tables, images, diagrams) |
| `src/cjk.rs` | CJK-friendly emphasis on top of pulldown-cmark |
| `src/formats.rs`, `formats/formats.json` | Extended formats: underline, highlight, text color, alignment, merged cells |
| `src/diagram.rs`, `src/diagram/` | Mermaid diagrams and images: background rendering, caching, pixel-exact redraws, wheel zoom |
| `src/json/` | JSON: single-pass parser (`tree`), tree view (`view`), source view (`raw`), compare (`diff`) |
| `src/search.rs` | Ctrl+F search and highlighting |
| `src/select.rs`, `src/blocks.rs`, `src/json/select.rs` | Selection and copying: Markdown across blocks, JSON source and tree |
| `src/srcmap.rs`, `src/source.rs` | Mapping the preview back to the Markdown source; the Ctrl+U source view |
| `src/columns.rs`, `src/windows.rs` | Split view, linked scrolling, multiple windows, moving tabs between windows |
| `src/wordcount.rs`, `src/counts.rs` | Word count (Word-compatible) and the status bar |
| `src/instance.rs`, `src/handover.rs`, `src/takeover.rs`, `src/bin/mdview-open.rs` | Single instance, handing paths to the running copy, a newer version taking over an older one |
| `src/resident.rs`, `src/tray.rs`, `src/startup.rs` | Staying in the background, the tray icon, work deferred until after the first frame |
| `src/shell.rs` | Windows "Open with" registration and start at sign-in (HKCU only) |
| `src/i18n.rs`, `translations/` | Interface languages |
| `src/perf.rs` | Startup timing and `perf.log` |
| `src/offscreen.rs` | Off-screen rendering and the UI event test harness |
| `ui/*.slint` | The interface |
| `vendor/` | Patched Slint crates (see each `PATCHED.md`) |

## Rules that keep MD Viewer what it is

A PR that breaks one of these won't be merged:

1. **Read-only.** Never write to the files being viewed
2. **Offline.** No network access; links open in the browser only when the user clicks them, and only `http`, `https` and `mailto`
3. **Fast to the first frame.** Nothing that isn't needed for the first screen runs before it — defer it to `startup.rs` or a background thread. Check `MDVIEW_PERF=1` or `perf.log` before and after
4. **Untrusted input can't hang or crash it.** Files may be huge, deeply nested or hostile: no recursion on input depth, no quadratic loops over input size, heavy work off the UI thread
5. **Four languages.** Every new interface string comes in Traditional Chinese, English, Japanese and Korean (the tests check this)
6. **No admin rights.** Registry changes stay under `HKEY_CURRENT_USER`

## Translations

The source strings are Traditional Chinese.

- **Fix a translation**: edit `translations/<lang>/LC_MESSAGES/mdview.po` (interface) or the row in `src/i18n.rs` (messages), and the table in `docs/i18n.md`
- **Add a string**: `@tr("…")` in `.slint` plus one entry in each `.po`; or one row (four languages) in the `src/i18n.rs` table
- **Add a language**: add a variant to `Lang` in `src/i18n.rs` (with its code, `from_tag`, `from_langid`, `bundle` and `ui_font`), a column to the string table, a `translations/<code>/LC_MESSAGES/mdview.po` with every entry, the name in the language menu in `ui/settings.slint` (and in the allow-list of the `.slint` test at the end of `src/i18n.rs`), and a column in `docs/i18n.md`. Open a "Translation" issue first so we can help

## Releasing (maintainers)

1. Bump the version in `Cargo.toml` and `app.rc` (`FILEVERSION`, `PRODUCTVERSION` and both version strings), then run `cargo build` so `Cargo.lock` follows
2. Move the `[Unreleased]` notes in `CHANGELOG.md` under the new version and date
3. Merge to `main`, wait for CI, then push a tag `v<version>` on `main`
4. `.github/workflows/release.yml` builds, tests and attaches `mdview-<version>-windows-x64.zip` (+ `.sha256`) to a **draft** release
5. Download the zip, check the hash and try it, then paste the changelog into the notes and publish

Release binaries are always built by CI, never on a personal machine.
