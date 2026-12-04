//! 啟動和叫出的時間紀錄：一直記在資料夾的 `perf.log`（只留最後 [`KEEP`] 行），寫檔在畫面出來之後、另開執行緒。
//! 數字是「從行程啟動算起的毫秒」，零點是作業系統建立行程的時間。每行開頭是時間和版本。
//! `start …`（一次啟動一行）、`secondary …`（交路徑的行程）、`open …`（轉交小程式 mdview-open）、`received shown=…`／`received painted=…`（常駐行程收到路徑到叫出視窗、到畫完）、
//! `loaded-all …`（長文件、大 JSON 補完）、`restored …`（照紀錄開好其他視窗）。環境變數 `MDVIEW_PERF` 有值時另外在 stderr 印 `first-frame`（量測腳本用）。

use std::sync::Mutex;
use std::time::Instant;

use crate::handover::{append, process_age_ms, stamp, unix_ms};

const KEEP: usize = 200;

pub fn verbose() -> bool { std::env::var_os("MDVIEW_PERF").is_some_and(|v| !v.is_empty()) }

struct Marks {
    /// 進 main 的時刻，和那時候行程已經跑了多久（毫秒）
    start: Instant,
    age: f64,
    list: Vec<(&'static str, f64)>,
}

static MARKS: Mutex<Option<Marks>> = Mutex::new(None);

/// main 的第一行叫一次
pub fn start() {
    let _ = i_slint_core::wheel_timing::STARTUP_MARK.set(mark);
    let age = process_age_ms().unwrap_or(0.0);
    if let Ok(mut m) = MARKS.lock() { *m = Some(Marks { start: Instant::now(), age, list: vec![("main", age)] }); }
}

/// 記一個時間點；同名的只記第一次
pub fn mark(name: &'static str) {
    if let Ok(mut m) = MARKS.lock() {
        if let Some(m) = m.as_mut() {
            if m.list.iter().all(|(n, _)| *n != name) {
                let t = m.age + m.start.elapsed().as_secs_f64() * 1000.0;
                m.list.push((name, t));
            }
        }
    }
}

fn started() -> bool { MARKS.lock().is_ok_and(|m| m.is_some()) }

/// 常駐行程收到路徑的時刻（還沒畫出來）
static RECEIVED: Mutex<Option<Instant>> = Mutex::new(None);
static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 常駐行程收到別的行程交來的路徑
pub fn received() {
    if !started() { return; }
    if let Ok(mut r) = RECEIVED.lock() { *r = Some(Instant::now()); }
}

/// 交來的檔案解析好、視窗叫出來了（還沒重畫）
pub fn revealed() {
    if let Ok(r) = RECEIVED.lock() { if let Some(t) = *r { later(format!("received shown={:.1}", t.elapsed().as_secs_f64() * 1000.0)); } }
}

pub fn waiting_paint() -> bool { RECEIVED.lock().is_ok_and(|r| r.is_some()) }

/// 一次重畫完成：第一次寫啟動紀錄；收到路徑後的第一次寫那一行
pub fn painted() {
    if !started() { return; }
    if !FIRST.swap(true, std::sync::atomic::Ordering::Relaxed) {
        mark("first-frame");
        if verbose() { eprintln!("first-frame {}", unix_ms()); }
        write_start();
    }
    if let Some(t) = RECEIVED.lock().ok().and_then(|mut r| r.take()) {
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if verbose() { eprintln!("received-painted {ms:.1}"); }
        later(format!("received painted={ms:.1}"));
    }
}

/// 長文件分段補完
pub fn loaded() {
    let ms = MARKS.lock().ok().and_then(|m| m.as_ref().map(|m| m.age + m.start.elapsed().as_secs_f64() * 1000.0));
    if let Some(ms) = ms { later(format!("loaded-all at={ms:.1}")); }
}

/// 紀錄裡其他的視窗開好了（還沒畫）
pub fn restored(windows: usize) {
    let ms = MARKS.lock().ok().and_then(|m| m.as_ref().map(|m| m.age + m.start.elapsed().as_secs_f64() * 1000.0));
    if let Some(ms) = ms { later(format!("restored windows={windows} at={ms:.1}")); }
}

/// 交路徑的第二個行程：結束前記一行
pub fn secondary() {
    mark("instance");
    let Ok(m) = MARKS.lock() else { return };
    let Some(m) = m.as_ref() else { return };
    // 交完路徑才寫，寫完就結束
    append(&format!("secondary {}", points(m)));
}

fn points(m: &Marks) -> String { m.list.iter().map(|(n, t)| format!("{n}={t:.1}")).collect::<Vec<_>>().join(" ") }

fn write_start() {
    let Ok(m) = MARKS.lock() else { return };
    let Some(m) = m.as_ref() else { return };
    // 系統字型清單（Slint 開平台時建一次）花的時間，是「多久」不是時間點
    let fonts = i_slint_core::wheel_timing::FONT_COLLECTION_US.load(std::sync::atomic::Ordering::Relaxed);
    later(format!("start {} font-collection-took={:.1}", points(m), fonts as f64 / 1000.0));
}

/// 時間在呼叫的當下取，寫檔丟給別的執行緒
fn later(line: String) {
    let line = stamp(&line);
    std::thread::spawn(move || write(&line));
}

fn write(line: &str) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock();
    let dir = crate::state::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("perf.log");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::write(&path, keep_last(&old, line, KEEP));
}

fn keep_last(old: &str, line: &str, keep: usize) -> String {
    let lines: Vec<&str> = old.lines().collect();
    let mut out = String::new();
    for l in lines.iter().skip((lines.len() + 1).saturating_sub(keep)).chain(std::iter::once(&line)) { out.push_str(l); out.push('\n'); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn log_keeps_last_lines() {
        let mut log = String::new();
        for i in 0..10 { log = keep_last(&log, &i.to_string(), 3); }
        assert_eq!(log, "7\n8\n9\n");
        let line = stamp("x");
        assert!(line.ends_with(" x") && line.as_bytes()[2] == b':' && line.as_bytes()[5] == b':', "{line}");
    }
}
