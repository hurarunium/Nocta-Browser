//! 本体のプロセスと補助のプロセスで共有する処理。
//! 作りは cef-rs の作例 cefsimple を下敷きにしている。

use cef::*;
use std::path::PathBuf;

pub mod app;
pub mod client;
pub mod scheme;
pub mod state;

#[cfg(target_os = "macos")]
compile_error!(
    "Macでは、NSApplicationの準備(cefsimpleの mac/mod.rs に当たる処理)がまだ無い。Phase 0のMacの作業で入れる"
);

pub struct Library;

/// CEFのAPIの版を初期化する
pub fn load_cef() -> Library {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    Library
}

/// プロフィールのデータ(Cookie・キャッシュなど)の置き場所。リポジトリの外に置く
fn profile_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"));

    base.map(|base| base.join("browser"))
}

pub fn run_main(main_args: &MainArgs, cmd_line: &CommandLine, sandbox_info: *mut u8) {
    let switch = CefString::from("type");
    let is_browser_process = cmd_line.has_switch(Some(&switch)) != 1;

    // 補助のプロセスでも app:// を登録するため、Appを渡す
    let mut app = app::BrowserApp::new();
    let ret = execute_process(Some(main_args), Some(&mut app), sandbox_info);

    if !is_browser_process {
        // 補助のプロセスは、ここで終わる
        assert!(ret >= 0, "補助のプロセスを起動できませんでした");
        return;
    }
    assert_eq!(ret, -1, "本体のプロセスを起動できませんでした");

    let root = profile_dir().expect("プロフィールの置き場所を決められませんでした");
    let profile = root.join("Default");
    let settings = Settings {
        no_sandbox: !cfg!(feature = "sandbox") as _,
        root_cache_path: CefString::from(root.to_string_lossy().as_ref()),
        cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        ..Default::default()
    };
    assert_eq!(
        initialize(Some(main_args), Some(&settings), Some(&mut app), sandbox_info),
        1,
        "CEFを初期化できませんでした"
    );

    run_message_loop();
    shutdown();
}
