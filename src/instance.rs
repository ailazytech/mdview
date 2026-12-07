//! 單一執行個體：主執行個體活著時一直拿著 `instance.lock` 的排他鎖，並在本機埠等別的行程（協定見 [`crate::handover`]）。
//! 拿得到鎖＝自己就是主執行個體，完全不去連埠（上次留下的 `instance.port` 在 Windows 連沒人聽的埠會白等）。
//! 拿不到鎖才問對方是哪個建置：比自己舊就接手（見 [`crate::takeover`]），否則把路徑交給它。
//!
//! 埠是本機任何程式都連得到的，所以 `instance.port` 除了埠號還有一組每次啟動隨機產生的 token，每一行都要帶對才照做：
//! 只有讀得到這個資料夾的（同一個使用者）才能叫它開檔、搶前景、結束。

use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::handover::{self, Build, Peer};
use crate::takeover::{self, End, Outcome};

/// 主執行個體手上的東西：丟掉時刪埠號檔、放鎖
pub struct Guard {
    _lock: Option<File>,
    port_file: PathBuf,
    pub listener: Option<Listener>,
    /// 這次是接手舊版常駐來的：舊版的版本號（舊協定問不到）
    pub replaced: Option<Option<String>>,
}

/// 等別的行程連進來的埠，和它們要帶的 token
pub struct Listener {
    socket: TcpListener,
    token: String,
}

/// 128 位元、每次啟動都不一樣。`RandomState` 的金鑰來自作業系統的亂數，同一個執行緒每建一個換一組
fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut token = String::with_capacity(32);
    for i in 0..2u8 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u8(i);
        h.write_u128(handover::unix_ms());
        h.write_u32(std::process::id());
        token.push_str(&format!("{:016x}", h.finish()));
    }
    token
}

/// 埠號檔：其他使用者讀不到（Windows 的 %APPDATA% 本來就是；Linux 設成 0600）
fn write_port_file(path: &Path, text: &str) {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut f) = options.open(path) { let _ = f.write_all(text.as_bytes()); }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // 只有拿著鎖的那個才刪（不然會刪到別人的）
        if self._lock.is_some() { let _ = std::fs::remove_file(&self.port_file); }
    }
}

pub enum Instance { Primary(Guard), Secondary }

/// `background`：背景啟動，已經有主執行個體就安靜結束，不叫它的視窗、也不接手
pub fn acquire(dir: &Path, paths: &[PathBuf], background: bool) -> Instance { acquire_as(dir, paths, background, &Build::this, &takeover::end_process) }

/// `me`：自己是哪個建置（有常駐時才問）；`end`：從外面結束舊版行程的辦法（測試換掉）
pub fn acquire_as(dir: &Path, paths: &[PathBuf], background: bool, me: &dyn Fn() -> Build, end: &End) -> Instance {
    let _ = std::fs::create_dir_all(dir);
    let port_file = dir.join("instance.port");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).ok();
    let mut replaced = None;
    // 接手時的排隊鎖：拿著到埠號寫好為止，同時啟動的其他行程才不會也去結束舊版
    let mut gate = None;
    let lock = match lock.map(|f| (f.try_lock(), f)) {
        Some((Ok(()), f)) => Some(f),
        Some((Err(TryLockError::WouldBlock), f)) => {
            if background { return Instance::Secondary; }
            let me = me();
            // 主執行個體在：它可能剛拿到鎖、埠號還沒寫好，等一下再試
            let mut until = Instant::now() + Duration::from_millis(1500);
            let mut failed = false;
            loop {
                // 接手失敗過就不再問，照舊交給它
                let peer = if failed { Peer::Silent } else { handover::ask_version(dir) };
                if peer.older_than(&me) {
                    let outcome = takeover::run(dir, &f, &me, end);
                    until = Instant::now() + Duration::from_millis(1500);
                    match outcome {
                        Outcome::Taken { old, gate: g } => { replaced = Some(old); gate = Some(g); break Some(f); }
                        Outcome::Changed => {}
                        Outcome::Failed => { failed = true; continue; }
                    }
                } else if peer != Peer::Unreachable && handover::hand_over(dir, paths) {
                    return Instance::Secondary;
                }
                if Instant::now() >= until { break None; }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        // 這個檔案系統不能上鎖：退回「連得到就交給它」
        _ => {
            if handover::hand_over(dir, paths) { return Instance::Secondary; }
            None
        }
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok().and_then(|socket| {
        let port = socket.local_addr().ok()?.port();
        let token = new_token();
        write_port_file(&port_file, &format!("{port} {token}"));
        Some(Listener { socket, token })
    });
    drop(gate);
    Instance::Primary(Guard { _lock: lock, port_file, listener, replaced })
}

/// 一行 `mdview:<token>:<指令>`：token 對了才回傳指令
fn command<'a>(line: &'a str, token: &str) -> Option<&'a str> {
    line.strip_prefix("mdview:")?.strip_prefix(token)?.strip_prefix(':')
}

/// 等別的行程。`me`＝回答自己是哪個建置；`f`＝收到的路徑；`quit`＝被請求結束，回傳「真的做了」
pub fn listen(listener: Option<Listener>, me: Build, f: impl Fn(Vec<PathBuf>) + Send + 'static, quit: impl Fn() -> bool + Send + 'static) {
    let Some(Listener { socket, token }) = listener else { return };
    std::thread::spawn(move || {
        for mut stream in socket.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(&stream).take(1_000_000).read_line(&mut line).is_err() { continue; }
            // 不照做的也要回：讀完不回就關，會被新版當成不認得新協定的舊版，拿去強制結束
            let reply = match command(line.trim_end(), &token) {
                Some("version?") => handover::version_reply(&me, std::process::id()),
                Some("quit") => (if quit() { "mdview:ok" } else { "mdview:busy" }).to_string(),
                Some(list) => match serde_json::from_str(list) {
                    Ok(paths) => {
                        let _ = writeln!(stream, "mdview:ok");
                        f(paths);
                        continue;
                    }
                    Err(_) => "mdview:denied".to_string(),
                },
                None => "mdview:denied".to_string(),
            };
            let _ = writeln!(stream, "{reply}");
        }
    });
}

/// 在介面執行緒上做 `action`。介面在時間內沒空（例如開著系統對話框）就取消，之後也不會再做
pub fn on_ui_thread(action: fn()) -> bool {
    const WAITING: u8 = 0;
    const RUNNING: u8 = 1;
    const GIVEN_UP: u8 = 2;
    let state = Arc::new(AtomicU8::new(WAITING));
    let (done, wait) = std::sync::mpsc::channel();
    let s = state.clone();
    let queued = slint::invoke_from_event_loop(move || {
        if s.compare_exchange(WAITING, RUNNING, Ordering::SeqCst, Ordering::SeqCst).is_ok() { action(); let _ = done.send(()); }
    });
    if queued.is_err() { return false; }
    // 收回不了＝已經在做了
    wait.recv_timeout(Duration::from_millis(1500)).is_ok() || state.compare_exchange(WAITING, GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mdview-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn getting_the_lock_never_connects() {
        let d = dir("lock");
        // 殘留的埠號檔指到一個有人在聽的埠：拿得到鎖就不該去連它
        let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        other.set_nonblocking(true).unwrap();
        std::fs::write(d.join("instance.port"), other.local_addr().unwrap().port().to_string()).unwrap();
        let Instance::Primary(guard) = acquire(&d, &[], false) else { panic!("應該是主執行個體") };
        assert!(other.accept().is_err(), "不該有人來連");
        drop(guard);
        assert!(!d.join("instance.port").exists(), "關閉時刪掉埠號檔");
    }

    /// 手寫的 JSON 要讓主行程的解析器讀回原樣
    #[test]
    fn path_list_is_json() {
        let want = vec![PathBuf::from("C:\\a b\\\"c\".md"), PathBuf::from("/tmp/甲\n乙.md")];
        assert_eq!(serde_json::from_str::<Vec<PathBuf>>(&handover::json_list(&want)).unwrap(), want);
        assert_eq!(handover::json_list(&[]), "[]");
    }

    #[test]
    fn second_instance_hands_over_paths() {
        let d = dir("second");
        let Instance::Primary(mut guard) = acquire(&d, &[], false) else { panic!("應該是主執行個體") };
        let (tx, rx) = std::sync::mpsc::channel();
        listen(guard.listener.take(), Build::this(), move |p| { let _ = tx.send(p); }, || panic!("同一個建置不該叫它結束"));
        let want = vec![PathBuf::from("/tmp/甲 乙.md")];
        assert!(matches!(acquire(&d, &want, false), Instance::Secondary));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), want);
        assert!(matches!(acquire(&d, &[], true), Instance::Secondary));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "背景啟動不打擾主執行個體");
        drop(guard);
        assert!(matches!(acquire(&d, &[], false), Instance::Primary(_)), "主執行個體關了就能再當主");
    }

    /// 本機其他程式知道埠號也沒用：沒帶 token、帶錯的都不開檔、不結束，也不回 ok；
    /// 但一定回一行，不會被當成舊版
    #[test]
    fn lines_without_the_token_are_refused() {
        let d = dir("token");
        let Instance::Primary(mut guard) = acquire(&d, &[], false) else { panic!("應該是主執行個體") };
        let (tx, rx) = std::sync::mpsc::channel();
        let quitted = Arc::new(AtomicBool::new(false));
        let q = quitted.clone();
        listen(guard.listener.take(), Build::this(), move |p| { let _ = tx.send(p); }, move || { q.store(true, Ordering::SeqCst); true });
        let text = std::fs::read_to_string(d.join("instance.port")).unwrap();
        let (port, token) = text.split_once(' ').unwrap();
        assert_eq!(token.len(), 32);
        assert_ne!(new_token(), new_token());
        let port: u16 = port.parse().unwrap();
        let wrong = "0".repeat(32);
        let lines = [
            "mdview:[\"/tmp/a.md\"]".to_string(),
            format!("mdview:{wrong}:[\"/tmp/a.md\"]"),
            format!("mdview:{token}[\"/tmp/a.md\"]"),
            "mdview:version?".to_string(),
            "mdview:quit".to_string(),
            format!("mdview:{wrong}:quit"),
            format!("mdview:{token}:quit?"),
            format!("mdview:{token}:"),
        ];
        for line in lines {
            let mut s = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            s.write_all(format!("{line}\n").as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = BufReader::new(s).read_line(&mut reply);
            assert_eq!(reply, "mdview:denied\n", "{line}");
        }
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(!quitted.load(Ordering::SeqCst), "沒帶對 token 不能叫它結束");
        assert_eq!(command(&format!("mdview:{token}:quit"), token), Some("quit"));
        assert!(matches!(handover::ask_version(&d), Peer::Running { .. }), "帶對 token 才回版本");
    }

    fn build(version: &str, built: u64) -> Build { Build { version: version.into(), built } }

    #[test]
    fn which_build_is_newer() {
        assert!(build("1.2.0", 1).newer_than(&build("1.1.0", 9)), "版本號優先於建置時間");
        assert!(build("1.10.0", 1).newer_than(&build("1.9.9", 1)), "照數字比，不是照字串");
        assert!(build("1.2.0", 2).newer_than(&build("1.2.0", 1)), "版本一樣比建置時間");
        assert!(!build("1.2.0", 1).newer_than(&build("1.2.0", 2)));
        assert!(!build("1.2.0", 1).newer_than(&build("1.2.0", 1)), "同一個建置不接手");
        assert!(!build("1.1.0", 9).newer_than(&build("1.2.0", 1)));
        let me = build("1.2.0", 5);
        assert!(Peer::Legacy.older_than(&me));
        assert!(Peer::Running { build: build("1.2.0", 4), pid: 1 }.older_than(&me));
        for peer in [Peer::Running { build: me.clone(), pid: 1 }, Peer::Running { build: build("2.0.0", 0), pid: 1 }, Peer::Silent, Peer::Unreachable] { assert!(!peer.older_than(&me), "{peer:?}"); }
    }

    /// 1.1.x 的常駐：拿著鎖，只認得路徑清單，其他的行讀完不回。
    /// `token`：1.1.1 起埠號檔多了 token，路徑清單要帶；1.1.0 以前沒有
    struct Old { lock: File, stop: Arc<AtomicBool>, port: u16, got: std::sync::mpsc::Receiver<Vec<PathBuf>>, thread: std::thread::JoinHandle<()> }

    fn old_resident(d: &Path, token: Option<&str>) -> Old {
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(d.join("instance.lock")).unwrap();
        lock.try_lock().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let prefix = match token {
            Some(t) => { std::fs::write(d.join("instance.port"), format!("{port} {t}")).unwrap(); format!("mdview:{t}:") }
            None => { std::fs::write(d.join("instance.port"), port.to_string()).unwrap(); "mdview:".to_string() }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, got) = std::sync::mpsc::channel();
        let s = stop.clone();
        let thread = std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                if s.load(Ordering::SeqCst) { return; }
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() { continue; }
                if let Some(paths) = line.strip_prefix(prefix.as_str()).and_then(|s| serde_json::from_str(s).ok()) {
                    let _ = writeln!(stream, "mdview:ok");
                    let _ = tx.send(paths);
                }
            }
        });
        Old { lock, stop, port, got, thread }
    }

    impl Old {
        /// 像被強制結束：停止聽、放鎖，埠號檔留著
        fn kill(self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
            self.thread.join().unwrap();
            drop(self.lock);
        }
    }

    #[test]
    fn old_protocol_resident_is_taken_over() {
        for token in [None, Some("0123456789abcdef0123456789abcdef")] {
            let d = dir(&format!("legacy-{}", token.is_some()));
            std::fs::write(d.join("session.json"), r#"{"tabs":[]}"#).unwrap();
            let old = old_resident(&d, token);
            assert_eq!(handover::ask_version(&d), Peer::Legacy, "{token:?}");
            let port = old.port;
            let old = std::cell::Cell::new(Some(old));
            let end = |p: u16, pid: Option<u32>| {
                assert_eq!((p, pid), (port, None));
                old.take().unwrap().kill();
                // 舊版寫到一半被結束：紀錄檔不見了
                std::fs::remove_file(d.join("session.json")).unwrap();
                Ok(())
            };
            let Instance::Primary(guard) = acquire_as(&d, &[PathBuf::from("/tmp/a.md")], false, &Build::this, &end) else { panic!("應該接手 {token:?}") };
            assert_eq!(guard.replaced, Some(None), "舊協定問不到版本號");
            assert_ne!(handover::port(&d), Some(port), "換成自己的埠號");
            assert_eq!(std::fs::read_to_string(d.join("session.json")).unwrap(), r#"{"tabs":[]}"#, "紀錄檔補回來");
            assert!(std::fs::read_to_string(d.join("perf.log")).unwrap().contains("takeover from=old how=kill"));
        }
    }

    #[test]
    fn failed_takeover_hands_over() {
        for token in [None, Some("0123456789abcdef0123456789abcdef")] {
            let d = dir(&format!("failed-{}", token.is_some()));
            let old = old_resident(&d, token);
            let want = vec![PathBuf::from("/tmp/a.md")];
            let tries = std::cell::Cell::new(0);
            let end = |_: u16, _: Option<u32>| { tries.set(tries.get() + 1); Err("denied".to_string()) };
            assert!(matches!(acquire_as(&d, &want, false, &Build::this, &end), Instance::Secondary));
            assert_eq!(tries.get(), 1, "只試一次");
            assert_eq!(old.got.recv_timeout(Duration::from_secs(2)).unwrap(), want, "{token:?}");
            assert!(std::fs::read_to_string(d.join("perf.log")).unwrap().contains("takeover failed"));
            // 背景啟動不接手
            assert!(matches!(acquire_as(&d, &want, true, &Build::this, &|_, _| panic!("背景啟動不接手")), Instance::Secondary));
            // 說結束了但鎖沒放開：也退回交檔
            let end = |_: u16, _: Option<u32>| Ok(());
            assert!(matches!(acquire_as(&d, &want, false, &Build::this, &end), Instance::Secondary));
            assert_eq!(old.got.recv_timeout(Duration::from_secs(2)).unwrap(), want);
            old.kill();
        }
    }

    #[test]
    fn resident_answers_version_and_quit() {
        let d = dir("ask");
        let Instance::Primary(mut guard) = acquire(&d, &[], false) else { panic!("應該是主執行個體") };
        let me = build("1.2.0", 7);
        let (tx, rx) = std::sync::mpsc::channel();
        let (paths_tx, paths_rx) = std::sync::mpsc::channel();
        // 第一次說沒空
        let busy = AtomicBool::new(true);
        listen(guard.listener.take(), me.clone(), move |p| { let _ = paths_tx.send(p); }, move || { let ok = !busy.swap(false, Ordering::SeqCst); if ok { let _ = tx.send(()); } ok });
        assert_eq!(handover::ask_version(&d), Peer::Running { build: me, pid: std::process::id() });
        // 沒空：不接手，照舊交給它
        let want = vec![PathBuf::from("/tmp/a.md")];
        let newer = || build("9.0.0", 0);
        assert!(matches!(acquire_as(&d, &want, false, &newer, &|_, _| panic!("它說沒空，不該硬結束")), Instance::Secondary));
        assert_eq!(paths_rx.recv_timeout(Duration::from_secs(2)).unwrap(), want);
        assert!(handover::ask_quit(&d));
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        // 比較舊的啟動：交給比較新的
        let older = || build("1.1.0", 0);
        assert!(matches!(acquire_as(&d, &want, false, &older, &|_, _| panic!("舊的不能接手新的")), Instance::Secondary));
        assert_eq!(paths_rx.recv_timeout(Duration::from_secs(2)).unwrap(), want);
    }
}
