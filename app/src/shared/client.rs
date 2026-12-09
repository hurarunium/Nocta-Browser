//! ブラウザごとの出来事(作られた・閉じた・タイトルが変わった・読み込みの状態 など)を受け取る。
//! どれもUIのスレッドで呼ばれる。

use super::history;
use super::inject::GESTURE_MESSAGE;
use super::keyboard::AppKeyboardHandler;
use super::navigation;
use super::state::{self, Role};
use super::tabs;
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

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(NoctaFocusHandler::new(self.role, self.tab_id))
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

/// ジェスチャーを動かし、上の帯の吹き出しに、何をしたかを出す(線は描かない。設計書「ジェスチャー」)。
/// 割り当てを設定で変えられるようにするのは Phase 5。いまは既定の5つ(完成図の DEFAULT_SETTINGS)
fn run_gesture(dirs: &str) {
    let label = match dirs {
        "DR" => {
            if let Some(tab) = state::active_tab() {
                tabs::close(tab.id);
            }
            "タブを閉じる"
        }
        "D" => {
            tabs::open_new();
            "新しいタブ"
        }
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
            // 履歴を先に変える(タブを変えたときの知らせで、履歴の一覧も新しくなるように)
            history::on_title(self.tab_id, &title);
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
                history::on_address(self.tab_id, &url);
                let favicon = favicon_of(&url);
                state::update_tab(self.tab_id, |tab| {
                    tab.url = url;
                    tab.favicon = favicon;
                });
            }
        }
    }
}

/// ページのファビコンのURL。サイトの直下の favicon.ico を使う(読めなければ、左の帯が頭文字に差し替える)。
/// on_favicon_urlchange で届く一覧(CefStringList)は、cef 158.0.0 では空で届き、直接数えると落ちたので使わない(12/09)
fn favicon_of(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return String::new();
    }
    let after_scheme = url.find("://").map_or(0, |i| i + 3);
    let end = url[after_scheme..].find(['/', '?', '#']).map_or(url.len(), |i| after_scheme + i);
    format!("{}/favicon.ico", &url[..end])
}

wrap_load_handler! {
    struct NoctaLoadHandler {
        tab_id: u32,
    }

    impl LoadHandler {
        // 戻る・進むは、この通知の値を使う(on_load_end の時点では、まだ古いことがある。Phase 1)
        // 新しいページ(文書)を読み込み始めたとき。同じページの中の移動(#・history.pushState/replaceState)では呼ばれない。
        // ページの場所の知らせ(on_address_change)より先に来る(12/09、Macで確かめた)。履歴の見分けに使う(history.rs)
        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            if self.tab_id != 0 && frame.is_some_and(|frame| frame.is_main() != 0) {
                history::on_load_start(self.tab_id);
            }
        }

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
            // 上の帯の `-webkit-app-region: drag` の場所を、窓をつかめる場所にする
            if self.role == Role::Top {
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
            // 画面用のブラウザでは、入力欄(コピー・貼り付け)のほかは、右クリックのメニューを出さない。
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

wrap_focus_handler! {
    struct NoctaFocusHandler {
        role: Role,
        tab_id: u32,
    }

    impl FocusHandler {
        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            // 分割中に、もう一方のページを押したら、そちらを「いまのタブ」にする
            if self.role == Role::Page {
                let tab = self.tab_id;
                ui_thread::post(move || tabs::focus_pane(tab));
            }
        }
    }
}

/// ページが開こうとした新しい窓を、新しいタブとして開くか。ページで開いてよい方式だけ
fn openable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower == "about:blank"
}

wrap_life_span_handler! {
    struct NoctaLifeSpanHandler {
        role: Role,
        tab_id: u32,
    }

    impl LifeSpanHandler {
        // リンクの新しいタブ(target=_blank・window.open・Ctrl+クリック・中ボタン)は、新しい窓を作らずに止め、
        // 開いたタブの右に、新しいタブとして開く(設計書「タブとワークスペース」)
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            if self.role != Role::Page {
                // 画面用のブラウザからは、新しい窓を開かない
                return 1;
            }
            let url = target_url.map(CefString::to_string).unwrap_or_default();
            if openable(&url) {
                let background = target_disposition == WindowOpenDisposition::NEW_BACKGROUND_TAB;
                let opener = self.tab_id;
                ui_thread::post(move || tabs::open_from_page(opener, &url, background));
            }
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            let Some(browser) = browser else { return };
            state::add_browser(self.role, self.tab_id, browser.clone());
            // 画面が読み込まれる前の状態も、届くように送り直す(画面は読み込み後に ipc/state でも取り直す)
            state::broadcast();
        }

        // ブラウザを閉じる用意ができたとき。既定(0を返す)では、CEF が親の窓に「閉じる」を送り、窓ごと閉じに行く。
        // タブのページは窓を閉じずに、ページの場所からビューを外して閉じ終える(外すと on_before_close が来る)。
        // 窓を閉じる途中は、既定のまま窓を閉じる
        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            if self.role != Role::Page || state::is_closing() {
                return 0;
            }
            if let Some(browser) = browser {
                window::page_closed(browser);
            }
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            let Some(browser) = browser else { return };
            if self.role == Role::Page {
                window::page_closed(browser);
            }
            if state::remove_browser(browser) == 0 {
                // すべて閉じたら、アプリを終える
                quit_message_loop();
            } else if state::is_closing() {
                // 閉じる途中なら、窓をもう一度閉じる。残りのブラウザに閉じるよう頼み直し、
                // すべて閉じたら窓が閉じる
                ui_thread::post(window::close);
            }
        }
    }
}
