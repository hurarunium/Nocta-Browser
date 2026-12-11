//! ブラウザごとの出来事(作られた・閉じた・タイトルが変わった・読み込みの状態 など)を受け取る。
//! どれもUIのスレッドで呼ばれる。

use super::blocker;
use super::downloads;
use super::history;
use super::inject::{BUSY_MESSAGE, COSMETIC_MESSAGE, FILL_MESSAGE, GESTURE_MESSAGE, LOGIN_MESSAGE};
use super::keyboard::AppKeyboardHandler;
use super::navigation;
use super::passwords;
use super::permissions;
use super::quit;
use super::scheme;
use super::settings;
use super::sleep;
use super::state::{self, Role, TabView};
use super::tabs;
use super::tools;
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

        fn audio_handler(&self) -> Option<AudioHandler> {
            (self.role == Role::Page).then(|| NoctaAudioHandler::new(self.tab_id))
        }

        fn drag_handler(&self) -> Option<DragHandler> {
            Some(NoctaDragHandler::new(self.role))
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(NoctaContextMenuHandler::new(self.role, self.tab_id))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            // ダウンロードは、ページ用のブラウザからだけ受ける
            (self.role == Role::Page).then(NoctaDownloadHandler::new)
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            // ページからの許可(カメラ・通知など)は、ページ用のブラウザでだけ受ける
            (self.role == Role::Page).then(|| NoctaPermissionHandler::new(self.tab_id))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            // 広告と追跡は、ページ用のブラウザの通信でだけ止める(画面の app:// は見ない)。
            // 画面用のブラウザでは、外のサイトへ移るのを断る
            if self.role.is_ui() { Some(UiRequestHandler::new()) } else { Some(NoctaRequestHandler::new(self.tab_id)) }
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            (self.role == Role::Page).then(|| NoctaJsdialogHandler::new(self.tab_id))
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
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> ::std::os::raw::c_int {
            // ページに差し込んだスクリプト(inject.rs)からのメッセージは、ページ用のブラウザでだけ受ける。
            // ジェスチャーは、どのサイトから来ても同じ動きなので、送り元のURLは見ない
            // (サイトで扱いを変えるパスワードの保存・入力(Phase 8)は、Frame::url() で送り元を見る)
            let Some(message) = message else { return 0 };
            if self.role != Role::Page {
                return 0;
            }
            let name = CefString::from(&message.name()).to_string();
            let text = message
                .argument_list()
                .map(|args| CefString::from(&args.string(0)).to_string())
                .unwrap_or_default();
            if name == GESTURE_MESSAGE {
                run_gesture(&text);
                return 1;
            }
            // パスワード(P-11)。どのサイトかは、送ってきたフレームの URL(Chromium が知っているもの)で決める
            if name == LOGIN_MESSAGE {
                if let Some(frame) = frame {
                    passwords::on_login(self.tab_id, &CefString::from(&frame.url()).to_string(), &text);
                }
                return 1;
            }
            if name == FILL_MESSAGE {
                if let Some(frame) = frame {
                    passwords::on_fill_request(self.tab_id, frame);
                }
                return 1;
            }
            // 書きかけ・音の知らせ(眠らせないため)
            if name == BUSY_MESSAGE {
                if let Some(frame) = frame {
                    sleep::on_message(self.tab_id, CefString::from(&frame.identifier()).to_string(), &text);
                }
                return 1;
            }
            if name == COSMETIC_MESSAGE {
                // どのサイトかは、ページが名乗るものではなく、Chromium が知っているフレームの URL で決める
                if let Some(frame) = frame {
                    let page_url = browser
                        .and_then(|b| b.main_frame())
                        .map(|f| CefString::from(&f.url()).to_string())
                        .unwrap_or_default();
                    hide_elements(frame, &page_url, &text);
                }
                return 1;
            }
            0
        }
    }
}

/// 一度に受け取る class・id の数の上限(ページが大きすぎるものを送っても、重くしない)
const COSMETIC_LIMIT: usize = 2000;

/// 差し込んだスクリプトから届いた {"first":真偽,"c":[class…],"i":[id…]}(inject.rs)の、文字の並びを取り出す
fn strings_of(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(|v| v.as_str()).take(COSMETIC_LIMIT).map(str::to_string).collect())
        .unwrap_or_default()
}

/// 要素を隠す規則の CSS を作り、そのフレームに差し込む(設計書「広告と追跡」の要素を隠す規則)
fn hide_elements(frame: &mut Frame, page_url: &str, text: &str) {
    let Ok(request) = serde_json::from_str::<serde_json::Value>(text) else { return };
    let first = request.get("first").and_then(|v| v.as_bool()).unwrap_or(false);
    let (classes, ids) = (strings_of(&request, "c"), strings_of(&request, "i"));
    let frame_url = CefString::from(&frame.url()).to_string();
    let Some(css) = blocker::cosmetic_css(&frame_url, page_url, first, &classes, &ids) else {
        return;
    };
    // CSS は JSON の文字列にして渡す(引用符などで、スクリプトが壊れないように)
    let code = format!(
        "(function (css) {{\
           const add = () => {{ const s = document.createElement('style'); s.textContent = css;\
             (document.head || document.documentElement).appendChild(s); }};\
           if (document.documentElement) add(); else document.addEventListener('readystatechange', add, {{ once: true }});\
         }})({});",
        serde_json::Value::String(css)
    );
    frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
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

/// ジェスチャーを、設定の割り当てどおりに動かし、上の帯の吹き出しに、何をしたかを出す
/// (線は描かない。設計書「ジェスチャー」)。割り当ての無い向き・「何もしない」は、何も出さない
fn run_gesture(dirs: &str) {
    let Some(action) = settings::gesture_action(dirs) else { return };
    match action.as_str() {
        "closeTab" => {
            if let Some(tab) = state::active_tab() {
                tabs::close(tab.id);
            }
        }
        "back" => navigation::go_back(),
        "forward" => navigation::go_forward(),
        "newTab" => tabs::open_new(),
        "reload" => navigation::reload(),
        "home" => navigation::set_view(TabView::Home),
        "nextWorkspace" => tabs::next_workspace(),
        _ => return,
    }
    let label = settings::action_label(&action);
    state::notify(json!({ "kind": "gesture", "text": format!("{} {label}", arrows_of(dirs)) }));
}

wrap_audio_handler! {
    // 音が出始めたことだけを知る(0を返すと、CEF は音を取り込まず、いつもどおり鳴らす)
    struct NoctaAudioHandler {
        tab_id: u32,
    }

    impl AudioHandler {
        fn audio_parameters(
            &self,
            _browser: Option<&mut Browser>,
            _params: Option<&mut AudioParameters>,
        ) -> ::std::os::raw::c_int {
            let tab = self.tab_id;
            ui_thread::run(move || sleep::on_sound(tab));
            0
        }
    }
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
        }

        // カメラ・マイクを使い始めた・やめた
        fn on_media_access_change(
            &self,
            _browser: Option<&mut Browser>,
            has_video_access: ::std::os::raw::c_int,
            has_audio_access: ::std::os::raw::c_int,
        ) {
            if self.role == Role::Page {
                sleep::on_capture(self.tab_id, has_video_access != 0 || has_audio_access != 0);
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
                let mut back_home = false;
                state::update_tab(self.tab_id, |tab| {
                    tab.url = url;
                    tab.favicon = favicon;
                    // ホームから開いたページで「戻る」と、ホームの下の空白のページに着く。そのときはホームを出し直す
                    if tab.home_origin && tab.view == TabView::Web && tab.is_blank() {
                        tab.view = TabView::Home;
                        back_home = true;
                    }
                });
                if back_home {
                    window::sync_pages();
                }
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
                sleep::on_load_start(self.tab_id);
            }
        }

        // 読み込みが終わったら、倍率を読み直す(Chromium はサイトごとに倍率を覚えている)
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: ::std::os::raw::c_int) {
            if self.tab_id != 0 && frame.is_some_and(|frame| frame.is_main() != 0) {
                tools::refresh_zoom(self.tab_id);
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

/// ページの右クリックのメニューに足す項目の番号(CEF の MENU_ID_USER_FIRST から)
const MENU_OPEN_LINK: i32 = 26500;
const MENU_INSPECT: i32 = 26501;
const MENU_COPY_LINK: i32 = 26502;
const MENU_SAVE_IMAGE: i32 = 26503;

/// ページの右クリックのメニューを、決めた項目だけで作り直す(P-09)。
/// 戻る・進む・再読み込み・編集(切り取り・コピー・貼り付け・すべて選択)・リンクを新しいタブで開く・
/// リンクのアドレスをコピー・画像を保存・検証。
/// CEF が持つ項目(戻るなど)は、CEF の番号で入れれば CEF が動かす。足した項目は on_context_menu_command で動かす
fn build_page_menu(browser: Option<&Browser>, params: &ContextMenuParams, model: &MenuModel) {
    model.clear();
    let add = |id: i32, label: &str, enabled: bool| {
        model.add_item(id, Some(&CefString::from(label)));
        model.set_enabled(id, enabled as i32);
    };
    let separate = || {
        if model.count() > 0 && model.type_at(model.count() - 1) != MenuItemType::SEPARATOR {
            model.add_separator();
        }
    };
    let link = CefString::from(&params.link_url()).to_string();
    if !link.is_empty() {
        add(MENU_OPEN_LINK, "リンクを新しいタブで開く", true);
        add(MENU_COPY_LINK, "リンクのアドレスをコピー", true);
        separate();
    }
    let image = params.media_type() == ContextMenuMediaType::IMAGE
        && !CefString::from(&params.source_url()).to_string().is_empty();
    if image {
        add(MENU_SAVE_IMAGE, "画像を保存", true);
        separate();
    }
    let editable = params.is_editable() != 0;
    let has_selection = !CefString::from(&params.selection_text()).to_string().is_empty();
    type Flag = sys::cef_context_menu_edit_state_flags_t;
    let flags = Flag::from(params.edit_state_flags()).0;
    let can = |flag: Flag| flags & flag.0 != 0;
    if editable {
        add(MenuId::UNDO.get_raw() as i32, "元に戻す", can(Flag::CM_EDITFLAG_CAN_UNDO));
        add(MenuId::REDO.get_raw() as i32, "やり直す", can(Flag::CM_EDITFLAG_CAN_REDO));
        separate();
        add(MenuId::CUT.get_raw() as i32, "切り取り", can(Flag::CM_EDITFLAG_CAN_CUT));
        add(MenuId::COPY.get_raw() as i32, "コピー", can(Flag::CM_EDITFLAG_CAN_COPY));
        add(MenuId::PASTE.get_raw() as i32, "貼り付け", can(Flag::CM_EDITFLAG_CAN_PASTE));
        add(MenuId::SELECT_ALL.get_raw() as i32, "すべて選択", can(Flag::CM_EDITFLAG_CAN_SELECT_ALL));
        separate();
    } else if has_selection {
        add(MenuId::COPY.get_raw() as i32, "コピー", true);
        separate();
    }
    if !editable && link.is_empty() && !has_selection && !image {
        let (back, forward) = browser.map_or((false, false), |b| (b.can_go_back() != 0, b.can_go_forward() != 0));
        add(MenuId::BACK.get_raw() as i32, "戻る", back);
        add(MenuId::FORWARD.get_raw() as i32, "進む", forward);
        add(MenuId::RELOAD.get_raw() as i32, "再読み込み", true);
        separate();
    }
    add(MENU_INSPECT, "検証", true);
}

wrap_context_menu_handler! {
    struct NoctaContextMenuHandler {
        role: Role,
        tab_id: u32,
    }

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            let (Some(params), Some(model)) = (params, model) else { return };
            if self.role == Role::Page {
                build_page_menu(browser.as_deref(), params, model);
                return;
            }
            // 画面用のブラウザでは、入力欄(コピー・貼り付け)のほかは、右クリックのメニューを出さない
            if params.is_editable() == 0 {
                model.clear();
            }
        }

        fn on_context_menu_command(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            command_id: ::std::os::raw::c_int,
            _event_flags: EventFlags,
        ) -> ::std::os::raw::c_int {
            let (Some(browser), Some(params)) = (browser, params) else { return 0 };
            match command_id {
                MENU_OPEN_LINK => {
                    let url = CefString::from(&params.link_url()).to_string();
                    if openable(&url) {
                        let opener = self.tab_id;
                        ui_thread::post(move || tabs::open_from_page(opener, &url, true));
                    }
                    1
                }
                MENU_COPY_LINK => {
                    let url = CefString::from(&params.link_url()).to_string();
                    if let Err(e) = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(url)) {
                        eprintln!("リンクのアドレスをコピーできませんでした: {e}");
                    }
                    1
                }
                // 画像は、ふつうのダウンロードと同じに保存する(downloads.rs)
                MENU_SAVE_IMAGE => {
                    let url = CefString::from(&params.source_url()).to_string();
                    if let Some(host) = browser.host() {
                        host.start_download(Some(&CefString::from(url.as_str())));
                    }
                    1
                }
                MENU_INSPECT => {
                    tools::inspect_at(browser, params.xcoord(), params.ycoord());
                    1
                }
                // ほか(戻る・コピーなど)は、CEF に任せる
                _ => 0,
            }
        }
    }
}

wrap_download_handler! {
    struct NoctaDownloadHandler;

    impl DownloadHandler {
        // ダウンロードを受ける(cef-rs では、書かないと0が返り、すべて断られる)
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> ::std::os::raw::c_int {
            1
        }

        // 保存する場所を決めて、尋ねずに始める(1を返すと、こちらで扱う)
        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> ::std::os::raw::c_int {
            let (Some(item), Some(callback)) = (download_item, callback) else { return 0 };
            let suggested = suggested_name.map(CefString::to_string).unwrap_or_default();
            let Some(path) = downloads::path_for(item.id(), &suggested) else { return 0 };
            let path_text = path.to_string_lossy().into_owned();
            callback.cont(Some(&CefString::from(path_text.as_str())), 0);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            state::broadcast();
            state::notify(json!({ "kind": "gesture", "text": format!("ダウンロード: {name}") }));
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            if downloads::update(item, callback.map(|c| c.clone())) {
                state::broadcast();
            }
        }
    }
}

wrap_permission_handler! {
    struct NoctaPermissionHandler {
        tab_id: u32,
    }

    impl PermissionHandler {
        // 通知・位置情報など。1を返すと、こちらで返事をする
        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            permissions::request_prompt(self.tab_id, prompt_id, &origin, requested_permissions, callback.clone());
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            permissions::on_dismissed(prompt_id);
        }

        // カメラ・マイク・画面の共有
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            permissions::request_media(self.tab_id, &origin, requested_permissions, callback.clone());
            1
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
            if let Some(browser) = browser
                && !window::page_closed(browser)
                && !tabs::on_page_accepted(self.tab_id)
                && !sleep::on_page_accepted(self.tab_id)
                && !tabs::on_delete_accepted(self.tab_id)
            {
                // タブを閉じているのでなければ、終了してよいかを尋ねた答え。まだ閉じない(quit.rs)
                quit::on_page_accepted(browser);
            }
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            let Some(browser) = browser else { return };
            if self.role == Role::Page {
                window::page_closed(browser);
            }
            let remaining = state::remove_browser(browser);
            if self.role == Role::Page {
                quit::on_page_accepted(browser);
            }
            if remaining == 0 {
                // すべて閉じたら、起動している間だけ覚えた許可を消して、アプリを終える
                permissions::forget_allowed();
                quit_message_loop();
            } else if state::is_closing() {
                // 閉じる途中なら、窓をもう一度閉じる。残りのブラウザに閉じるよう頼み直し、
                // すべて閉じたら窓が閉じる
                ui_thread::post(window::close);
            }
        }
    }
}

wrap_jsdialog_handler! {
    // ページの尋ねる窓。窓そのものは CEF の標準のものを使い、終了の途中かどうかだけを見る(quit.rs)
    struct NoctaJsdialogHandler {
        tab_id: u32,
    }

    impl JsdialogHandler {
        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            // 終了の途中か、タブを閉じるときなら、どのページのことか分かるよう、そのタブを前に出す
            let asking = tabs::is_asking(self.tab_id) || tabs::is_asking_delete(self.tab_id);
            if browser.is_some_and(|browser| quit::on_dialog_opened(browser)) || asking {
                let tab = self.tab_id;
                ui_thread::post(move || tabs::bring_to_front(tab));
            } else if let Some(callback) = callback
                && sleep::on_dialog(self.tab_id)
            {
                // 眠らせようとしただけなので、窓を出さずに「離れない」と答える
                callback.cont(0, None);
                return 1;
            }
            0
        }

        fn on_dialog_closed(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                quit::on_dialog_closed(browser);
            }
        }
    }
}

wrap_request_handler! {
    // 画面用のブラウザの通信の受け口
    struct UiRequestHandler;

    impl RequestHandler {
        // 画面用のブラウザは app:// の入口(裏側への依頼)を持つので、自分の画面のほかへは移らせない。
        // リンクやファイルを帯などに落とすと、そこで開こうとするため(1を返すと断る)
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: ::std::os::raw::c_int,
            _is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let url = request.map(|r| CefString::from(&r.url()).to_string()).unwrap_or_default();
            !scheme::is_ui_url(&url) as _
        }
    }
}

wrap_request_handler! {
    struct NoctaRequestHandler {
        tab_id: u32,
    }

    impl RequestHandler {
        // IO のスレッドで、通信ごとに呼ばれる。止めるかどうかは、次の on_before_resource_load で決める
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            is_navigation: ::std::os::raw::c_int,
            _is_download: ::std::os::raw::c_int,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
        ) -> Option<ResourceRequestHandler> {
            // タブのいちばん上のページが移るときは、止めた数を0に戻す
            if is_navigation != 0 && frame.is_some_and(|f| f.is_main() != 0) {
                blocker::reset(self.tab_id);
            }
            Some(NoctaResourceRequestHandler::new(self.tab_id))
        }
    }
}

wrap_resource_request_handler! {
    struct NoctaResourceRequestHandler {
        tab_id: u32,
    }

    impl ResourceRequestHandler {
        // 読み込む前に、広告・追跡の規則で判定する(設計書「広告と追跡」)。
        // cef-rs では、書かないと0(止める)が返るので、通すときは CONTINUE をはっきり返す
        fn on_before_resource_load(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let Some(request) = request else { return ReturnValue::CONTINUE };
            let resource_type = request.resource_type();
            // ページそのもの(いちばん上の文書)は止めない
            if *resource_type.as_ref() == sys::cef_resource_type_t::RT_MAIN_FRAME {
                return ReturnValue::CONTINUE;
            }
            // どのサイトの中の通信かは、Chromium が知っている、いちばん上のページの URL で決める
            let Some(page_url) = browser
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
            else {
                return ReturnValue::CONTINUE;
            };
            let url = CefString::from(&request.url()).to_string();
            let method = CefString::from(&request.method()).to_string();
            match blocker::check(&url, &page_url, blocker::request_type_of(&resource_type), &method) {
                Some(kind) => {
                    blocker::record(self.tab_id, kind, &url);
                    ReturnValue::CANCEL
                }
                None => ReturnValue::CONTINUE,
            }
        }
    }
}
