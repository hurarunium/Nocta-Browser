//! ブラウザごとの出来事(作られた・閉じた・タイトルが変わった・読み込みの状態 など)を受け取る。
//! どれもUIのスレッドで呼ばれる。

use super::inject::GESTURE_MESSAGE;
use super::keyboard::AppKeyboardHandler;
use super::navigation;
use super::state::{self, Role};
use super::ui_thread;
use super::window;
use cef::*;
use serde_json::json;

wrap_client! {
    pub struct BrowserClient {
        role: Role,
        // ページ用のブラウザのときの、タブの番号(ほかは0)
        tab_id: u32,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(NoctaDisplayHandler::new(self.role, self.tab_id))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(NoctaLifeSpanHandler::new(self.role, self.tab_id))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(NoctaLoadHandler::new(self.tab_id))
        }

        fn drag_handler(&self) -> Option<DragHandler> {
            Some(NoctaDragHandler::new(self.role))
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(NoctaContextMenuHandler::new(self.role))
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            // 拡大・縮小と開発者ツールのキーは、どのブラウザで押しても受け取る
            Some(AppKeyboardHandler::new())
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> ::std::os::raw::c_int {
            // ページに差し込んだスクリプト(inject.rs)からのメッセージは、ページ用のブラウザでだけ受ける。
            // ジェスチャーは、どのサイトから来ても同じ動きなので、送り元のURLは見ない
            // (サイトで扱いを変えるパスワードの保存・入力(Phase 8)は、Frame::url() で送り元を見る)
            let Some(message) = message else { return 0 };
            if self.role != Role::Page || CefString::from(&message.name()).to_string() != GESTURE_MESSAGE {
                return 0;
            }
            let dirs = message
                .argument_list()
                .map(|args| CefString::from(&args.string(0)).to_string())
                .unwrap_or_default();
            run_gesture(&dirs);
            1
        }
    }
}

/// なぞった向きの並びを、矢印にする("UD" → "↑↓")
fn arrows_of(dirs: &str) -> String {
    dirs.chars()
        .map(|d| match d {
            'U' => '↑',
            'D' => '↓',
            'L' => '←',
            'R' => '→',
            other => other,
        })
        .collect()
}

/// ジェスチャーを動かし、殻の上の帯の吹き出しに、何をしたかを出す(線は描かない。設計書「ジェスチャー」)。
/// 割り当てを設定で変えられるようにするのは Phase 5。いまは既定のうち、1つのタブでできるものだけ
fn run_gesture(dirs: &str) {
    let label = match dirs {
        "L" => {
            navigation::go_back();
            "戻る"
        }
        "R" => {
            navigation::go_forward();
            "進む"
        }
        "UD" => {
            navigation::reload();
            "再読み込み"
        }
        _ => return,
    };
    state::notify(json!({ "kind": "gesture", "text": format!("{} {label}", arrows_of(dirs)) }));
}

wrap_display_handler! {
    struct NoctaDisplayHandler {
        role: Role,
        tab_id: u32,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if self.role != Role::Page {
                return;
            }
            let title = title.map(CefString::to_string).unwrap_or_default();
            state::update_tab(self.tab_id, |tab| tab.title = title.clone());
            if state::active_tab().is_some_and(|tab| tab.id == self.tab_id) {
                window::set_title(&title);
            }
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            let is_main = frame.is_some_and(|frame| frame.is_main() != 0);
            if self.role == Role::Page && is_main {
                let url = url.map(CefString::to_string).unwrap_or_default();
                state::update_tab(self.tab_id, |tab| tab.url = url);
            }
        }
    }
}

wrap_load_handler! {
    struct NoctaLoadHandler {
        tab_id: u32,
    }

    impl LoadHandler {
        // 戻る・進むは、この通知の値を使う(on_load_end の時点では、まだ古いことがある。Phase 1)
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            can_go_back: ::std::os::raw::c_int,
            can_go_forward: ::std::os::raw::c_int,
        ) {
            if self.tab_id == 0 {
                return;
            }
            state::update_tab(self.tab_id, |tab| {
                tab.loading = is_loading != 0;
                tab.can_go_back = can_go_back != 0;
                tab.can_go_forward = can_go_forward != 0;
            });
        }
    }
}

wrap_drag_handler! {
    struct NoctaDragHandler {
        role: Role,
    }

    impl DragHandler {
        fn on_draggable_regions_changed(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            regions: Option<&[DraggableRegion]>,
        ) {
            // 殻の `-webkit-app-region: drag` の場所を、窓をつかめる場所にする
            if self.role == Role::Shell {
                window::set_draggable_regions(regions);
            }
        }
    }
}

wrap_context_menu_handler! {
    struct NoctaContextMenuHandler {
        role: Role,
    }

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            // 殻と浮きでは、入力欄(コピー・貼り付け)のほかは、右クリックのメニューを出さない。
            // ページのメニューを絞るのは Phase 5
            if self.role == Role::Page {
                return;
            }
            let editable = params.is_some_and(|params| params.is_editable() != 0);
            if !editable && let Some(model) = model {
                model.clear();
            }
        }
    }
}

wrap_life_span_handler! {
    struct NoctaLifeSpanHandler {
        role: Role,
        tab_id: u32,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            let Some(browser) = browser else { return };
            state::add_browser(self.role, self.tab_id, browser.clone());
            // 画面が読み込まれる前の状態も、届くように送り直す(画面は読み込み後に ipc/state でも取り直す)
            state::broadcast();
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            let Some(browser) = browser else { return };
            if state::remove_browser(browser) == 0 {
                // すべて閉じたら、アプリを終える
                quit_message_loop();
            } else if state::is_closing() && self.role != Role::Shell {
                // 重ねたブラウザは、閉じても窓へ知らせない。閉じ終わったら、窓をもう一度閉じる
                ui_thread::post(window::close_again);
            }
        }
    }
}
