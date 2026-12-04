//! 第一個畫面畫完之後才做的事（不是第一屏必要的都排在這裡）。

use std::cell::{Cell, RefCell};

type Later = Box<dyn FnOnce()>;

thread_local! {
    static DONE: Cell<bool> = const { Cell::new(false) };
    static QUEUE: RefCell<Vec<Later>> = const { RefCell::new(Vec::new()) };
}

/// 第一個畫面已經畫完就當場做
pub fn after_first_frame(f: impl FnOnce() + 'static) {
    if DONE.with(Cell::get) { f(); } else { QUEUE.with(|q| q.borrow_mut().push(Box::new(f))); }
}

/// 第一個畫面畫完（或背景啟動、沒有畫面可等）；叫第二次以後沒事
pub fn first_frame_done() {
    if DONE.with(|d| d.replace(true)) { return; }
    for f in QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut())) { f(); }
}

/// winit 的重畫事件：等這次畫完（事件處理完）再記錄、做排隊的事
pub fn redraw() {
    crate::perf::mark("redraw-event");
    if DONE.with(Cell::get) && !crate::perf::waiting_paint() { return; }
    slint::Timer::single_shot(std::time::Duration::ZERO, || {
        crate::perf::painted();
        first_frame_done();
    });
}
