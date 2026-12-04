//! 画面用のブラウザと、ページ用のブラウザの、いまの状態

use cef::*;
use std::sync::Mutex;

/// ブラウザの役割
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 左の帯(app://ui/)。裏側への入口を持つ
    Ui,
    /// 右のページ。裏側への入口を持たない
    Page,
}

#[derive(Default)]
struct State {
    ui: Option<Browser>,
    page: Option<Browser>,
    page_title: String,
    page_url: String,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().expect("状態をロックできませんでした");
    f(guard.get_or_insert_with(State::default))
}

pub fn set_browser(role: Role, browser: Option<Browser>) {
    with_state(|state| match role {
        Role::Ui => state.ui = browser,
        Role::Page => state.page = browser,
    });
}

/// 2つのブラウザが、どちらも閉じたか
pub fn all_closed() -> bool {
    with_state(|state| state.ui.is_none() && state.page.is_none())
}

/// 開いているブラウザすべてに、閉じるよう頼む(Macの「終了」から呼ぶ)。
/// 2つとも閉じると、`client.rs` の on_before_close がメッセージループを抜ける
#[allow(dead_code)] // Windowsでは使わない
pub fn close_all_browsers() {
    let browsers = with_state(|state| [state.ui.clone(), state.page.clone()]);
    for browser in browsers.into_iter().flatten() {
        if let Some(host) = browser.host() {
            host.close_browser(0);
        }
    }
}

pub fn page_browser() -> Option<Browser> {
    with_state(|state| state.page.clone())
}

/// ページの状態を、JSONにする
pub fn page_state_json() -> String {
    with_state(|state| {
        serde_json::json!({ "title": state.page_title, "url": state.page_url }).to_string()
    })
}

/// ページのタイトルかURLが変わったとき、覚えて、画面に知らせる(帰り)
pub fn update_page(title: Option<String>, url: Option<String>) {
    let ui = with_state(|state| {
        if let Some(title) = title {
            state.page_title = title;
        }
        if let Some(url) = url {
            state.page_url = url;
        }
        state.ui.clone()
    });

    let Some(frame) = ui.and_then(|ui| ui.main_frame()) else {
        return;
    };
    let code = format!(
        "window.__browserEvent && window.__browserEvent({});",
        page_state_json()
    );
    frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
}
