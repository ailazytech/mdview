//! 「開啟方式」指到的轉交小程式：不連介面函式庫，載入快。
//! 有常駐的 mdview 就把路徑交給它就結束；沒有、或常駐的比較舊，就啟動旁邊的 mdview 帶著同樣的參數
//! （比較舊的由它接手）。同一個資料夾的兩個執行檔是一起編的，所以拿自己的建置去比。

#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../handover.rs"]
mod handover;

use std::ffi::OsString;
use std::fs::TryLockError;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn main() {
    let start = Instant::now();
    let age = handover::process_age_ms().unwrap_or(0.0);
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let name = if cfg!(windows) { "mdview.exe" } else { "mdview" };
    let main = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or_else(|| PathBuf::from(name));
    // 帶選項的（--register、--background…）原樣交給主程式
    if !args.iter().any(|a| a.to_string_lossy().starts_with("--")) && resident_took(&args, &main) {
        // 交完才記，寫完就結束
        handover::append(&format!("open main={age:.1} handed={:.1}", age + start.elapsed().as_secs_f64() * 1000.0));
        return;
    }
    if let Err(e) = std::process::Command::new(&main).args(&args).spawn() {
        eprintln!("啟動 {} 失敗：{e}", main.display());
        std::process::exit(1);
    }
}

/// 有主執行個體（鎖被拿著）、不比旁邊的主程式舊，而且它收下了
fn resident_took(args: &[OsString], main: &Path) -> bool {
    let dir = handover::data_dir();
    let Ok(lock) = std::fs::OpenOptions::new().write(true).open(dir.join("instance.lock")) else { return false };
    if !matches!(lock.try_lock(), Err(TryLockError::WouldBlock)) { return false; }
    let paths: Vec<PathBuf> = args.iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.into())).collect();
    // 它可能剛拿到鎖、埠號還沒寫好，等一下再試
    let until = Instant::now() + Duration::from_millis(1500);
    loop {
        let peer = handover::ask_version(&dir);
        if peer.older_than(&handover::Build::this()) && main.is_file() { return false; }
        if peer != handover::Peer::Unreachable && handover::hand_over(&dir, &paths) { return true; }
        if Instant::now() >= until { return false; }
        std::thread::sleep(Duration::from_millis(15));
    }
}
