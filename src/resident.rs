//! 背景常駐：關掉視窗只是藏起來，下次開檔由常駐的行程直接顯示。藏起來時把能放的記憶體放掉。

use slint::{ComponentHandle, Model};
use std::path::PathBuf;

use crate::app::Ctl;
use crate::windows;
use crate::AppWindow;

impl Ctl {
    /// 使用者關視窗。還有別的視窗開著：這個視窗連它的分頁一起丟掉。最後一個：存檔；要常駐就留下來，否則結束程式。
    /// 回傳「程式還留著」；視窗本身由呼叫端藏
    pub fn close_window(&self) -> bool {
        if windows::all().iter().any(|c| c.id != self.id && !c.st.borrow().hidden) {
            // 清單裡馬上拿掉：工作列「關閉所有視窗」會連著關，下一個要看得到自己是不是最後一個
            windows::remove(self.id);
            return true;
        }
        self.save_session();
        if !self.shared.settings.borrow().resident {
            let _ = slint::quit_event_loop();
            return false;
        }
        self.st.borrow_mut().hidden = true;
        // 等視窗真的藏起來再丟內容
        let id = self.id;
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(c) = windows::get(id) { c.release(); }
        });
        true
    }

    /// 藏起來的時候：目前分頁的內容和第一屏留著（叫出來直接畫），只丟看不到的東西。
    /// 不把工作集交還系統：記憶體緊的機器上，叫出來要從分頁檔讀回來會慢上一兩秒
    pub fn release(&self) {
        if !self.st.borrow().hidden { return; }
        let Some(ui) = self.ui() else { return };
        ui.set_viewer_open(false);
        ui.set_viewer_image(Default::default());
        ui.set_settings_open(false);
        ui.set_menu_open(false);
        // 放大重畫的流程圖快取（全部視窗共用，都藏起來才丟）；畫面上的圖由區塊自己拿著
        if windows::all().iter().all(|c| c.st.borrow().hidden) { crate::diagram::release(); }
    }

    /// 把視窗叫出來（常駐中、或別的行程交來路徑）。先把內容準備好再顯示
    pub fn reveal(&self, files: Vec<PathBuf>) {
        crate::perf::received();
        let was_hidden = self.st.borrow().hidden;
        let Some(ui) = self.ui() else { return };
        if !files.is_empty() { self.open_paths(files); }
        if was_hidden {
            self.st.borrow_mut().hidden = false;
            // 內容還在就直接畫；檔案改過才重讀
            if ui.get_blocks().row_count() == 0 && !self.json[0].busy() { self.reload_view(false); } else { self.check_reload(); }
        }
        let _ = ui.show();
        crate::winevents::raise(&ui);
        crate::perf::revealed();
        // 畫面沒變的話不一定有重畫事件；要一次（沒有東西要畫，很便宜），painted 才記得到
        ui.window().request_redraw();
    }

    pub fn quit(&self) {
        self.save_session();
        let _ = slint::quit_event_loop();
    }

    /// Aa 面板「啟動」區塊改了
    pub fn startup_changed(&self, ui: &AppWindow) {
        let (resident, autostart, was) = {
            let mut s = self.shared.settings.borrow_mut();
            let was = s.autostart;
            s.resident = ui.get_resident();
            s.autostart = ui.get_autostart();
            (s.resident, s.autostart, was)
        };
        self.shared.save_settings();
        for c in windows::all() { if let Some(ui) = c.ui() { ui.set_resident(resident); ui.set_autostart(autostart); } }
        crate::tray::set(resident);
        if autostart != was {
            if let Err(e) = crate::shell::set_autostart(autostart) { self.set_status(&crate::i18n::f(crate::i18n::Key::AutostartFailed, &[&e])); }
        }
    }
}
