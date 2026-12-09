//! 移動と検索(P-01・P-05)。URL欄の入力を、開くURLに変え、いまのタブで開く。
//! 戻る・進む・再読み込みも、ここから。UIのスレッドで呼ぶ。

use super::state::{self, TabView};
use super::window;
use cef::*;

/// 検索に使うサイト(企画書: 検索は Google)
const SEARCH_URL: &str = "https://www.google.com/search?q=";

/// URL欄の入力を、開くURLに変える。URLの形なら開き、それ以外は検索する(旧設計書「移動と検索」と同じ)
pub fn url_from_input(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    // 空白を含むものは、いつも検索
    if text.chars().any(char::is_whitespace) {
        return Some(search_url(text));
    }
    // 方式つき(https://…)。ページで開いてよい方式だけを通す。ほか(app:// など)は検索にする
    if let Some((scheme, _)) = text.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        return Some(if matches!(scheme.as_str(), "http" | "https" | "file") {
            text.to_string()
        } else {
            search_url(text)
        });
    }
    if text.eq_ignore_ascii_case("about:blank") {
        return Some("about:blank".to_string());
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, port)| {
        if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) { name } else { host }
    });
    // 手元のサーバー(localhost、IPv4)は http で開く
    if name.eq_ignore_ascii_case("localhost") || is_ipv4(name) {
        return Some(format!("http://{text}"));
    }
    // 「名前.トップレベルドメイン」の形なら https で開く
    if let Some((label, tld)) = name.rsplit_once('.')
        && !label.is_empty()
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.')
    {
        return Some(format!("https://{text}"));
    }
    Some(search_url(text))
}

fn is_ipv4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
}

fn search_url(query: &str) -> String {
    let mut url = String::from(SEARCH_URL);
    for byte in query.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => url.push(byte as char),
            b' ' => url.push('+'),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// いまのタブの、ページ用のブラウザ
fn page() -> Option<Browser> {
    state::with_model(|m| m.active_tab_id()).and_then(window::tab_browser)
}

/// いまのタブで、URL欄の入力を開く。ワークスペースの画面・設定を出していたら、ページへ戻す
pub fn navigate(input: &str) {
    let (Some(url), Some(tab)) = (url_from_input(input), state::active_tab()) else {
        return;
    };
    state::with_model(|m| m.screen = None);
    state::update_tab(tab.id, |tab| tab.view = TabView::Web);
    window::sync_pages();
    state::broadcast();
    let Some(page) = page() else { return };
    if let Some(frame) = page.main_frame() {
        frame.load_url(Some(&CefString::from(url.as_str())));
    }
    // 開いたら、キーの入力をページへ移す(Chrome と同じ)
    if let Some(host) = page.host() {
        host.set_focus(1);
    }
}

pub fn go_back() {
    let Some(tab) = state::active_tab() else { return };
    // 設定・ホームを開いているときの「戻る」は、閉じてページへ戻る(ホームは、戻る先のページがあるときだけ)
    if tab.view == TabView::Settings || (tab.view == TabView::Home && !tab.is_blank()) {
        set_view(TabView::Web);
        return;
    }
    if tab.view != TabView::Web {
        return;
    }
    if let Some(page) = page() {
        page.go_back();
    }
}

pub fn go_forward() {
    let Some(tab) = state::active_tab() else { return };
    // 戻ってホームを出しているときの「進む」は、ページに切り替えてから進む
    if tab.view == TabView::Home && tab.can_go_forward {
        set_view(TabView::Web);
    } else if tab.view != TabView::Web {
        return;
    }
    if let Some(page) = page() {
        page.go_forward();
    }
}

pub fn reload() {
    if state::active_tab().is_some_and(|tab| tab.view == TabView::Web)
        && let Some(page) = page()
    {
        page.reload();
    }
}

/// いまのタブに出すもの(ページ・設定・ホーム)を変える。ワークスペースの画面は閉じる
pub fn set_view(view: TabView) {
    let Some(tab) = state::active_tab() else { return };
    state::with_model(|m| m.screen = None);
    state::update_tab(tab.id, |tab| tab.view = view);
    window::sync_pages();
    state::broadcast();
    // 出したもの(ページ・設定・ホーム)に、キーの入力を移す
    window::focus_content();
}
