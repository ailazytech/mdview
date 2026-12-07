//! 介面語言：繁中、英、日、韓。Rust 端的字串全在下面這張表；`.slint` 的字用 `@tr()`（原文是繁中，
//! 其他三種在 `translations/`，編譯時打包進執行檔）。都是靜態資料，啟動時不讀檔、不解析。
//! **新增介面文字要四語一起補**（見 README「開發」）。

use std::fmt::Display;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang { #[default] Zh, En, Ja, Ko }

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::Zh, Lang::En, Lang::Ja, Lang::Ko];

    /// settings.json、`--lang` 用的代號
    pub fn code(self) -> &'static str { match self { Lang::Zh => "zh-TW", Lang::En => "en", Lang::Ja => "ja", Lang::Ko => "ko" } }

    /// `zh_TW.UTF-8`、`zh-CN`、`ja` 這類：中文不分繁簡用繁中，日、韓照語言，其他（含 C、空的）用英文
    pub fn from_tag(tag: &str) -> Lang {
        match tag.split(['_', '-', '.', '@']).next().unwrap_or("").to_ascii_lowercase().as_str() {
            "zh" => Lang::Zh,
            "ja" => Lang::Ja,
            "ko" => Lang::Ko,
            _ => Lang::En,
        }
    }

    /// Windows 的 LANGID：低 10 位元是主要語言
    #[cfg(any(windows, test))]
    pub fn from_langid(id: u16) -> Lang {
        match id & 0x3ff { 0x04 => Lang::Zh, 0x11 => Lang::Ja, 0x12 => Lang::Ko, _ => Lang::En }
    }

    /// 給 slint 打包翻譯用的名稱（繁中就是原文）
    pub fn bundle(self) -> &'static str { match self { Lang::Zh => "", other => other.code() } }
}

/// 系統介面的語言。環境變數 `MDVIEW_LANG` 可以蓋過（開發、截圖用）
pub fn system() -> Lang {
    // 測試一律從繁中開始，不跟著跑測試的機器
    if cfg!(test) { return Lang::Zh; }
    if let Ok(v) = std::env::var("MDVIEW_LANG") { return Lang::from_tag(&v); }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" { fn GetUserDefaultUILanguage() -> u16; }
        // SAFETY：沒有參數、只回傳一個數字
        Lang::from_langid(unsafe { GetUserDefaultUILanguage() })
    }
    #[cfg(not(windows))]
    {
        let tag = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default();
        Lang::from_tag(&tag)
    }
}

/// 設定裡有選就用選的，沒有就跟系統
pub fn resolve(saved: Option<&str>) -> Lang { saved.map_or_else(system, Lang::from_tag) }

// 背景執行緒（解析、畫圖）也要拿得到。測試裡改成各執行緒各一份，切語言的測試才不會影響同時跑的其他測試
#[cfg(not(test))]
static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(test)]
thread_local! { static CURRENT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) }; }

pub fn set(lang: Lang) {
    #[cfg(not(test))]
    CURRENT.store(lang as u8, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    CURRENT.with(|c| c.set(lang as u8));
}

pub fn current() -> Lang {
    #[cfg(not(test))]
    let n = CURRENT.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    let n = CURRENT.with(std::cell::Cell::get);
    Lang::ALL[usize::from(n) % 4]
}

/// 介面字型。空的＝用系統預設（Linux 維持原樣）。日文的漢字要用日文字型字形才對
pub fn ui_font(lang: Lang) -> &'static str {
    if !cfg!(windows) { return ""; }
    match lang {
        Lang::Zh => "Microsoft JhengHei UI",
        Lang::En => "Segoe UI",
        Lang::Ja => {
            let fonts = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
            if fonts.join("YuGothM.ttc").exists() { "Yu Gothic UI" } else { "Meiryo" }
        }
        Lang::Ko => "Malgun Gothic",
    }
}

macro_rules! strings {
    ($($key:ident: $zh:literal, $en:literal, $ja:literal, $ko:literal;)*) => {
        // 有的字只有某一個系統用得到；名稱結尾是 Key 的是「鍵」
        #[allow(dead_code, clippy::enum_variant_names)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Key { $($key),* }
        impl Key {
            #[cfg(test)]
            pub const ALL: &'static [Key] = &[$(Key::$key),*];
            /// 順序同 [`Lang`]：繁中、英、日、韓
            pub fn all(self) -> [&'static str; 4] { match self { $(Key::$key => [$zh, $en, $ja, $ko]),* } }
        }
    };
}

// 一行一個：繁中、英、日、韓。{0} {1} {2} 是代入的值
strings! {
    AppName: "MD 閱讀器", "MD Viewer", "MD ビューア", "MD 뷰어";

    // 命令列、系統整合
    Register: "註冊", "Register", "登録", "등록";
    Unregister: "取消註冊", "Unregister", "登録解除", "등록 해제";
    CommandFailed: "{0}失敗：{1}", "{0} failed: {1}", "{0}に失敗しました：{1}", "{0} 실패: {1}";
    ShadowFailed: "設定視窗陰影失敗：{0}", "Could not set the window shadow: {0}", "ウィンドウの影を設定できません：{0}", "창 그림자를 설정할 수 없음: {0}";
    WindowsOnly: "只有 Windows 支援", "Only supported on Windows", "Windows のみ対応", "Windows에서만 지원";
    Registered: "已加入「開啟方式 → 選擇其他應用程式」清單（要不要設成預設由你在那裡決定）", "Added to “Open with → Choose another app” (you can make it the default there)", "「プログラムから開く → 別のプログラムを選択」の一覧に追加しました（既定にするかはそこで選べます）", "‘연결 프로그램 → 다른 앱 선택’ 목록에 추가했습니다 (기본 앱 지정은 거기에서)";
    RegisterFailed: "註冊失敗：{0}", "Registration failed: {0}", "登録に失敗しました：{0}", "등록 실패: {0}";
    AutostartFailed: "寫不進登入啟動：{0}", "Could not set start at sign-in: {0}", "サインイン時の起動を設定できません：{0}", "로그인 시 시작을 설정할 수 없음: {0}";
    TrayOpen: "開啟", "Open", "開く", "열기";
    TrayQuit: "結束", "Quit", "終了", "종료";
    Replaced: "已換成新版（舊版 {0} 已結束）", "Switched to the new version (old version {0} closed)", "新しいバージョンに切り替えました（旧バージョン {0} は終了）", "새 버전으로 바꿨습니다 (이전 버전 {0} 종료됨)";
    ReplacedOld: "已換成新版（舊版已結束）", "Switched to the new version (old version closed)", "新しいバージョンに切り替えました（旧バージョンは終了）", "새 버전으로 바꿨습니다 (이전 버전 종료됨)";
    TrayFailed: "系統匣圖示建不起來：{0}", "Could not create the tray icon: {0}", "トレイアイコンを作成できません：{0}", "트레이 아이콘을 만들 수 없음: {0}";

    // 開檔、分頁、連結
    OpenDialogTitle: "開啟檔案", "Open file", "ファイルを開く", "파일 열기";
    FileFilter: "Markdown、JSON", "Markdown, JSON", "Markdown、JSON", "Markdown, JSON";
    MissingTabs: "有 {0} 個上次開的檔案找不到，已略過", "Files from last time not found and skipped: {0}", "前回開いていたファイルのうち {0} 件が見つからないため省略しました", "지난번에 연 파일 중 {0}개를 찾을 수 없어 건너뜀";
    NotFound: "找不到 {0}", "Not found: {0}", "見つかりません：{0}", "찾을 수 없음: {0}";
    FileGone: "那個檔案已經不在了", "That file no longer exists", "そのファイルはもうありません", "해당 파일이 더 이상 없습니다";
    CannotRead: "讀不到 {0}：{1}", "Cannot read {0}: {1}", "{0} を読み込めません：{1}", "{0}을(를) 읽을 수 없음: {1}";
    UnsupportedLink: "不支援的連結", "Unsupported link", "対応していないリンク", "지원하지 않는 링크";
    HeadingNotFound: "找不到標題 #{0}", "Heading not found: #{0}", "見出しが見つかりません：#{0}", "제목을 찾을 수 없음: #{0}";
    PathCopied: "已複製檔案路徑", "File path copied", "ファイルのパスをコピーしました", "파일 경로를 복사했습니다";
    DragNewWindow: "放開：在新視窗開啟", "Release to open in a new window", "離すと新しいウィンドウで開きます", "놓으면 새 창에서 엽니다";
    DragMerge: "放開：移到那個視窗", "Release to move into that window", "離すとそのウィンドウに移します", "놓으면 해당 창으로 옮깁니다";

    // 狀態列字數
    Words: "共 {0} 字", "{0} words", "{0} 文字", "총 {0}자";
    WordsOne: "共 {0} 字", "{0} word", "{0} 文字", "총 {0}자";
    SelectedWords: "選取 {0} 字 / 共 {1} 字", "{0} of {1} words selected", "選択 {0} 文字 / 全 {1} 文字", "{0}자 선택 / 총 {1}자";
    CountLabels: "字數\n字元數（含空白）\n字元數（不含空白）\n段落數", "Words\nCharacters (with spaces)\nCharacters (no spaces)\nParagraphs", "文字数\n文字数（スペースを含む）\n文字数（スペースを含まない）\n段落数", "단어 수\n문자 수(공백 포함)\n문자 수(공백 제외)\n단락 수";
    Nodes: "{0} 個節點 · {1}", "{0} nodes · {1}", "{0} ノード · {1}", "노드 {0}개 · {1}";
    NodesOne: "{0} 個節點 · {1}", "{0} node · {1}", "{0} ノード · {1}", "노드 {0}개 · {1}";

    // JSON
    Items: "{0} 項", "{0} items", "{0} 項目", "{0}개";
    ItemsOne: "{0} 項", "{0} item", "{0} 項目", "{0}개";
    JsonErrorAt: "第 {0} 行第 {1} 欄：{2}", "Line {0}, column {1}: {2}", "{0} 行 {1} 列：{2}", "{0}행 {1}열: {2}";
    Formatting: "格式化中…", "Formatting…", "整形中…", "서식 정리 중…";
    Arranging: "整理中…", "Preparing…", "準備中…", "준비 중…";
    Copied: "已複製", "Copied", "コピーしました", "복사했습니다";
    Copying: "複製中…", "Copying…", "コピー中…", "복사 중…";
    CopiedAll: "已複製整份 JSON", "Copied the whole JSON", "JSON 全体をコピーしました", "전체 JSON을 복사했습니다";
    CopiedKey: "已複製鍵", "Key copied", "キーをコピーしました", "키를 복사했습니다";
    CopiedValue: "已複製值", "Value copied", "値をコピーしました", "값을 복사했습니다";
    CopiedNode: "已複製節點", "Node copied", "ノードをコピーしました", "노드를 복사했습니다";
    CopiedPath: "已複製路徑", "Path copied", "パスをコピーしました", "경로를 복사했습니다";
    Comparing: "比對中…", "Comparing…", "比較中…", "비교 중…";
    Same: "相同", "Same", "一致", "동일";
    Diffs: "{0} 處", "{0} diffs", "{0} 件", "{0}곳";
    DiffsOne: "{0} 處", "{0} diff", "{0} 件", "{0}곳";

    // JSON 格式錯誤
    BadEscape: "不認得的跳脫字元", "unknown escape sequence", "不明なエスケープシーケンス", "알 수 없는 이스케이프 문자";
    BadControl: "字串裡不能直接放換行或控制字元", "line breaks and control characters are not allowed in strings", "文字列に改行や制御文字は直接書けません", "문자열에 줄 바꿈이나 제어 문자를 직접 넣을 수 없음";
    OpenString: "字串沒有結束的引號", "string is missing its closing quote", "文字列の終わりの引用符がありません", "문자열을 닫는 따옴표가 없음";
    BadNumber: "數字寫法不對", "invalid number", "数値の書き方が正しくありません", "잘못된 숫자 형식";
    BadValue: "看不懂的值", "unrecognized value", "認識できない値", "알 수 없는 값";
    TooLarge: "檔案超過 1GB", "file is larger than 1 GB", "ファイルが 1GB を超えています", "파일이 1GB를 초과함";
    WantKey: "這裡應該是用引號包起來的鍵", "expected a quoted key", "引用符で囲んだキーが必要です", "따옴표로 묶은 키가 필요함";
    WantColon: "鍵後面少了冒號", "missing colon after key", "キーの後にコロンがありません", "키 뒤에 콜론이 없음";
    WantValue: "這裡應該是一個值", "expected a value", "値が必要です", "값이 필요함";
    UnexpectedEnd: "內容在這裡就斷了", "unexpected end of content", "内容が途中で終わっています", "내용이 여기에서 끊김";
    Trailing: "後面多了東西", "unexpected content after the end", "末尾に余分な内容があります", "끝에 불필요한 내용이 있음";
    OpenObject: "少了右大括號", "missing closing brace", "閉じ波かっこがありません", "닫는 중괄호가 없음";
    OpenArray: "少了右中括號", "missing closing bracket", "閉じ角かっこがありません", "닫는 대괄호가 없음";
    WantCommaObject: "這裡應該是逗號或右大括號", "expected a comma or closing brace", "カンマか閉じ波かっこが必要です", "쉼표나 닫는 중괄호가 필요함";
    WantCommaArray: "這裡應該是逗號或右中括號", "expected a comma or closing bracket", "カンマか閉じ角かっこが必要です", "쉼표나 닫는 대괄호가 필요함";

    // 圖片、流程圖
    Picture: "圖片", "Image", "画像", "이미지";
    ImageNote: "{0}（{1}）", "{0} ({1})", "{0}（{1}）", "{0} ({1})";
    Loading: "載入中…", "loading…", "読み込み中…", "불러오는 중…";
    ImageMissing: "找不到圖片", "image not found", "画像が見つかりません", "이미지를 찾을 수 없음";
    ImageEmpty: "圖是空的", "image is empty", "画像が空です", "빈 이미지";
    ImageUnreadable: "讀不了圖片：{0}", "cannot read image: {0}", "画像を読み込めません：{0}", "이미지를 읽을 수 없음: {0}";
    ImageTooLarge: "圖太大，畫不出來", "image is too large to draw", "画像が大きすぎて描画できません", "이미지가 너무 커서 그릴 수 없음";
    DiagramFailed: "無法畫成圖：{0}", "Cannot draw diagram: {0}", "図を描画できません：{0}", "다이어그램을 그릴 수 없음: {0}";
    DiagramDrawing: "圖表繪製中…", "Drawing diagram…", "図を描画中…", "다이어그램 그리는 중…";
}

pub fn t(key: Key) -> &'static str { key.all()[current() as usize] }

/// 代入 {0} {1} …（代進去的內容裡有大括號也不會再被代一次）
pub fn f(key: Key, args: &[&dyn Display]) -> String {
    use std::fmt::Write;
    let mut rest = t(key);
    let mut out = String::new();
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let arg = rest[i + 1..].split_once('}').and_then(|(n, tail)| Some((args.get(n.parse::<usize>().ok()?)?, tail)));
        match arg {
            Some((a, tail)) => { let _ = write!(out, "{a}"); rest = tail; }
            None => { out.push('{'); rest = &rest[i + 1..]; }
        }
    }
    out.push_str(rest);
    out
}

/// 一個和很多個的說法不同（英文）
pub fn plural(n: usize, one: Key, many: Key) -> Key { if n == 1 { one } else { many } }

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn detection() {
        for (tag, id, lang) in [("zh-TW", 0x0404, Lang::Zh), ("zh-CN", 0x0804, Lang::Zh), ("ja-JP", 0x0411, Lang::Ja), ("ko-KR", 0x0412, Lang::Ko), ("en-US", 0x0409, Lang::En), ("fr-FR", 0x040c, Lang::En)] {
            assert_eq!(Lang::from_tag(tag), lang, "{tag}");
            assert_eq!(Lang::from_tag(&format!("{}.UTF-8", tag.replace('-', "_"))), lang, "{tag}");
            assert_eq!(Lang::from_langid(id), lang, "{id:#x}");
        }
        assert_eq!(Lang::from_tag("C"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
        for l in Lang::ALL { assert_eq!(Lang::from_tag(l.code()), l); assert_eq!(resolve(Some(l.code())), l); }
    }

    fn slots(s: &str) -> BTreeSet<&str> { s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(n, _)| n)).collect() }

    #[test]
    fn table_is_complete() {
        assert!(Key::ALL.len() > 50);
        for &k in Key::ALL {
            let all = k.all();
            for (i, s) in all.iter().enumerate() {
                assert!(!s.trim().is_empty(), "{k:?} {:?}", Lang::ALL[i]);
                assert_eq!(slots(s), slots(all[0]), "{k:?} {:?}", Lang::ALL[i]);
            }
        }
        assert_eq!(Key::CountLabels.all().map(|s| s.lines().count()), [4; 4]);
    }

    #[test]
    fn formatting() {
        set(Lang::En);
        assert_eq!(f(Key::CannotRead, &[&"{1}.md", &"x"]), "Cannot read {1}.md: x");
        assert_eq!(f(plural(1, Key::WordsOne, Key::Words), &[&1]), "1 word");
        set(Lang::Zh);
        assert_eq!(f(Key::Words, &[&"1,234"]), "共 1,234 字");
    }

    /// `msgid "…"` / `msgstr "…"`（都寫在一行）
    fn po(text: &str) -> BTreeMap<String, String> {
        let unquote = |l: &str| l.trim().trim_start_matches('"').strip_suffix('"').unwrap_or("").to_string();
        let mut map = BTreeMap::new();
        let mut id = None;
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("msgid ") { id = Some(unquote(v)); }
            else if let Some(v) = line.strip_prefix("msgstr ") { if let Some(k) = id.take() { if !k.is_empty() { assert!(map.insert(k.clone(), unquote(v)).is_none(), "重複 {k}"); } } }
        }
        map
    }

    /// `.slint` 裡的 `@tr("…")` 三份翻譯都有、翻譯檔裡沒有多的；介面檔裡沒有漏掉 `@tr` 的中日韓字
    #[test]
    fn slint_strings_are_translated() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut used = BTreeSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !path.extension().is_some_and(|x| x == "slint") { continue; }
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                let code = if line.trim_start().starts_with("//") { "" } else { line.split(" // ").next().unwrap() };
                let mut parts = code.split('"');
                let mut before = parts.next().unwrap_or("");
                while let Some(s) = parts.next() {
                    if before.ends_with("@tr(") { used.insert(s.to_string()); }
                    // 例外：量字高用的「國」、語言選單裡用各自語言寫的名稱
                    else if s.chars().any(|c| c as u32 >= 0x3000 && c as u32 <= 0xffef) { assert!(["國", "繁體中文", "日本語", "한국어"].contains(&s), "{}：沒有 @tr 的字串 {s}", path.display()); }
                    before = parts.next().unwrap_or("");
                }
            }
        }
        assert!(used.len() > 20);
        for (lang, text) in [("en", include_str!("../translations/en/LC_MESSAGES/mdview.po")), ("ja", include_str!("../translations/ja/LC_MESSAGES/mdview.po")), ("ko", include_str!("../translations/ko/LC_MESSAGES/mdview.po"))] {
            let map = po(text);
            for k in &used { assert!(map.get(k).is_some_and(|v| !v.trim().is_empty()), "{lang} 缺 {k}"); }
            for k in map.keys() { assert!(used.contains(k), "{lang} 多了 {k}"); }
        }
    }
}
