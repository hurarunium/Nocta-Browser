//! アプリの状態の正本(設計書「画面と裏側のやり取り」)。
//! 画面(殻・浮き)は表示と依頼だけを持ち、裏側が状態を変えるたびに、まとめて1つのJSONで送る(帰り)。
//! Phase 2 ではタブは1つ。タブ・ワークスペースを増やすのは Phase 3。

use super::ui_thread;
use cef::*;
use serde_json::json;
use std::sync::Mutex;

/// ブラウザの役割
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 窓いっぱいの画面(app://ui/index.html)。上の帯・左の帯・設定を描く。裏側への入口を持つ
    Shell,
    /// 開いた部品(メニューなど)の四角だけに重ねる画面(app://ui/overlay.html)。裏側への入口を持つ
    Overlay,
    /// ページ。タブごとに1つ。裏側への入口を持たない
    Page,
}

/// タブの中に、何を出しているか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabView {
    /// Webのページ(ページ用のブラウザを見せる)
    Web,
    /// 設定(殻の中に描き、ページ用のブラウザは隠す)
    Settings,
}

/// 配色
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// OSの明るさの設定に合わせる(殻・浮きの prefers-color-scheme で決める)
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

/// 浮きに出す部品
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

/// 開いている部品と、開く位置(窓の中の座標。殻のCSSのpx)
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
    shell: Option<Browser>,
    overlay: Option<Browser>,
    /// ページ用のブラウザ(タブの番号と組)
    pages: Vec<(u32, Browser)>,
    tabs: Vec<Tab>,
    active_tab: u32,
    theme: Theme,
    popover: Option<Popover>,
    maximized: bool,
    /// 窓を閉じる途中か(重ねたブラウザが閉じ終わったら、もう一度窓を閉じる)
    closing: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// 状態を触る。中でCEFの関数(通知が返ってくるもの)を呼ばないこと。ロックを持ったまま呼ぶと止まることがある
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().expect("状態をロックできませんでした");
    let state = guard.get_or_insert_with(|| State {
        shell: None,
        overlay: None,
        pages: Vec::new(),
        tabs: Vec::new(),
        active_tab: FIRST_TAB,
        theme: Theme::System,
        popover: None,
        maximized: false,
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
        Role::Shell => state.shell = Some(browser),
        Role::Overlay => state.overlay = Some(browser),
        Role::Page => state.pages.push((tab_id, browser)),
    });
}

/// ブラウザが閉じたとき、忘れる。残りのブラウザの数を返す
pub fn remove_browser(browser: &Browser) -> usize {
    let id = browser.identifier();
    with_state(|state| {
        let same = |b: &Option<Browser>| b.as_ref().is_some_and(|b| b.identifier() == id);
        if same(&state.shell) {
            state.shell = None;
        }
        if same(&state.overlay) {
            state.overlay = None;
        }
        state.pages.retain(|(_, b)| b.identifier() != id);
        state.shell.iter().count() + state.overlay.iter().count() + state.pages.len()
    })
}

/// 開いているブラウザすべて
pub fn all_browsers() -> Vec<Browser> {
    with_state(|state| {
        state
            .shell
            .iter()
            .chain(state.overlay.iter())
            .chain(state.pages.iter().map(|(_, b)| b))
            .cloned()
            .collect()
    })
}

pub fn overlay_browser() -> Option<Browser> {
    with_state(|state| state.overlay.clone())
}

/// いま表示しているタブの、ページ用のブラウザ
pub fn page_browser() -> Option<Browser> {
    with_state(|state| {
        state.pages.iter().find(|(id, _)| *id == state.active_tab).map(|(_, b)| b.clone())
    })
}

// ---- 画面へ知らせる(帰り) --------------------------------------------------

/// 状態をまとめたJSON(殻と浮きが受け取る形。ui/src/common/types.ts の AppState)
pub fn state_json() -> String {
    with_state(|state| {
        json!({
            "os": if cfg!(target_os = "macos") { "mac" } else { "windows" },
            "maximized": state.maximized,
            "theme": state.theme.name(),
            "activeTabId": state.active_tab,
            "tabs": state.tabs.iter().map(Tab::to_json).collect::<Vec<_>>(),
            "popover": state.popover.map(|p| json!({ "kind": p.kind.name() })),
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

/// 状態を、殻と浮きの両方に送る
pub fn broadcast() {
    let json = state_json();
    let (shell, overlay) = with_state(|state| (state.shell.clone(), state.overlay.clone()));
    let code = format!("window.__noctaState && window.__noctaState({json});");
    call(shell, code.clone());
    call(overlay, code);
}

/// 一度きりの知らせ(ジェスチャーの吹き出しなど)を、殻に送る
pub fn notify(event: serde_json::Value) {
    let shell = with_state(|state| state.shell.clone());
    call(shell, format!("window.__noctaEvent && window.__noctaEvent({event});"));
}
