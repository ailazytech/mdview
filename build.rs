fn main() {
    // perf.log 每行附版本，方便對照
    let commit = std::process::Command::new("git").args(["rev-parse", "--short", "HEAD"]).output().ok()
        .filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).unwrap_or_else(|| "?".into());
    println!("cargo:rustc-env=MDVIEW_COMMIT={commit}");
    // 建置時間：最後一個 commit 的時間；拿不到就用編譯的時間。版本號一樣時靠它分誰比較新
    let built = std::process::Command::new("git").args(["log", "-1", "--format=%ct"]).output().ok()
        .filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    println!("cargo:rustc-env=MDVIEW_BUILT={built}");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=translations");
    println!("cargo:rerun-if-changed=.git/logs/HEAD");
    slint_build::compile_with_config("ui/app.slint", slint_build::CompilerConfiguration::new().with_style("fluent".into())
        // 英、日、韓打包進執行檔（原文是繁中）
        .with_bundled_translations("translations").with_default_translation_context(slint_build::DefaultTranslationContext::None)).unwrap();
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("app.rc", embed_resource::NONE).manifest_optional().unwrap();
        // 開頭用不到的 DLL 第一次呼叫時才載入。設 MDVIEW_NO_DELAYLOAD 編出不延遲的版本做比較
        println!("cargo:rerun-if-env-changed=MDVIEW_NO_DELAYLOAD");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") && std::env::var_os("MDVIEW_NO_DELAYLOAD").is_none() {
            for dll in ["shell32", "shlwapi", "comctl32", "ole32", "oleaut32", "advapi32", "uxtheme", "ws2_32", "iphlpapi"] {
                println!("cargo:rustc-link-arg-bin=mdview=/DELAYLOAD:{dll}.dll");
            }
            println!("cargo:rustc-link-arg-bin=mdview=delayimp.lib");
        }
    }
}
