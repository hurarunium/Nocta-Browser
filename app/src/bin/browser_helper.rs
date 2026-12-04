//! Macの .app に入れる、補助のプロセス(描画・GPUなど)の実行ファイル。
//! WindowsではCEFが本体の実行ファイルを補助にも使うので、何もしない。

#[cfg(target_os = "macos")]
#[path = "../shared/mod.rs"]
#[allow(dead_code)] // 共有部分のうち、本体のプロセスだけが使うものがある
mod shared;

#[cfg(target_os = "macos")]
fn main() {
    use cef::{args::Args, *};

    let args = Args::new();

    #[cfg(feature = "sandbox")]
    let _sandbox = {
        let mut sandbox = cef::sandbox::Sandbox::new();
        sandbox.initialize(args.as_main_args());
        sandbox
    };

    let _loader = {
        let loader = library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), true);
        assert!(loader.load());
        loader
    };

    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);

    // 描画のプロセスでも app:// を登録するため、Appを渡す
    let mut app = shared::app::BrowserApp::new();
    execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
}

#[cfg(not(target_os = "macos"))]
fn main() {}
