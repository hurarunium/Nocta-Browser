//! アプリの状態の正本(設計書「画面と裏側のやり取り」)。
//! 画面(上の帯・左の帯・画面・メニュー)は表示と依頼だけを持ち、裏側が状態を変えるたびに、まとめて1つのJSONで送る(帰り)。
//! Phase 2 ではタブは1つ。タブ・ワークスペースを増やすのは Phase 3。

use super::ui_thread;
use cef::*;
use serde_json::json;
use std::sync::Mutex;

/// ブラウザの役割
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 上の帯(app://ui/top.html)。窓の幅いっぱい。裏側への入口を持つ
    Top,
    /// 左の帯(app://ui/side.html)。裏側への入口を持つ
    Side,
    /// ページの場所に、ページの代わりに出す画面(app://ui/screen.html)。設定など。裏側への入口を持つ
    Screen,
    /// メニューなどの浮かぶ部品を出す、別の小さな窓の中の画面(app://ui/menu.html)。裏側への入口を持つ
    Menu,
    /// ページ。タブごとに1つ。裏側への入口を持たない
    Page,
}

impl Role {
    /// 裏側への入口(app://)を持つ、画面用のブラウザか
    pub fn is_ui(self) -> bool {
        self != Self::Page
    }
}

/// タブの中に、何を出しているか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabView {
    /// Webのページ(ページ用のブラウザを見せる)
    Web,
    /// 設定(画面のブラウザに描き、ページ用のブラウザは隠す)
    Settings,
}

/// 配色
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// OSの明るさの設定に合わせる(各画面の prefers-color-scheme で決める)
    System,
    Dark,
    Light,
}

impl Theme {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "system" => Some(Self::System),
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

/// メニューの窓に出す部品
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverKind {
    /// ロゴのメニュー
    Menu,
}

impl PopoverKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "menu" => Some(Self::Menu),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Menu => "menu",
        }
    }
}

/// 開いている部品と、開く位置(窓の中の座標。CSSのpx)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Popover {
    pub kind: PopoverKind,
    pub x: i32,
    pub y: i32,
}

/// タブ1つの状態。値は、ページ用のブラウザの通知から裏側が持つ
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub view: TabView,
}

impl Tab {
    fn new(id: u32, url: &str) -> Self {
        Self {
            id,
            url: url.to_string(),
            title: String::new(),
            loading: true,
            can_go_back: false,
            can_go_forward: false,
            view: TabView::Web,
        }
    }

    fn to_json(&self) -> serde_json::Value {
        let settings = self.view == TabView::Settings;
        json!({
            "id": self.id,
            "url": self.url,
            "title": if settings { "設定" } else { self.title.as_str() },
            "loading": self.loading && !settings,
            // 設定を開いているときの「戻る」は、設定を閉じてページへ戻る
            "canGoBack": self.can_go_back || settings,
            "canGoForward": self.can_go_forward && !settings,
            "view": if settings { "settings" } else { "web" },
        })
    }
}

/// 最初のタブの番号
pub const FIRST_TAB: u32 = 1;

struct State {
    /// 画面用のブラウザ(役割と組)
    ui: Vec<(Role, Browser)>,
    /// ページ用のブラウザ(タブの番号と組)
    pages: Vec<(u32, Browser)>,
    tabs: Vec<Tab>,
    active_tab: u32,
    theme: Theme,
    popover: Option<Popover>,
    maximized: bool,
    /// 左の帯の幅(CSSのpx)
    side_width: i32,
    /// 窓を閉じる途中か(ブラウザが1つ閉じるたびに、もう一度窓を閉じる)
    closing: bool,
}

/// 左の帯の幅の、はじめの値と、変えられる範囲(完成図の --strip-width と同じ)
pub const SIDE_WIDTH: i32 = 252;
pub const SIDE_WIDTH_MIN: i32 = 160;
pub const SIDE_WIDTH_MAX: i32 = 480;

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// 状態を触る。中でCEFの関数(通知が返ってくるもの)を呼ばないこと。ロックを持ったまま呼ぶと止まることがある
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().expect("状態をロックできませんでした");
    let state = guard.get_or_insert_with(|| State {
        ui: Vec::new(),
        pages: Vec::new(),
        tabs: Vec::new(),
        active_tab: FIRST_TAB,
        theme: Theme::System,
        popover: None,
        maximized: false,
        side_width: SIDE_WIDTH,
        closing: false,
    });
    f(state)
}

// ---- タブ ----------------------------------------------------------------

/// タブを足す(ページ用のブラウザを作る前に呼ぶ)
pub fn add_tab(id: u32, url: &str) {
    with_state(|state| state.tabs.push(Tab::new(id, url)));
}

pub fn active_tab() -> Option<Tab> {
    with_state(|state| state.tabs.iter().find(|tab| tab.id == state.active_tab).cloned())
}

/// タブの値を変え、画面に知らせる。変わらなければ知らせない
pub fn update_tab(id: u32, f: impl FnOnce(&mut Tab)) {
    let changed = with_state(|state| {
        let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == id) else {
            return false;
        };
        let before = tab.to_json();
        f(tab);
        tab.to_json() != before
    });
    if changed {
        broadcast();
    }
}

// ---- 設定・浮き・窓 --------------------------------------------------------

pub fn set_theme(theme: Theme) {
    with_state(|state| state.theme = theme);
    broadcast();
}

pub fn popover() -> Option<Popover> {
    with_state(|state| state.popover)
}

pub fn set_popover(popover: Option<Popover>) {
    with_state(|state| state.popover = popover);
    broadcast();
}

pub fn set_maximized(maximized: bool) {
    let changed = with_state(|state| std::mem::replace(&mut state.maximized, maximized) != maximized);
    if changed {
        broadcast();
    }
}

pub fn side_width() -> i32 {
    with_state(|state| state.side_width)
}

/// 左の帯の幅を変える(範囲に収める)。変わったら true
pub fn set_side_width(width: i32) -> bool {
    let width = width.clamp(SIDE_WIDTH_MIN, SIDE_WIDTH_MAX);
    let changed = with_state(|state| std::mem::replace(&mut state.side_width, width) != width);
    if changed {
        broadcast();
    }
    changed
}

pub fn set_closing() {
    with_state(|state| state.closing = true);
}

pub fn is_closing() -> bool {
    with_state(|state| state.closing)
}

// ---- ブラウザ --------------------------------------------------------------

/// ブラウザができたとき、役割ごとに覚える
pub fn add_browser(role: Role, tab_id: u32, browser: Browser) {
    with_state(|state| match role {
        Role::Page => state.pages.push((tab_id, browser)),
        _ => state.ui.push((role, browser)),
    });
}

/// ブラウザが閉じたとき、忘れる。残りのブラウザの数を返す
pub fn remove_browser(browser: &Browser) -> usize {
    let id = browser.identifier();
    with_state(|state| {
        state.ui.retain(|(_, b)| b.identifier() != id);
        state.pages.retain(|(_, b)| b.identifier() != id);
        state.ui.len() + state.pages.len()
    })
}

/// 開いているブラウザすべて
pub fn all_browsers() -> Vec<Browser> {
    with_state(|state| {
        state.ui.iter().map(|(_, b)| b).chain(state.pages.iter().map(|(_, b)| b)).cloned().collect()
    })
}

/// 役割ごとの、画面用のブラウザ
pub fn ui_browser(role: Role) -> Option<Browser> {
    with_state(|state| state.ui.iter().find(|(r, _)| *r == role).map(|(_, b)| b.clone()))
}

/// いま表示しているタブの、ページ用のブラウザ
pub fn page_browser() -> Option<Browser> {
    with_state(|state| {
        state.pages.iter().find(|(id, _)| *id == state.active_tab).map(|(_, b)| b.clone())
    })
}

// ---- 画面へ知らせる(帰り) --------------------------------------------------

/// 状態をまとめたJSON(画面が受け取る形。ui/src/common/types.ts の AppState)
pub fn state_json() -> String {
    with_state(|state| {
        json!({
            "os": if cfg!(target_os = "macos") { "mac" } else { "windows" },
            "maximized": state.maximized,
            "theme": state.theme.name(),
            "activeTabId": state.active_tab,
            "tabs": state.tabs.iter().map(Tab::to_json).collect::<Vec<_>>(),
            "popover": state.popover.map(|p| json!({ "kind": p.kind.name() })),
            "sideWidth": state.side_width,
            "version": {
                "app": env!("CARGO_PKG_VERSION"),
                "cef": cef_version(),
            },
        })
        .to_string()
    })
}

/// CEFの版(158.0.6 のような、先頭の数字だけ)
fn cef_version() -> String {
    let full = String::from_utf8_lossy(sys::CEF_VERSION);
    full.trim_end_matches('\0').split('+').next().unwrap_or_default().to_string()
}

/// 画面のスクリプトを呼ぶ。UIのスレッドで動かす
fn call(browser: Option<Browser>, code: String) {
    let Some(browser) = browser else { return };
    ui_thread::run(move || {
        if let Some(frame) = browser.main_frame() {
            frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
        }
    });
}

/// 状態を、すべての画面用のブラウザに送る
pub fn broadcast() {
    let json = state_json();
    let browsers: Vec<Browser> = with_state(|state| state.ui.iter().map(|(_, b)| b.clone()).collect());
    let code = format!("window.__noctaState && window.__noctaState({json});");
    for browser in browsers {
        call(Some(browser), code.clone());
    }
}

/// 一度きりの知らせ(ジェスチャーの吹き出しなど)を、上の帯に送る
pub fn notify(event: serde_json::Value) {
    call(ui_browser(Role::Top), format!("window.__noctaEvent && window.__noctaEvent({event});"));
}
