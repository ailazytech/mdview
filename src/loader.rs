//! 開檔：先解析第一段就畫，其餘在事件迴圈的空檔一段一段補。重新載入（要保持畫面位置）時，
//! 大檔也是一段一段解析，全部好了才一次換上去。

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc};

use crate::blocks::BlockModel;
use crate::columns::Col;
use crate::{chunks, preview, AppWindow, PreviewBlock};

/// 流程圖畫好要通知誰：一欄一個
pub fn owner(slot: usize) -> (usize, i32) { (slot, -1) }

pub struct Doc {
    pub text: String,
    pub root: PathBuf,
    pub name: String,
}

struct Job {
    ui: slint::Weak<AppWindow>,
    doc: Doc,
    defs: String,
    left: VecDeque<Range<usize>>,
    /// 重新載入：先收在這裡，全部好了再換
    staging: Option<Vec<PreviewBlock>>,
}

// 下面的 `slot`：哪個視窗的哪一欄（`Ctl::slot`），除以 2 的餘數就是欄
thread_local! {
    static JOB: RefCell<HashMap<usize, Job>> = RefCell::new(HashMap::new());
    static GENERATION: RefCell<HashMap<usize, u64>> = RefCell::new(HashMap::new());
}

fn parse(doc: &Doc, defs: &str, range: Range<usize>, whole: bool) -> Vec<PreviewBlock> {
    let joined;
    let text = if whole || defs.is_empty() { &doc.text[range] } else { joined = format!("{}\n\n{defs}", &doc.text[range]); &joined };
    preview::blocks_deferred(text, Some((&doc.root, &doc.name)))
}

fn install(col: Col, blocks: Vec<PreviewBlock>) {
    if let Some(v) = preview::sync(&col.blocks(), blocks) { col.set_blocks(ModelRc::new(BlockModel::new(v))); }
}

fn generation(slot: usize) -> u64 { GENERATION.with(|g| g.borrow().get(&slot).copied().unwrap_or(0)) }

/// 丟掉還沒做完的
pub fn cancel(slot: usize) {
    GENERATION.with(|g| *g.borrow_mut().entry(slot).or_default() += 1);
    JOB.with(|j| j.borrow_mut().remove(&slot));
}

/// 原文模式：一行一塊，一次放進去
pub fn show_source(ui: &AppWindow, slot: usize, text: &str) {
    cancel(slot);
    install(Col { ui, i: slot % 2 }, preview::source_blocks(text));
    crate::perf::mark("parsed");
    crate::startup::after_first_frame(crate::perf::loaded);
}

/// 在 `slot` 那一欄顯示一份文件。`keep`＝重新載入同一份（畫面位置不能跳）；`scroll`＝要回到的捲動位置
pub fn show(ui: &AppWindow, slot: usize, doc: Doc, keep: bool, scroll: f32) {
    cancel(slot);
    // 要回到很下面的位置時，第一段要蓋得到那裡（寧可多估）
    let first = chunks::FIRST + (scroll.max(0.0) as usize) * 8;
    let mut left: VecDeque<_> = chunks::split(&doc.text, if keep { chunks::REST } else { first }, chunks::REST).into();
    let whole = left.len() == 1;
    let defs = if whole { String::new() } else { chunks::definitions(&doc.text) };
    let head = left.pop_front().unwrap_or(0..0);
    let blocks = crate::diagram::in_preview(owner(slot), || parse(&doc, &defs, head, whole));
    let staging = if keep && !whole {
        Some(blocks)
    } else {
        install(Col { ui, i: slot % 2 }, blocks);
        None
    };
    crate::perf::mark("parsed");
    if left.is_empty() { return; }
    JOB.with(|j| j.borrow_mut().insert(slot, Job { ui: ui.as_weak(), doc, defs, left, staging }));
    let at = generation(slot);
    crate::startup::after_first_frame(move || schedule(slot, at, 8));
}

fn schedule(slot: usize, at: u64, delay: u64) {
    slint::Timer::single_shot(Duration::from_millis(delay), move || {
        if generation(slot) == at && step(slot) { schedule(slot, at, 1); }
    });
}

/// 做一段；還有沒做完的回傳 true
fn step(slot: usize) -> bool {
    let Some(mut job) = JOB.with(|j| j.borrow_mut().remove(&slot)) else { return false };
    let Some(ui) = job.ui.upgrade() else { return false };
    let Some(range) = job.left.pop_front() else { return false };
    let blocks = crate::diagram::in_preview_more(owner(slot), || parse(&job.doc, &job.defs, range, false));
    let col = Col { ui: &ui, i: slot % 2 };
    match job.staging.as_mut() {
        Some(s) => s.extend(blocks),
        None => {
            let model = col.blocks();
            if let Some(v) = model.as_any().downcast_ref::<BlockModel>() { v.extend(blocks); }
        }
    }
    if job.left.is_empty() {
        if let Some(s) = job.staging.take() { install(col, s); }
        crate::perf::loaded();
        return false;
    }
    JOB.with(|j| j.borrow_mut().insert(slot, job));
    true
}

/// 馬上把剩下的做完（跳到標題要整份都在）
pub fn finish(slot: usize) {
    while step(slot) {}
}

/// 還有沒做完的段落
pub fn pending(slot: usize) -> bool { JOB.with(|j| j.borrow().contains_key(&slot)) }

/// 清掉畫面上的內容
pub fn clear(ui: &AppWindow, slot: usize) {
    cancel(slot);
    Col { ui, i: slot % 2 }.set_blocks(ModelRc::new(BlockModel::default()));
}
