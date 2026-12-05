//! ブラウザごとの出来事(作られた・閉じた・タイトルが変わった など)を受け取る

use super::keyboard::AppKeyboardHandler;
use super::state::{self, Role};
use cef::*;

wrap_client! {
    pub struct BrowserClient {
        role: Role,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(BrowserDisplayHandler::new(self.role))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(BrowserLifeSpanHandler::new(self.role))
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            // 拡大・縮小と開発者ツールのキーは、左右どちらのブラウザで押しても受け取る
            Some(AppKeyboardHandler::new())
        }
    }
}

wrap_display_handler! {
    struct BrowserDisplayHandler {
        role: Role,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if self.role == Role::Page {
                state::update_page(Some(title.map(CefString::to_string).unwrap_or_default()), None);
            }
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            let is_main = frame.map(|frame| frame.is_main() != 0).unwrap_or(false);
            if self.role == Role::Page && is_main {
                state::update_page(None, Some(url.map(CefString::to_string).unwrap_or_default()));
            }
        }
    }
}

wrap_life_span_handler! {
    struct BrowserLifeSpanHandler {
        role: Role,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            state::set_browser(self.role, browser.cloned());
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            state::set_browser(self.role, None);
            if state::all_closed() {
                // 2つとも閉じたら、アプリを終える
                quit_message_loop();
            }
        }
    }
}
