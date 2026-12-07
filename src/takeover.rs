//! 接手比自己舊的常駐：新協定的請它結束（它自己存工作階段），舊版不認得訊息，只能從外面結束它的行程。
//! 只在拿不到 `instance.lock` 而且對方比較舊時才會走到。

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::handover::{self, Build, Peer};

/// 從外面結束正在聽 `port` 的 mdview。給了 PID 就一定要是它
pub type End<'a> = dyn Fn(u16, Option<u32>) -> Result<(), String> + 'a;

pub enum Outcome {
    /// 鎖拿到了。`old`＝舊版版本號；`gate` 拿到埠號寫好再放
    Taken { old: Option<String>, gate: File },
    /// 排隊的時候情況變了（別的行程接手好了）：重新問
    Changed,
    Failed,
}

/// `lock`＝開著的 `instance.lock`
pub fn run(dir: &Path, lock: &File, me: &Build, end: &End) -> Outcome {
    let start = Instant::now();
    let ms = || start.elapsed().as_secs_f64() * 1000.0;
    let failed = |why: &str| { handover::append_to(dir, &format!("takeover failed why={why} took={:.1}", ms())); Outcome::Failed };
    let Ok(gate) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("takeover.lock")) else { return failed("gate") };
    if !wait_lock(&gate, Duration::from_secs(10)) { return failed("gate-busy"); }
    // 排到了再問一次：前一個排隊的可能已經接手
    let peer = handover::ask_version(dir);
    if !peer.older_than(me) { return Outcome::Changed; }
    let Some(port) = handover::port(dir) else { return Outcome::Changed };
    // 舊版寫紀錄檔是先刪再改名，剛好在中間結束它會掉整份：先留一份在手上
    let kept: Vec<(PathBuf, Option<Vec<u8>>)> = ["session.json", "settings.json"].map(|n| { let p = dir.join(n); let data = valid_json(&p); (p, data) }).into();
    let (old, how) = match peer {
        Peer::Running { build, pid } => {
            if !handover::ask_quit(dir) { return failed("busy"); }
            if wait_lock(lock, Duration::from_secs(3)) { (Some(build.version), "quit") } else {
                // 說要結束卻卡住（紀錄已經存了）
                if let Err(e) = end(port, Some(pid)) { return failed(&e); }
                if !wait_lock(lock, Duration::from_secs(3)) { return failed("lock"); }
                (Some(build.version), "quit+kill")
            }
        }
        _ => {
            if let Err(e) = end(port, None) { return failed(&e); }
            if !wait_lock(lock, Duration::from_secs(3)) { return failed("lock"); }
            (None, "kill")
        }
    };
    for (path, data) in kept {
        if let Some(data) = data { if valid_json(&path).is_none() { let _ = std::fs::write(&path, data); } }
    }
    handover::append_to(dir, &format!("takeover from={} how={how} took={:.1}", old.as_deref().unwrap_or("old"), ms()));
    Outcome::Taken { old, gate }
}

fn valid_json(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok().filter(|d| serde_json::from_slice::<serde::de::IgnoredAny>(d).is_ok())
}

fn wait_lock(file: &File, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        match file.try_lock() {
            Ok(()) => return true,
            Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => return false,
        }
    }
}

/// 查系統：正在 127.0.0.1:`port` 聽的行程，而且執行檔叫 mdview 才結束它
pub fn end_process(port: u16, expect: Option<u32>) -> Result<(), String> {
    let pid = imp::listener(port).ok_or("no-listener")?;
    if pid == std::process::id() || expect.is_some_and(|e| e != pid) { return Err(format!("wrong-pid-{pid}")); }
    imp::end(pid, port)
}

#[cfg(windows)]
mod imp {
    const AF_INET: u32 = 2;
    const LISTENER_TABLE: i32 = 3; // TCP_TABLE_OWNER_PID_LISTENER
    const INSUFFICIENT_BUFFER: u32 = 122;
    const TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const QUERY_LIMITED: u32 = 0x1000;

    #[link(name = "iphlpapi")]
    extern "system" { fn GetExtendedTcpTable(table: *mut u32, size: *mut u32, order: i32, family: u32, class: i32, reserved: u32) -> u32; }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(process: isize, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn TerminateProcess(process: isize, code: u32) -> i32;
        fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
        fn CloseHandle(handle: isize) -> i32;
    }

    pub fn listener(port: u16) -> Option<u32> {
        let mut size = 0u32;
        let mut table: Vec<u32> = Vec::new();
        // 第一次問要多大；表在兩次之間變大就再來
        for _ in 0..5 {
            let ptr = if table.is_empty() { std::ptr::null_mut() } else { table.as_mut_ptr() };
            // SAFETY：`size` 是緩衝區的位元組數（第一次是 0、指標是空的）
            match unsafe { GetExtendedTcpTable(ptr, &mut size, 0, AF_INET, LISTENER_TABLE, 0) } {
                0 if !table.is_empty() => {
                    // MIB_TCPTABLE_OWNER_PID：筆數，之後每筆 6 個 u32（狀態、本機位址、本機埠、遠端位址、遠端埠、PID）；位址和埠是網路位元組順序
                    let local = u32::from_ne_bytes([127, 0, 0, 1]);
                    return table[1..].chunks_exact(6).take(table[0] as usize)
                        .find(|r| r[1] == local && u16::from_be(r[2] as u16) == port).map(|r| r[5]);
                }
                INSUFFICIENT_BUFFER => table = vec![0; (size as usize).div_ceil(4)],
                _ => return None,
            }
        }
        None
    }

    pub fn end(pid: u32, port: u16) -> Result<(), String> {
        // SAFETY：沒有指標參數
        let process = unsafe { OpenProcess(TERMINATE | SYNCHRONIZE | QUERY_LIMITED, 0, pid) };
        if process == 0 { return Err(format!("open-{pid}")); }
        let result = (|| {
            let mut name = [0u16; 1024];
            let mut len = name.len() as u32;
            // SAFETY：`len` 是緩衝區的字數
            if unsafe { QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut len) } == 0 { return Err(format!("name-{pid}")); }
            let path = String::from_utf16_lossy(&name[..len as usize]);
            if !path.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("mdview.exe")) { return Err(format!("not-mdview-{pid}")); }
            // 拿著把手之後 PID 不會換人：再確認一次聽的還是它
            if listener(port) != Some(pid) { return Err(format!("moved-{pid}")); }
            // SAFETY：把手還開著
            if unsafe { TerminateProcess(process, 0) } == 0 { return Err(format!("terminate-{pid}")); }
            // SAFETY：同上
            if unsafe { WaitForSingleObject(process, 3000) } != 0 { return Err(format!("still-running-{pid}")); }
            Ok(())
        })();
        // SAFETY：只關一次
        unsafe { CloseHandle(process) };
        result
    }
}

#[cfg(target_os = "linux")]
mod imp {
    pub fn listener(port: u16) -> Option<u32> {
        // /proc/net/tcp：本機位址是 16 進位、狀態 0A＝在聽
        let want = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
        let table = std::fs::read_to_string("/proc/net/tcp").ok()?;
        let inode = table.lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&want.as_str()) && f.get(3) == Some(&"0A")).then(|| f.get(9).map(|i| format!("socket:[{i}]"))).flatten()
        })?;
        std::fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            std::fs::read_dir(e.path().join("fd")).ok()?.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t.as_os_str() == inode.as_str())).then_some(pid)
        })
    }

    pub fn end(pid: u32, _port: u16) -> Result<(), String> {
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).map_err(|_| format!("name-{pid}"))?;
        // 執行檔被換掉的行程，名稱後面會多「 (deleted)」
        let name = exe.file_name().and_then(|n| n.to_str()).map(|n| n.trim_end_matches(" (deleted)"));
        if name != Some("mdview") { return Err(format!("not-mdview-{pid}")); }
        extern "C" { fn kill(pid: i32, signal: i32) -> i32; }
        // SAFETY：沒有指標參數；9＝SIGKILL
        if unsafe { kill(pid as i32, 9) } != 0 { return Err(format!("terminate-{pid}")); }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn listener(_port: u16) -> Option<u32> { None }
    pub fn end(_pid: u32, _port: u16) -> Result<(), String> { Err("unsupported".into()) }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn never_ends_other_programs() {
        let own = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = own.local_addr().unwrap().port();
        assert_eq!(imp::listener(port), Some(std::process::id()));
        assert!(end_process(port, None).unwrap_err().starts_with("wrong-pid"), "不結束自己");
        // 測試程式不叫 mdview
        assert!(imp::end(std::process::id(), port).unwrap_err().starts_with("not-mdview"));
        drop(own);
        assert_eq!(end_process(port, None).unwrap_err(), "no-listener");
    }
}
