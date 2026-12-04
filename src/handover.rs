//! `mdview` 和轉交小程式 `mdview-open` 共用的部分，只用 std 和 Windows API：
//! 資料夾位置、把路徑交給常駐的行程、perf.log 每行的時間和版本。

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 設定、分頁紀錄、perf.log 放哪裡
pub fn data_dir() -> PathBuf {
    if let Some(v) = std::env::var_os("MDVIEW_DATA_DIR").filter(|v| !v.is_empty()) { return v.into(); }
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("mdview")
}

/// 把路徑交給拿著鎖的那個行程；它回 `mdview:ok` 才算。
/// `instance.port` 是「埠號 token」，交的時候帶 token（見 `instance.rs`）；只有埠號的是 1.1.0 以前的常駐程式寫的，照舊格式交
pub fn hand_over(dir: &Path, paths: &[PathBuf]) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join("instance.port")) else { return false };
    let mut fields = text.split_whitespace();
    let Some(port) = fields.next().and_then(|s| s.parse::<u16>().ok()) else { return false };
    let line = match fields.next() {
        Some(token) => format!("mdview:{token}:{}\n", json_list(paths)),
        None => format!("mdview:{}\n", json_list(paths)),
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(250)) else { return false };
    // 主執行個體可能還在開視窗：回覆等久一點（連線會排在佇列裡）
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    allow_foreground();
    if stream.write_all(line.as_bytes()).is_err() { return false; }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "mdview:ok"
}

/// 路徑清單寫成一行 JSON（不是 Unicode 的路徑送不了，略過）
pub fn json_list(paths: &[PathBuf]) -> String {
    let mut out = String::from("[");
    for p in paths.iter().filter_map(|p| p.to_str()) {
        if out.len() > 1 { out.push(','); }
        out.push('"');
        for c in p.chars() {
            match c {
                '"' | '\\' => { out.push('\\'); out.push(c); }
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push(']');
    out
}

/// Windows 只讓前景行程搶焦點：剛被使用者點開的是這個行程，把資格讓給常駐的那個
fn allow_foreground() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" { fn AllowSetForegroundWindow(process: u32) -> i32; }
        // SAFETY：沒有指標參數；-1 是「任何行程」
        unsafe { AllowSetForegroundWindow(u32::MAX) };
    }
}

/// perf.log 的一行：前面加當地時間和版本
pub fn stamp(line: &str) -> String {
    let (h, m, s) = clock();
    format!("{h:02}:{m:02}:{s:02} {} {line}", env!("MDVIEW_COMMIT"))
}

/// 只接在檔尾、不整理（交路徑的行程用：常駐行程可能同時在寫）
pub fn append(line: &str) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("perf.log")) {
        let _ = f.write_all(format!("{}\n", stamp(line)).as_bytes());
    }
}

// 轉交小程式只經由 clock 用到（Windows 上不用）
#[cfg_attr(windows, allow(dead_code))]
pub fn unix_ms() -> u128 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) }

/// 現在的當地時間（時、分、秒）
#[cfg(windows)]
fn clock() -> (u32, u32, u32) {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime { year: u16, month: u16, weekday: u16, day: u16, hour: u16, minute: u16, second: u16, ms: u16 }
    #[link(name = "kernel32")]
    extern "system" { fn GetLocalTime(time: *mut SystemTime); }
    let mut t = SystemTime::default();
    // SAFETY：指標指到活著的區域變數，大小和 SYSTEMTIME 一樣
    unsafe { GetLocalTime(&mut t) };
    (t.hour.into(), t.minute.into(), t.second.into())
}

#[cfg(unix)]
fn clock() -> (u32, u32, u32) {
    // struct tm 開頭三個欄位是秒、分、時；後面留足夠空間
    #[repr(C)]
    struct Tm { second: i32, minute: i32, hour: i32, rest: [u64; 16] }
    extern "C" { fn localtime_r(time: *const std::ffi::c_long, out: *mut Tm) -> *mut Tm; }
    let now = (unix_ms() / 1000) as std::ffi::c_long;
    let mut t = Tm { second: 0, minute: 0, hour: 0, rest: [0; 16] };
    // SAFETY：兩個指標都指到活著的區域變數，Tm 比系統的 struct tm 大
    unsafe { localtime_r(&now, &mut t) };
    (t.hour as u32, t.minute as u32, t.second as u32)
}

/// 這個行程從建立到現在幾毫秒
#[cfg(windows)]
pub fn process_age_ms() -> Option<f64> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime { low: u32, high: u32 }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(process: isize, creation: *mut FileTime, exit: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
        fn GetSystemTimeAsFileTime(time: *mut FileTime);
    }
    let (mut created, mut e, mut k, mut u, mut now) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY：四個指標都指到活著的區域變數
    let ok = unsafe {
        GetSystemTimeAsFileTime(&mut now);
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut e, &mut k, &mut u)
    };
    let t = |f: FileTime| (u64::from(f.high) << 32) | u64::from(f.low);
    (ok != 0).then(|| t(now).saturating_sub(t(created)) as f64 / 10_000.0)
}

/// Linux：/proc 的啟動時刻單位是 1/100 秒，所以只有 10ms 的精度
#[cfg(target_os = "linux")]
pub fn process_age_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let ticks: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    let up: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    Some(((up - ticks / 100.0) * 1000.0).max(0.0))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn process_age_ms() -> Option<f64> { None }
