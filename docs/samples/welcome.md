# Welcome to MD Viewer

A **read-only** viewer for Markdown and JSON. It opens in a blink, stays out of your way, and never edits your files.

## What it handles

- Headings, lists, quotes, `inline code` and [links](#what-it-handles)
- ~~Strikethrough~~, ==highlights== and <ins>underlines</ins>
- [x] Task lists
- [ ] Images, tables and diagrams
- CJK-friendly emphasis: **重點：**粗體 works next to full-width punctuation

> Tip: press **Ctrl+F** to search, **Ctrl+\\** to split the window, and **Ctrl+Shift+L** to switch between light and dark.

| Shortcut | Action |
|---|---|
| Ctrl+O | Open a file |
| Ctrl+W | Close the tab |
| Ctrl+Shift+T | Reopen a closed tab |

```mermaid
flowchart LR
  A[Double-click a .md file] --> B{Already running?}
  B -- yes --> C[Open as a new tab]
  B -- no --> D[Start and show it]
```

```rust
fn main() {
    println!("Hello, Markdown!");
}
```
