//! 狀態列右邊的字數：md 是字數（滑過看細項）、有選取時是選取的字數；JSON 是節點數和檔案大小。
//! md 的字數在第一個畫面之後丟到背景執行緒算。

use crate::i18n::{self, Key};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use slint::SharedString;

use crate::app::Ctl;
use crate::windows;
use crate::wordcount::{self, group, Stats};

#[derive(Debug, Clone, Copy, Default)]
enum Shown {
    #[default]
    Nothing,
    Markdown(Stats),
    Json { nodes: usize, bytes: u64 },
}

#[derive(Default)]
pub struct Counts {
    cols: [RefCell<Shown>; 2],
    /// 換了內容就加一，舊的背景結果丟掉
    generation: [Cell<u64>; 2],
    /// 目前選取的字數（在有焦點的那一欄）
    selected: Cell<usize>,
}

impl Ctl {
    /// 這一欄要換內容了。`keep`＝同一份重新載入：舊數字留到新的算好
    pub fn count_reset(&self, c: usize, keep: bool) {
        self.counts.generation[c].set(self.counts.generation[c].get() + 1);
        self.counts.selected.set(0);
        if !keep { *self.counts.cols[c].borrow_mut() = Shown::Nothing; }
        self.show_count();
    }

    pub fn counts_focus_changed(&self) { self.counts.selected.set(0); }

    pub fn count_markdown(&self, c: usize, path: PathBuf) {
        let (id, at) = (self.id, self.counts.generation[c].get());
        crate::startup::after_first_frame(move || {
            if windows::get(id).is_none_or(|ctl| ctl.counts.generation[c].get() != at) { return; }
            std::thread::spawn(move || {
                let Ok(bytes) = std::fs::read(&path) else { return };
                let stats = wordcount::markdown(&String::from_utf8_lossy(&bytes));
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ctl) = windows::get(id) else { return };
                    if ctl.counts.generation[c].get() != at { return; }
                    *ctl.counts.cols[c].borrow_mut() = Shown::Markdown(stats);
                    ctl.show_count();
                });
            });
        });
    }

    pub fn count_json(&self, c: usize, parsed: Option<(usize, u64)>) {
        *self.counts.cols[c].borrow_mut() = parsed.map_or(Shown::Nothing, |(nodes, bytes)| Shown::Json { nodes, bytes });
        self.show_count();
    }

    /// 在內容區按下左鍵：之前的選取不算數了
    pub fn selection_clear(&self) {
        i_slint_core::items::take_last_selection();
        if self.counts.selected.replace(0) != 0 { self.show_count(); }
    }

    /// 左鍵放開、事件處理完：看看選了什麼
    pub fn selection_read(&self) {
        let Some(ui) = self.ui() else { return };
        // 搜尋框裡選的字不算
        let n = if ui.get_typing() >= 0 { 0 } else { wordcount::selection(&i_slint_core::items::last_selection()) };
        if self.counts.selected.replace(n) != n { self.show_count(); }
    }

    /// 狀態列顯示有焦點那一欄的數字
    pub fn show_count(&self) {
        let Some(ui) = self.ui() else { return };
        let c = self.st.borrow().focus;
        let shown = *self.counts.cols[c].borrow();
        let (text, labels, values) = match shown {
            Shown::Nothing => Default::default(),
            Shown::Json { nodes, bytes } => (i18n::f(i18n::plural(nodes, Key::NodesOne, Key::Nodes), &[&group(nodes), &wordcount::size(bytes)]), String::new(), String::new()),
            Shown::Markdown(s) => {
                let selected = self.counts.selected.get();
                let text = if selected > 0 { i18n::f(Key::SelectedWords, &[&group(selected), &group(s.words)]) } else { i18n::f(i18n::plural(s.words, Key::WordsOne, Key::Words), &[&group(s.words)]) };
                (text, i18n::t(Key::CountLabels).to_string(), [s.words, s.chars, s.chars_no_space, s.paragraphs].map(group).join("\n"))
            }
        };
        ui.set_count(SharedString::from(text));
        ui.set_count_labels(SharedString::from(labels));
        ui.set_count_values(SharedString::from(values));
    }
}
