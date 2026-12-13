//! アプリの状態の正本(設計書「画面と裏側のやり取り」)。
//! 画面(上の帯・左の帯・画面・メニュー)は表示と依頼だけを持ち、裏側が状態を変えるたびに、まとめて1つのJSONで送る(帰り)。
//! タブ・ワークスペースを変える手順は tabs.rs。ここは値の置き場と、画面への送り。

use super::about;
use super::blocker;
use super::bookmarks;
use super::downloads;
use super::history;
use super::passwords;
use super::permissions;
use super::settings;
use super::update;
use super::store::{self, SavedTab, SavedWorkspace, Session};
use super::ui_thread;
use cef::*;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Mutex;

/// ブラウザの役割
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 上の帯(app://ui/top.html)。窓の幅いっぱい。裏側への入口を持つ
    Top,
    /// 左の帯(app://ui/side.html)。裏側への入口を持つ
    Side,
    /// ページの場所に、ページの代わりに出す画面(app://ui/screen.html)。設定・ワークスペース。裏側への入口を持つ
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
    /// ホーム(画面のブラウザに描き、ページ用のブラウザは隠す。P-16)。新しいタブはこれで開く
    Home,
}

/// ページの場所いっぱいに出す、タブに属さない画面
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// ワークスペースを選ぶ・作る・変える画面(完成図のモーダルを、ページの場所に描く)
    Workspaces,
}

impl Screen {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "workspaces" => Some(Self::Workspaces),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Workspaces => "workspaces",
        }
    }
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

    pub fn name(self) -> &'static str {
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
    /// タブの右クリックのメニュー
    TabMenu,
    /// ブックマークの一覧(P-03)
    Bookmarks,
    /// 履歴の一覧(P-04)
    History,
    /// 倍率の部品(上の帯の虫眼鏡から。P-19)
    Zoom,
    /// ダウンロードの一覧(P-12)
    Downloads,
    /// 更新の知らせの部品(左の帯の「更新があります」から。P-21)
    Update,
    /// ページからの許可を尋ねる部品(P-18。permissions.rs)
    Permission,
    /// 止めた広告・追跡の部品(URL欄の盾から。P-08・P-13。blocker.rs)
    Shield,
    /// パスワードを保存するか尋ねる部品(P-11。passwords.rs)
    PasswordSave,
    /// 自動入力するユーザー名を選ぶ部品(P-11。passwords.rs)
    PasswordPick,
}

impl PopoverKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "menu" => Some(Self::Menu),
            "tabMenu" => Some(Self::TabMenu),
            "bookmarks" => Some(Self::Bookmarks),
            "history" => Some(Self::History),
            "zoom" => Some(Self::Zoom),
            "downloads" => Some(Self::Downloads),
            "update" => Some(Self::Update),
            "shield" => Some(Self::Shield),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::TabMenu => "tabMenu",
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
            Self::Zoom => "zoom",
            Self::Downloads => "downloads",
            Self::Update => "update",
            Self::Permission => "permission",
            Self::Shield => "shield",
            Self::PasswordSave => "passwordSave",
            Self::PasswordPick => "passwordPick",
        }
    }
}

/// 開いている部品と、開く位置(窓の中の座標。CSSのpx)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Popover {
    pub kind: PopoverKind,
    pub x: i32,
    pub y: i32,
    /// タブの右クリックのメニューのときの、タブの番号(ほかは0)
    pub tab: u32,
}

/// タブ1つの状態。値は、ページ用のブラウザの通知から裏側が持つ
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: u32,
    pub url: String,
    pub title: String,
    /// ファビコンのURL(無ければ空)
    pub favicon: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub view: TabView,
    /// ホームから始まったタブか。ホームの下のページは空白のページなので、戻るでそこへ着いたらホームを出し直す
    pub home_origin: bool,
    /// ページ用のブラウザを閉じて、URL・タイトル・ファビコンだけを残しているか(眠らせたタブ。P-14)
    pub asleep: bool,
    /// このタブが最後に履歴に記録したURL(同じURLを続けて記録しないため。history.rs)
    pub recorded_url: String,
    /// このタブが最後に記録した履歴の番号(タイトルが届いたら書き換えるため。無ければ0)
    pub history_entry: i64,
    /// このタブで読み込み始めたページ(文書)の数。同じページの中の移動では増えない(history.rs)
    pub documents: u32,
    /// 最後に履歴を記録したときの documents
    pub history_document: u32,
    /// ページの倍率(百分率。tools.rs)
    pub zoom: i32,
}

impl Tab {
    /// 新しいタブ。空白のページ(NEW_TAB_URL)なら、ホームを出す(設定で「空白のページ」を選んでいれば出さない)
    pub fn new(id: u32, url: &str) -> Self {
        let home = url == super::tabs::NEW_TAB_URL && settings::new_tab_is_home();
        Self {
            id,
            url: url.to_string(),
            title: String::new(),
            favicon: String::new(),
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            view: if home { TabView::Home } else { TabView::Web },
            home_origin: home,
            asleep: true,
            recorded_url: String::new(),
            history_entry: 0,
            documents: 0,
            history_document: 0,
            zoom: 100,
        }
    }

    /// 空白のページか(新しいタブのまま)
    pub fn is_blank(&self) -> bool {
        self.url.is_empty() || self.url == super::tabs::NEW_TAB_URL
    }

    fn to_json(&self) -> serde_json::Value {
        let web = self.view == TabView::Web;
        let (view, title) = match self.view {
            TabView::Web => ("web", self.title.as_str()),
            TabView::Settings => ("settings", "設定"),
            TabView::Home => ("home", "ホーム"),
        };
        // 設定・ホームを開いているときの「戻る」は、閉じてページへ戻る(戻る先のページがあるときだけ)
        let back_to_page = match self.view {
            TabView::Web => false,
            TabView::Settings => true,
            TabView::Home => !self.is_blank(),
        };
        json!({
            "id": self.id,
            "url": self.url,
            "title": title,
            "favicon": if web { self.favicon.as_str() } else { "" },
            "loading": self.loading && web,
            "canGoBack": self.can_go_back || back_to_page,
            // ホームから「進む」で、戻る前のページへ行ける
            "canGoForward": self.can_go_forward && (web || self.view == TabView::Home),
            "view": view,
            "asleep": self.asleep,
            "zoom": self.zoom,
            // 止めた広告・追跡の数と、このサイトでは止めないか(URL欄の盾。blocker.rs)
            "blocked": blocker::tab_json(self.id, &self.url),
        })
    }

    fn saved(&self) -> SavedTab {
        SavedTab { url: self.url.clone(), title: self.title.clone(), favicon: self.favicon.clone() }
    }
}

/// ワークスペース1つ(P-14)。タブは番号で持ち、並びはこの順
#[derive(Clone, Debug)]
pub struct Workspace {
    pub id: u32,
    pub name: String,
    pub color: String,
    pub tabs: Vec<u32>,
    /// 表示しているタブ(分割中は、焦点のある側)
    pub active_tab: u32,
    /// 画面分割で並べている2つのタブ(左, 右。P-15)
    pub split: Option<(u32, u32)>,
    /// タブを選んだ順(新しいものが末尾)。閉じたあとに「直前に見ていたタブ」へ移るのに使う
    pub recent: Vec<u32>,
}

/// 閉じたタブ(開き直すため。P-22)
#[derive(Clone, Debug)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub workspace: u32,
    pub index: usize,
}

/// 閉じたタブを覚えておく数(設計書「閉じたタブを開き直す」)
pub const CLOSED_TABS_MAX: usize = 20;

/// ワークスペースの色(作るときに順に使い、ワークスペースの画面で選べる)
pub const WORKSPACE_COLORS: [&str; 8] =
    ["#5ed3a5", "#7aa2f7", "#c49be8", "#f7a26b", "#e27b8f", "#e5c56b", "#6fc6d9", "#9aa5b8"];

/// 値の置き場。tabs.rs が手順として触る
pub struct Model {
    /// すべてのワークスペースのタブ
    pub tabs: Vec<Tab>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace: u32,
    pub screen: Option<Screen>,
    pub closed: VecDeque<ClosedTab>,
    pub next_tab_id: u32,
    pub next_workspace_id: u32,
}

impl Model {
    pub fn tab(&self, id: u32) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == self.active_workspace)
    }

    pub fn workspace_mut(&mut self) -> Option<&mut Workspace> {
        let id = self.active_workspace;
        self.workspaces.iter_mut().find(|w| w.id == id)
    }

    /// タブの入っているワークスペース
    pub fn workspace_of(&self, tab: u32) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.tabs.contains(&tab))
    }

    pub fn active_tab_id(&self) -> Option<u32> {
        self.workspace().map(|w| w.active_tab)
    }

    pub fn alloc_tab_id(&mut self) -> u32 {
        self.next_tab_id += 1;
        self.next_tab_id
    }

    pub fn alloc_workspace_id(&mut self) -> u32 {
        self.next_workspace_id += 1;
        self.next_workspace_id
    }

    /// いまページの場所に出すタブ(分割中は2つ、左から)
    pub fn visible_tabs(&self) -> Vec<u32> {
        let Some(w) = self.workspace() else { return Vec::new() };
        match w.split {
            Some((a, b)) => vec![a, b],
            None => vec![w.active_tab],
        }
    }

    /// ページの代わりに画面のブラウザを出すか(ワークスペースの画面か、いまのタブが設定)
    pub fn shows_screen(&self) -> bool {
        self.screen.is_some()
            || self.active_tab_id().and_then(|id| self.tab(id)).is_some_and(|tab| tab.view != TabView::Web)
    }

    fn session(&self) -> Session {
        let workspaces = self
            .workspaces
            .iter()
            .map(|w| SavedWorkspace {
                name: w.name.clone(),
                color: w.color.clone(),
                tabs: w.tabs.iter().filter_map(|id| self.tab(*id)).map(Tab::saved).collect(),
                active_tab: w.tabs.iter().position(|id| *id == w.active_tab).unwrap_or(0),
            })
            .collect();
        let active_workspace = self.workspaces.iter().position(|w| w.id == self.active_workspace).unwrap_or(0);
        Session { workspaces, active_workspace }
    }
}

struct State {
    /// 画面用のブラウザ(役割と組)
    ui: Vec<(Role, Browser)>,
    /// ページ用のブラウザ(タブの番号と組)
    pages: Vec<(u32, Browser)>,
    model: Model,
    theme: Theme,
    popover: Option<Popover>,
    maximized: bool,
    /// 全画面か(Mac では、上の帯の左の信号機の空きを消すため)
    fullscreen: bool,
    /// 左の帯の幅(CSSのpx)
    side_width: i32,
    /// 窓を閉じる途中か(ブラウザが1つ閉じるたびに、もう一度窓を閉じる)
    closing: bool,
    /// 最後に保存を頼んだワークスペースとタブ(変わったときだけ保存する)
    saved_session: Option<Session>,
}

/// 左の帯の幅の、はじめの値と、変えられる範囲(完成図の --strip-width と同じ)
pub const SIDE_WIDTH: i32 = 252;
pub const SIDE_WIDTH_MIN: i32 = 160;
pub const SIDE_WIDTH_MAX: i32 = 480;

/// 設定の表のキー
const THEME_KEY: &str = "theme";
const SIDE_WIDTH_KEY: &str = "side_width";

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// 状態を触る。中でCEFの関数(通知が返ってくるもの)を呼ばないこと。ロックを持ったまま呼ぶと止まることがある
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().expect("状態をロックできませんでした");
    let state = guard.get_or_insert_with(|| State {
        ui: Vec::new(),
        pages: Vec::new(),
        model: Model {
            tabs: Vec::new(),
            workspaces: Vec::new(),
            active_workspace: 0,
            screen: None,
            closed: VecDeque::new(),
            next_tab_id: 0,
            next_workspace_id: 0,
        },
        theme: Theme::System,
        popover: None,
        maximized: false,
        fullscreen: false,
        side_width: SIDE_WIDTH,
        closing: false,
        saved_session: None,
    });
    f(state)
}

/// タブとワークスペースを触る(tabs.rs の手順から)。CEFの関数は呼ばないこと
pub fn with_model<T>(f: impl FnOnce(&mut Model) -> T) -> T {
    with_state(|state| f(&mut state.model))
}

// ---- 起動したとき --------------------------------------------------------------

/// 保存していた設定(配色・帯の幅)を入れる
pub fn apply_settings(settings: &[(String, String)]) {
    with_state(|state| {
        for (key, value) in settings {
            match key.as_str() {
                THEME_KEY => {
                    if let Some(theme) = Theme::parse(value) {
                        state.theme = theme;
                    }
                }
                SIDE_WIDTH_KEY => {
                    if let Ok(width) = value.parse::<i32>() {
                        state.side_width = width.clamp(SIDE_WIDTH_MIN, SIDE_WIDTH_MAX);
                    }
                }
                _ => {}
            }
        }
    });
}

// ---- タブ ----------------------------------------------------------------

pub fn active_tab() -> Option<Tab> {
    with_model(|m| m.active_tab_id().and_then(|id| m.tab(id)).cloned())
}

/// タブの値を変え、画面に知らせる。変わらなければ知らせない
pub fn update_tab(id: u32, f: impl FnOnce(&mut Tab)) {
    let changed = with_model(|m| {
        let Some(tab) = m.tab_mut(id) else {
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
    store::save_setting(THEME_KEY, theme.name());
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

pub fn set_fullscreen(fullscreen: bool) {
    let changed = with_state(|state| std::mem::replace(&mut state.fullscreen, fullscreen) != fullscreen);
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
        store::save_setting(SIDE_WIDTH_KEY, &width.to_string());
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

/// ページ用のブラウザすべて
pub fn page_browsers() -> Vec<Browser> {
    with_state(|state| state.pages.iter().map(|(_, b)| b.clone()).collect())
}

/// 役割ごとの、画面用のブラウザ
pub fn ui_browser(role: Role) -> Option<Browser> {
    with_state(|state| state.ui.iter().find(|(r, _)| *r == role).map(|(_, b)| b.clone()))
}

/// タブの、ページ用のブラウザ
pub fn tab_browser(tab: u32) -> Option<Browser> {
    with_state(|state| state.pages.iter().find(|(id, _)| *id == tab).map(|(_, b)| b.clone()))
}

/// いま表示しているタブの、ページ用のブラウザ
pub fn page_browser() -> Option<Browser> {
    with_model(|m| m.active_tab_id()).and_then(tab_browser)
}

// ---- 画面へ知らせる(帰り) --------------------------------------------------

/// ワークスペースの画面とメニューに出す、ワークスペースの一覧
fn workspaces_json(m: &Model) -> serde_json::Value {
    m.workspaces
        .iter()
        .map(|w| {
            let titles: Vec<&str> = w
                .tabs
                .iter()
                .filter_map(|id| m.tab(*id))
                .take(3)
                .map(|t| match () {
                    _ if t.view == TabView::Settings => "設定",
                    _ if t.view == TabView::Home => "ホーム",
                    _ if t.is_blank() => "新しいタブ",
                    _ if t.title.is_empty() => t.url.as_str(),
                    _ => t.title.as_str(),
                })
                .collect();
            json!({
                "id": w.id,
                "name": w.name,
                "color": w.color,
                "tabCount": w.tabs.len(),
                "tabTitles": titles,
            })
        })
        .collect()
}

/// 状態をまとめたJSON(画面が受け取る形。ui/src/common/types.ts の AppState)
pub fn state_json() -> String {
    with_state(|state| {
        let m = &state.model;
        let w = m.workspace();
        let tabs: Vec<serde_json::Value> = w
            .map(|w| w.tabs.iter().filter_map(|id| m.tab(*id)).map(Tab::to_json).collect())
            .unwrap_or_default();
        json!({
            "os": if cfg!(target_os = "macos") { "mac" } else { "windows" },
            "maximized": state.maximized,
            "fullscreen": state.fullscreen,
            "theme": state.theme.name(),
            "settings": settings::json(),
            "activeTabId": w.map_or(0, |w| w.active_tab),
            "tabs": tabs,
            "split": w.and_then(|w| w.split).map(|(a, b)| json!([a, b])),
            "workspaces": workspaces_json(m),
            "activeWorkspaceId": m.active_workspace,
            "workspaceColors": WORKSPACE_COLORS,
            "screen": m.screen.map(Screen::name),
            "canReopenTab": !m.closed.is_empty(),
            "popover": state.popover.map(|p| json!({ "kind": p.kind.name(), "tabId": p.tab })),
            "bookmarks": bookmarks::json(),
            // 履歴は長いので、一覧を開いているときだけ送る
            "history": if state.popover.is_some_and(|p| p.kind == PopoverKind::History) {
                history::json()
            } else {
                json!([])
            },
            // 許可を尋ねる部品の中身(尋ねているときだけ)
            "permission": if state.popover.is_some_and(|p| p.kind == PopoverKind::Permission) {
                permissions::json()
            } else {
                serde_json::Value::Null
            },
            // 盾の部品の中身(開いているときだけ。いまのタブについて)
            "shield": match (state.popover, w.and_then(|w| m.tab(w.active_tab))) {
                (Some(p), Some(tab)) if p.kind == PopoverKind::Shield => blocker::shield_json(tab.id, &tab.url),
                _ => serde_json::Value::Null,
            },
            // パスワードを尋ねる部品の中身(尋ねているときだけ)
            "password": if state.popover.is_some_and(|p| matches!(p.kind, PopoverKind::PasswordSave | PopoverKind::PasswordPick)) {
                passwords::prompt_json()
            } else {
                serde_json::Value::Null
            },
            // 設定画面の、パスワードを保存したサイトの一覧(パスワードは入れない)
            "logins": passwords::json(),
            "downloads": downloads::json(),
            "update": update::json(),
            "sideWidth": state.side_width,
            "version": {
                "app": env!("CARGO_PKG_VERSION"),
                "cef": cef_version(),
            },
            // 設定画面の「Nocta について」で開ける、ライセンスのファイル(リリース版にだけある)
            "about": about::json(),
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

/// ワークスペースとタブが変わっていたら、保存を頼む。窓を閉じる途中は頼まない(閉じる前の形を残す)
fn save_session_if_changed() {
    let session = with_state(|state| {
        if state.closing {
            return None;
        }
        let session = state.model.session();
        if state.saved_session.as_ref() == Some(&session) {
            return None;
        }
        state.saved_session = Some(session.clone());
        Some(session)
    });
    if let Some(session) = session {
        store::save_session(session);
    }
}

/// 状態を、すべての画面用のブラウザに送る。ワークスペースとタブが変わっていれば、保存も頼む
pub fn broadcast() {
    save_session_if_changed();
    let json = state_json();
    let browsers: Vec<Browser> = with_state(|state| state.ui.iter().map(|(_, b)| b.clone()).collect());
    let code = format!("window.__noctaState && window.__noctaState({json});");
    for browser in browsers {
        call(Some(browser), code.clone());
    }
}

/// 一度きりの知らせ(ジェスチャーの吹き出し・URL欄へ移るなど)を、上の帯に送る
pub fn notify(event: serde_json::Value) {
    call(ui_browser(Role::Top), format!("window.__noctaEvent && window.__noctaEvent({event});"));
}
