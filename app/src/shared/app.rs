//! アプリの起動。窓の組み立ては window.rs

use super::inject::InjectHandler;
use super::scheme;
use super::window;
use cef::*;

wrap_app! {
    pub struct BrowserApp;

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Macのデバッグ版では、Cookieなどを暗号化する鍵を、キーチェーンではなく仮の鍵で持つ。
            // デバッグ版は仮の署名で、ビルドのたびに署名が変わり、キーチェーンが毎回パスワードを求めるため。
            // リリース版の鍵の扱いは、Phase 8(パスワード)の前に決める
            #[cfg(all(target_os = "macos", debug_assertions))]
            if let Some(command_line) = command_line {
                command_line.append_switch(Some(&CefString::from("use-mock-keychain")));
            }
            #[cfg(not(all(target_os = "macos", debug_assertions)))]
            let _ = command_line;
        }

        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            // app:// を、普通のWebと同じ扱い(相対パス・fetch・モジュール)ができる形で登録する。
            // どのプロセスでも同じ登録が要る
            let Some(registrar) = registrar else { return };
            let options = SchemeOptions::STANDARD.get_raw()
                | SchemeOptions::SECURE.get_raw()
                | SchemeOptions::CORS_ENABLED.get_raw()
                | SchemeOptions::FETCH_ENABLED.get_raw();
            // 引数の整数の型は、OSで違う(Windowsはu32、Macはi32)。どちらでも通るよう `as _` で合わせる
            registrar.add_custom_scheme(Some(&CefString::from(scheme::SCHEME)), options as _);
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(AppBrowserProcessHandler::new())
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            // ページのプロセスで、ページに小さなスクリプトを差し込む(inject.rs)
            Some(InjectHandler::new())
        }
    }
}

wrap_browser_process_handler! {
    struct AppBrowserProcessHandler;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            window::create();
        }

        fn on_already_running_app_relaunch(
            &self,
            _command_line: Option<&mut CommandLine>,
            _current_directory: Option<&CefString>,
        ) -> ::std::os::raw::c_int {
            // 2回目に起動されたら、新しい窓は作らず、今の窓を前に出す
            // (何もしないと、CEFがChromeの形の新しい窓を開いてしまう)
            window::bring_to_front();
            1
        }
    }
}
