//! Windows 的整合：「開啟方式」清單註冊、登入時在背景啟動。都只寫目前使用者（HKCU），不用系統管理員。
//! 其他系統沒有這些功能。

#[cfg(windows)]
mod imp {
    use std::io;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const CLASSES: &str = r"Software\Classes";
    const PROGID: &str = "mdview.document";
    const EXTENSIONS: [&str; 3] = [".md", ".markdown", ".json"];
    const VALUE: &str = "mdview";

    fn exe() -> io::Result<(String, String)> {
        let path = std::env::current_exe()?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "mdview.exe".into());
        Ok((path.display().to_string(), name))
    }

    fn user() -> RegKey { RegKey::predef(HKEY_CURRENT_USER) }

    fn set(path: &str, name: &str, value: &str) -> io::Result<()> { user().create_subkey(path)?.0.set_value(name, &value) }

    /// 不存在不算錯
    fn gone(r: io::Result<()>) -> io::Result<()> {
        match r { Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()), r => r }
    }

    fn delete_value(path: &str, name: &str) -> io::Result<()> {
        gone(user().open_subkey_with_flags(path, KEY_SET_VALUE).and_then(|k| k.delete_value(name)))
    }

    pub fn set_autostart(on: bool) -> io::Result<()> {
        if on { set(RUN, VALUE, &format!("\"{}\" --background", exe()?.0)) } else { delete_value(RUN, VALUE) }
    }

    /// 開啟檔案時執行的指令：旁邊有轉交小程式就指它（載入快很多），沒有就指自己
    fn open_command(path: &str) -> String {
        let stub = std::path::Path::new(path).with_file_name("mdview-open.exe");
        let target = if stub.is_file() { stub.display().to_string() } else { path.to_string() };
        format!("\"{target}\" \"%1\"")
    }

    /// 以前註冊的是主程式：已經註冊過、而且指的是這一份，就改指轉交小程式
    pub fn refresh() {
        let Ok((path, _)) = exe() else { return };
        let key = format!(r"{CLASSES}\{PROGID}\shell\open\command");
        let Ok(now) = user().open_subkey(key).and_then(|k| k.get_value::<String, _>("")) else { return };
        if now == format!("\"{path}\" \"%1\"") && open_command(&path) != now { let _ = register(); }
        rename();
    }

    /// 介面語言換了：登錄過的話把顯示名稱改成新的
    pub fn rename() {
        let Ok((_, name)) = exe() else { return };
        let key = format!(r"{CLASSES}\Applications\{name}");
        let Ok(now) = user().open_subkey(key).and_then(|k| k.get_value::<String, _>("FriendlyAppName")) else { return };
        if now != crate::brand::name() { let _ = register(); }
    }

    pub fn register() -> io::Result<()> {
        let (path, name) = exe()?;
        let command = open_command(&path);
        let app = format!(r"{CLASSES}\Applications\{name}");
        set(&app, "FriendlyAppName", crate::brand::name())?;
        set(&format!(r"{app}\shell\open\command"), "", &command)?;
        for ext in EXTENSIONS { set(&format!(r"{app}\SupportedTypes"), ext, "")?; }
        let prog = format!(r"{CLASSES}\{PROGID}");
        set(&prog, "", crate::brand::name())?;
        set(&format!(r"{prog}\DefaultIcon"), "", &format!("\"{path}\",0"))?;
        set(&format!(r"{prog}\shell\open\command"), "", &command)?;
        for ext in EXTENSIONS { set(&format!(r"{CLASSES}\{ext}\OpenWithProgids"), PROGID, "")?; }
        notify();
        Ok(())
    }

    pub fn unregister() -> io::Result<()> {
        let (_, name) = exe()?;
        gone(user().delete_subkey_all(format!(r"{CLASSES}\Applications\{name}")))?;
        gone(user().delete_subkey_all(format!(r"{CLASSES}\{PROGID}")))?;
        for ext in EXTENSIONS { delete_value(&format!(r"{CLASSES}\{ext}\OpenWithProgids"), PROGID)?; }
        set_autostart(false)?;
        notify();
        Ok(())
    }

    /// 告訴檔案總管關聯變了
    fn notify() {
        #[link(name = "shell32")]
        extern "system" { fn SHChangeNotify(event: i32, flags: u32, a: *const u8, b: *const u8); }
        const ASSOCCHANGED: i32 = 0x0800_0000;
        // SAFETY：這個事件不看兩個指標
        unsafe { SHChangeNotify(ASSOCCHANGED, 0, std::ptr::null(), std::ptr::null()) };
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    fn unsupported() -> io::Result<()> { Err(io::Error::new(io::ErrorKind::Unsupported, crate::i18n::t(crate::i18n::Key::WindowsOnly))) }
    pub fn set_autostart(_on: bool) -> io::Result<()> { unsupported() }
    pub fn register() -> io::Result<()> { unsupported() }
    pub fn unregister() -> io::Result<()> { unsupported() }
    pub fn refresh() {}
    pub fn rename() {}
}

pub use imp::{refresh, register, rename, set_autostart, unregister};
