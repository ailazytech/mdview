//! `mdview` 和轉交小程式 `mdview-open` 共用的部分，只用 std 和 Windows API：
//! 資料夾位置、把路徑交給常駐的行程、問它是哪個建置、perf.log 每行的時間和版本。
//!
//! 協定（本機 TCP，一個連線一行問、一行答）。`instance.port` 是「埠號 token」，每一行都帶 token：
//! - `mdview:<token>:["路徑",…]` → `mdview:ok`
//! - `mdview:<token>:version?` → `mdview:version <版本> <建置時間> <PID>`
//! - `mdview:<token>:quit` → `mdview:ok`（存好工作階段、要結束了）或 `mdview:busy`（現在結束不了，沒有結束）
//! - token 不對或看不懂 → `mdview:denied`
//!
//! 舊版常駐：1.1.0 以前的埠號檔只有埠號，照不帶 token 的 `mdview:<指令>` 送；
//! 1.1.1 以前的只認路徑清單，其他的行讀完不回、直接關連線（＝[`Peer::Legacy`]）。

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

/// 版本加建置時間：分得出兩個執行檔誰比較新
#[derive(Debug, Clone, PartialEq)]
pub struct Build { pub version: String, pub built: u64 }

impl Build {
    pub fn this() -> Self { Self { version: env!("CARGO_PKG_VERSION").into(), built: env!("MDVIEW_BUILT").parse().unwrap_or(0) } }

    /// 版本號大的比較新；版本號一樣比建置時間。完全一樣不算比較新
    pub fn newer_than(&self, other: &Build) -> bool {
        let key = |b: &Build| {
            let mut n = b.version.split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0));
            ([(); 3].map(|()| n.next().unwrap_or(0)), b.built)
        };
        key(self) > key(other)
    }
}

/// 問常駐的行程是哪個建置，問到什麼
#[derive(Debug, PartialEq)]
pub enum Peer {
    /// 沒有埠號、連不上
    Unreachable,
    /// 連上了但沒在時間內回，或回了看不懂的東西：不知道新舊，不能動它
    Silent,
    /// 讀完就關連線：不認得這個問題的舊版
    Legacy,
    Running { build: Build, pid: u32 },
}

impl Peer {
    /// `me` 該不該取代它
    pub fn older_than(&self, me: &Build) -> bool {
        match self { Peer::Legacy => true, Peer::Running { build, .. } => me.newer_than(build), Peer::Unreachable | Peer::Silent => false }
    }
}

/// `instance.port`：「埠號 token」。只有埠號的是還沒有 token 的舊版（1.1.0 以前）常駐寫的
fn endpoint(dir: &Path) -> Option<(u16, Option<String>)> {
    let text = std::fs::read_to_string(dir.join("instance.port")).ok()?;
    let mut fields = text.split_whitespace();
    let port = fields.next()?.parse().ok()?;
    Some((port, fields.next().map(str::to_string)))
}

/// `instance.port` 裡記的埠號
// 轉交小程式用不到
#[allow(dead_code)]
pub fn port(dir: &Path) -> Option<u16> { endpoint(dir).map(|(port, _)| port) }

/// 送一個指令、讀一行回覆。`None`＝連不上或送不出去；`Some(Err)`＝等不到回覆；空字串＝對方沒回就關了
fn exchange(dir: &Path, command: &str) -> Option<std::io::Result<String>> {
    let (port, token) = endpoint(dir)?;
    let line = match token {
        Some(token) => format!("mdview:{token}:{command}\n"),
        None => format!("mdview:{command}\n"),
    };
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(250)).ok()?;
    // 主執行個體可能還在開視窗：回覆等久一點（連線會排在佇列裡）
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    stream.write_all(line.as_bytes()).ok()?;
    let mut reply = String::new();
    Some(BufReader::new(stream).read_line(&mut reply).map(|_| reply.trim().to_string()))
}

/// 把路徑交給拿著鎖的那個行程；它回 `mdview:ok` 才算
pub fn hand_over(dir: &Path, paths: &[PathBuf]) -> bool {
    allow_foreground();
    matches!(exchange(dir, &json_list(paths)), Some(Ok(r)) if r == "mdview:ok")
}

pub fn ask_version(dir: &Path) -> Peer {
    match exchange(dir, "version?") {
        None => Peer::Unreachable,
        Some(Err(_)) => Peer::Silent,
        Some(Ok(r)) if r.is_empty() => Peer::Legacy,
        Some(Ok(r)) => parse_version(&r).unwrap_or(Peer::Silent),
    }
}

// 轉交小程式用不到
#[allow(dead_code)]
pub fn version_reply(build: &Build, pid: u32) -> String { format!("mdview:version {} {} {pid}", build.version, build.built) }

fn parse_version(reply: &str) -> Option<Peer> {
    let mut f = reply.strip_prefix("mdview:version ")?.split(' ');
    let build = Build { version: f.next()?.into(), built: f.next()?.parse().ok()? };
    Some(Peer::Running { build, pid: f.next()?.parse().ok()? })
}

/// 請它結束。回 `false`＝它說現在結束不了。回覆可能還沒送到它就結束了，所以沒回也算送到了，由呼叫端看鎖有沒有放開
// 轉交小程式用不到
#[allow(dead_code)]
pub fn ask_quit(dir: &Path) -> bool { !matches!(exchange(dir, "quit"), Some(Ok(r)) if r == "mdview:busy") }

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
pub fn append(line: &str) { append_to(&data_dir(), line) }

pub fn append_to(dir: &Path, line: &str) {
    let _ = std::fs::create_dir_all(dir);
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
