//! ページの道具: 拡大・縮小(P-19)と開発者ツール(P-20)。どれもUIのスレッドで呼ぶ。
//!
//! - 倍率は、タブの zoom(百分率)に入れて画面へ送る。Chromium の倍率は、1.2 の累乗(zoom_level が 1 で 120%)
//! - Chromium は、倍率をサイト(ホスト)ごとに覚える。同じサイトのほかのタブも変わるので、読み込みが終わるたびに読み直す

use super::state;
use super::window;
use cef::*;
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomKind {
    In,
    Out,
    Reset,
}

impl ZoomKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "in" => Some(Self::In),
            "out" => Some(Self::Out),
            "reset" => Some(Self::Reset),
            _ => None,
        }
    }
}

/// 倍率(zoom_level)を百分率にする
fn percent_of(level: f64) -> i32 {
    (100.0 * 1.2_f64.powf(level)).round() as i32
}

/// タブの倍率を、ページ用のブラウザから読み直す
pub fn refresh_zoom(tab: u32) {
    let Some(host) = state::tab_browser(tab).and_then(|browser| browser.host()) else { return };
    let zoom = percent_of(host.zoom_level());
    state::update_tab(tab, |t| t.zoom = zoom);
}

/// いまのタブのページを、拡大・縮小する。bubble なら、上の帯の吹き出しに倍率を出す(キーで変えたとき)
pub fn zoom_page(kind: ZoomKind, bubble: bool) {
    let Some(tab) = state::active_tab() else { return };
    if tab.view != state::TabView::Web {
        return;
    }
    let Some(host) = state::tab_browser(tab.id).and_then(|browser| browser.host()) else { return };
    let command = match kind {
        ZoomKind::In => ZoomCommand::IN,
        ZoomKind::Out => ZoomCommand::OUT,
        ZoomKind::Reset => ZoomCommand::RESET,
    };
    if host.can_zoom(command) != 0 {
        host.zoom(command);
    }
    // 倍率は、変えたすぐあとには読めないことがあるので、UIのスレッドの次の番で読む
    super::ui_thread::post(move || {
        refresh_zoom(tab.id);
        if bubble && let Some(tab) = state::active_tab() {
            state::notify(json!({ "kind": "gesture", "text": format!("拡大・縮小 {}%", tab.zoom) }));
        }
    });
}

/// 開発者ツールを開く・閉じる。押されたほうのブラウザに開く
/// (殻・浮きに開けるのは、画面の開発のため。普段使いの版で閉じるかは、あとで決める)
pub fn toggle_dev_tools(browser: &Browser) {
    let Some(host) = browser.host() else { return };
    if host.has_dev_tools() != 0 {
        host.close_dev_tools();
        return;
    }
    show_dev_tools(&host, None);
}

/// いまのタブのページに、開発者ツールを開く(メニューから)。開いていれば閉じる
pub fn toggle_page_dev_tools() {
    if let Some(browser) = state::page_browser().filter(|_| state::active_tab().is_some_and(|t| t.view == state::TabView::Web)) {
        toggle_dev_tools(&browser);
    }
    window::focus_content();
}

/// ページの右クリックのメニューの「検証」: その場所の要素を、開発者ツールで開く
pub fn inspect_at(browser: &Browser, x: i32, y: i32) {
    let Some(host) = browser.host() else { return };
    show_dev_tools(&host, Some(Point { x, y }));
}

fn show_dev_tools(host: &BrowserHost, at: Option<Point>) {
    // 開発者ツールのブラウザには、出来事を受け取らない別のクライアントを渡す。
    // ページ用のクライアントを渡すと、開発者ツールを閉じたときに「ページが閉じた」と数えてしまうため
    let mut client = DevToolsClient::new();
    host.show_dev_tools(
        Some(&WindowInfo::default()),
        Some(&mut client),
        Some(&BrowserSettings::default()),
        at.as_ref(),
    );
}

// 開発者ツールのブラウザ用。何も受け取らない
wrap_client! {
    struct DevToolsClient;

    impl Client {}
}
