//! 單一執行個體：主執行個體活著時一直拿著 `instance.lock` 的排他鎖，並在本機埠等別人交檔案路徑。
//! 拿得到鎖＝自己就是主執行個體，完全不去連埠（上次留下的 `instance.port` 在 Windows 連沒人聽的埠會白等）。
//!
//! 埠是本機任何程式都連得到的，所以 `instance.port` 除了埠號還有一組每次啟動隨機產生的 token，交路徑時要帶對才收：
//! 只有讀得到這個資料夾的（同一個使用者）才能叫它開檔、搶前景。

use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::handover;

/// 主執行個體手上的東西：丟掉時刪埠號檔、放鎖
pub struct Guard {
    _lock: Option<File>,
    port_file: PathBuf,
    pub listener: Option<Listener>,
}

/// 等別人交路徑的埠，和交的人要帶的 token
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

/// `background`：背景啟動，已經有主執行個體就安靜結束，不要把它的視窗叫出來
pub fn acquire(dir: &Path, paths: &[PathBuf], background: bool) -> Instance {
    let _ = std::fs::create_dir_all(dir);
    let port_file = dir.join("instance.port");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).ok();
    let lock = match lock.map(|f| (f.try_lock(), f)) {
        Some((Ok(()), f)) => Some(f),
        Some((Err(TryLockError::WouldBlock), _)) => {
            if background { return Instance::Secondary; }
            // 主執行個體在：交給它。它可能剛拿到鎖、埠號還沒寫好，等一下再試
            let until = Instant::now() + Duration::from_millis(1500);
            loop {
                if handover::hand_over(dir, paths) { return Instance::Secondary; }
                if Instant::now() >= until { break; }
                std::thread::sleep(Duration::from_millis(30));
            }
            None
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
    Instance::Primary(Guard { _lock: lock, port_file, listener })
}

/// 一行 `mdview:<token>:<路徑的 JSON 陣列>`：token 對了才回 `mdview:ok` 並開檔
fn accept(line: &str, token: &str) -> Option<Vec<PathBuf>> {
    let rest = line.strip_prefix("mdview:")?.strip_prefix(token)?.strip_prefix(':')?;
    serde_json::from_str(rest).ok()
}

pub fn listen(listener: Option<Listener>, f: impl Fn(Vec<PathBuf>) + Send + 'static) {
    let Some(Listener { socket, token }) = listener else { return };
    std::thread::spawn(move || {
        for mut stream in socket.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(&stream).take(1_000_000).read_line(&mut line).is_ok() {
                if let Some(paths) = accept(&line, &token) {
                    let _ = writeln!(stream, "mdview:ok");
                    f(paths);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
        listen(guard.listener.take(), move |p| { let _ = tx.send(p); });
        let want = vec![PathBuf::from("/tmp/甲 乙.md")];
        assert!(matches!(acquire(&d, &want, false), Instance::Secondary));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), want);
        assert!(matches!(acquire(&d, &[], true), Instance::Secondary));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "背景啟動不打擾主執行個體");
        drop(guard);
        assert!(matches!(acquire(&d, &[], false), Instance::Primary(_)), "主執行個體關了就能再當主");
    }

    /// 本機其他程式知道埠號也沒用：沒帶 token、帶錯的都不收，也不回 ok
    #[test]
    fn paths_without_the_token_are_refused() {
        let d = dir("token");
        let Instance::Primary(mut guard) = acquire(&d, &[], false) else { panic!("應該是主執行個體") };
        let (tx, rx) = std::sync::mpsc::channel();
        listen(guard.listener.take(), move |p| { let _ = tx.send(p); });
        let text = std::fs::read_to_string(d.join("instance.port")).unwrap();
        let (port, token) = text.split_once(' ').unwrap();
        assert_eq!(token.len(), 32);
        assert_ne!(new_token(), new_token());
        let port: u16 = port.parse().unwrap();
        let wrong = "0".repeat(32);
        for line in ["mdview:[\"/tmp/a.md\"]\n".to_string(), format!("mdview:{wrong}:[\"/tmp/a.md\"]\n"), format!("mdview:{token}[\"/tmp/a.md\"]\n")] {
            let mut s = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            s.write_all(line.as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = BufReader::new(s).read_line(&mut reply);
            assert_eq!(reply, "", "{line}");
        }
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!(accept(&format!("mdview:{token}:[\"/tmp/a.md\"]\n"), token), Some(vec![PathBuf::from("/tmp/a.md")]));
    }
}
