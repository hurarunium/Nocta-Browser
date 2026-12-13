//! 本体のプロセスと補助のプロセスで共有する処理。
//! 作りは cef-rs の作例 cefsimple を下敷きにしている。

use cef::*;
use std::path::PathBuf;

pub mod about;
pub mod app;
pub mod blocker;
pub mod bookmarks;
pub mod client;
pub mod downloads;
pub mod history;
pub mod home;
pub mod inject;
pub mod keyboard;
pub mod navigation;
pub mod passwords;
pub mod permissions;
pub mod quit;
pub mod scheme;
pub mod settings;
pub mod sleep;
pub mod state;
pub mod store;
pub mod tabs;
pub mod tools;
pub mod ui_thread;
pub mod update;
pub mod window;

#[cfg(target_os = "macos")]
pub mod mac;

/// CEFの本体を読み込んだ印。Macでは、これを手放すとCEFの本体が外れるので、終わるまで持っておく
#[cfg(target_os = "macos")]
pub type Library = library_loader::LibraryLoader;

#[cfg(not(target_os = "macos"))]
pub struct Library;

/// CEFの本体を読み込み、APIの版を初期化する(本体のプロセス用)
pub fn load_cef() -> Library {
    // Macでは、CEFの本体(フレームワーク)を .app の Contents/Frameworks から読み込む
    #[cfg(target_os = "macos")]
    let library = {
        let exe = std::env::current_exe().expect("実行ファイルの場所が分かりませんでした");
        let loader = library_loader::LibraryLoader::new(&exe, false);
        assert!(loader.load(), "CEFの本体を読み込めませんでした");
        loader
    };
    #[cfg(not(target_os = "macos"))]
    let library = Library;

    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);

    // Macでは、CEFに触る前に NSApplication を CEF向けのクラスで作る
    #[cfg(target_os = "macos")]
    mac::setup_application();

    library
}

/// プロフィールのデータ(Cookie・キャッシュなど)の置き場所。リポジトリの外に置く
pub(crate) fn profile_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"));

    base.map(|base| base.join("Nocta"))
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

    // 保存していた設定・ワークスペース・タブを読み込む(窓は、メッセージループの中で、この値から作る)
    let loaded = store::open(&root);
    state::apply_settings(&loaded.settings);
    settings::restore(&loaded.settings);
    bookmarks::restore(loaded.bookmarks);
    passwords::restore(loaded.logins);
    history::restore(loaded.history, loaded.last_history_id);
    tabs::restore(loaded.session);
    let settings = Settings {
        no_sandbox: !cfg!(feature = "sandbox") as _,
        root_cache_path: CefString::from(root.to_string_lossy().as_ref()),
        cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        ..Default::default()
    };
    if initialize(Some(main_args), Some(&settings), Some(&mut app), sandbox_info) != 1 {
        // すでに動いている本体に知らせたとき(2回目の起動)は、初期化は失敗の扱いで戻る。
        // そのときは、本体が窓を前に出すので、何もせず静かに終わる
        let notified = sys::cef_resultcode_t::CEF_RESULT_CODE_NORMAL_EXIT_PROCESS_NOTIFIED as i32;
        if get_exit_code() as i32 == notified {
            store::close();
            return;
        }
        panic!("CEFを初期化できませんでした(終了コード {})", get_exit_code());
    }

    // 広告と追跡の規則を読み込み始める(読み込み終えるまでは、何も止めない)
    blocker::start(&root, loaded.site_exceptions);

    // Macでは、アプリのデリゲートとメニュー(⌘Q・⌘C など)を付ける
    #[cfg(target_os = "macos")]
    let _delegate = mac::setup_app_delegate();

    run_message_loop();
    shutdown();
    // 書き残しの保存を書き終えてから終わる
    store::close();
}
