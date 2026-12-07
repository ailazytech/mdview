//! md 的原文模式：同一個位置改看 Markdown 原始碼（一行一塊，框選、搜尋照 md 那一套）。
//! 切換時畫面最上面的區塊和原文的那一行互相對上。

use crate::app::Ctl;
use crate::preview;

impl Ctl {
    /// Ctrl+U、狀態列的「原文」。JSON 分頁是它自己的原文切換
    pub fn toggle_source(&self, c: usize) {
        let Some(ui) = self.ui() else { return };
        let tab = { let st = self.st.borrow(); st.tab_of(c).and_then(|i| st.tabs.get(i).map(|t| (i, t.path.clone(), t.raw[c] != 0))) };
        let Some((i, path, source)) = tab else { return };
        if crate::json::is_json(&path) { return self.json_act(c, 6, 0); }
        let col = self.col(&ui, c);
        // 在最上面就停在最上面
        let top = (col.scroll_y() < -0.5).then(|| self.top_item(&ui, c)).flatten();
        let target = top.and_then(|top| {
            let bytes = std::fs::read(&path).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let map = preview::source_map(text);
            let lines = |a: usize, z: usize| text.as_bytes()[a..z.max(a)].iter().filter(|&&b| b == b'\n').count();
            if !source { return map.get(top).map(|b| lines(0, b.range.start)); }
            // 原文第 `top` 行 → 從那一行或之前開始的最後一塊
            let (mut best, mut at, mut line) = (0, 0, 0);
            for (k, b) in map.iter().enumerate() {
                line += lines(at, b.range.start);
                at = at.max(b.range.start);
                if line > top { break; }
                best = k;
            }
            Some(best)
        });
        if let Some(t) = self.st.borrow_mut().tabs.get_mut(i) { t.raw[c] = u8::from(!source); t.scroll[c] = 0.0; }
        self.load_view_at(c, true, true);
        crate::loader::finish(self.slot(c));
        match target {
            Some(n) if n > 0 => {
                let model = col.blocks();
                i_slint_core::model::request_listview_anchor(&model, n, 0 as _);
                col.set_scroll_y(col.scroll_y() - 0.5);
            }
            _ => col.set_scroll_y(0.0),
        }
        self.save_session();
    }
}
