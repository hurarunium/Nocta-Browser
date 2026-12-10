//! 窓の組み立て(設計書「窓の組み立て」「浮かぶ部品」「窓の枠」。P-07)。試作の関門3(proto2)の形。
//!
//! 重ねない(add_overlay_view を使わない)。Macでは、重ねたビューが1つでもあると入力が正しく届かないため(12/07)。
//!
//! ```text
//! 窓(縦の箱)
//! ├ 上の帯(Role::Top。高さ40、伸びない)
//! └ 本体(横の箱、伸びる)
//!    ├ 左の帯(Role::Side。幅は帯の幅、伸びない)
//!    └ ページの場所(横の箱、伸びる)
//!       ├ ページ(Role::Page。タブごとに1つ。表示するタブ(分割中は2つ)だけを見せ、ほかは隠す)
//!       └ 画面(Role::Screen。設定・ワークスペース。ふだんは隠す)
//! メニューの窓(親の窓の子の、枠なしの小さな別の窓。中は Role::Menu)
//! ```
//!
//! 窓・ビューは、UIのスレッドだけで触る。

use super::client::BrowserClient;
use super::quit;
use super::scheme::{self, UiSchemeHandlerFactory};
use super::state::{self, Popover, PopoverKind, Role};
use cef::*;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// 窓と各ブラウザの、CEFの形。
/// 1つの窓に複数のブラウザを置くので「最小の形(Alloy)」に固定する。
/// Chromeの形は、CEF 158で次の理由で使えないと確かめた(2026-12-04、Phase 0):
/// - Chromeの形のブラウザを2つ置けない(Cannot add multiple Chrome style BrowserViews)
/// - Alloyの窓には、Chromeの形のブラウザを置けない(Cannot add Chrome style BrowserView to Alloy style Window)
const STYLE: RuntimeStyle = RuntimeStyle::ALLOY;

const TOP_URL: &str = "app://ui/top.html";
const SIDE_URL: &str = "app://ui/side.html";
const SCREEN_URL: &str = "app://ui/screen.html";
const MENU_URL: &str = "app://ui/menu.html";

/// 上の帯の高さ(CSSの --titlebar-height と同じ)
pub const TOP_HEIGHT: i32 = 40;

/// 画面用のブラウザの、描く前の地の色(暗い配色の帯の色。ui の CSS の --strip)。白く光らないようにする
const UI_BACKGROUND: u32 = 0xFF0A101B;

/// 分割で並べた2つのページの間の幅と、そこに見える地の色(ui の CSS の --line)
const SPLIT_GAP: i32 = 2;
const SPLIT_GAP_COLOR: u32 = 0xFF1C2638;

/// メニューを開く位置を、窓の端からこれだけ離す
const POPOVER_MARGIN: i32 = 8;

/// メニューが閉じた直後に、同じ部品を開く依頼が来たら、開き直さない。
/// ロゴをもう一度押して閉じようとしたとき、メニューの焦点が外れて先に閉じるため
const REOPEN_GUARD: Duration = Duration::from_millis(300);

// 窓とタスクバーのアイコン。絵は tools/icon で、ui/src/assets/nocta.svg から作る(cargo run -p icon)
const ICON_16: &[u8] = include_bytes!("../../resources/icon/nocta-16.png");
const ICON_32: &[u8] = include_bytes!("../../resources/icon/nocta-32.png");
const ICON_64: &[u8] = include_bytes!("../../resources/icon/nocta-64.png");

/// UIのスレッドだけで触るもの
#[derive(Default)]
struct Ui {
    window: Option<Window>,
    side_view: Option<BrowserView>,
    /// ページの場所(ページと画面を並べる箱)
    pages_panel: Option<Panel>,
    /// ページ用のブラウザのビュー(タブの番号と組)。眠っていないタブの分だけある
    page_views: Vec<(u32, BrowserView)>,
    /// 閉じている途中のページのビュー(ブラウザの番号と組)。閉じる用意ができる(do_close)まで、ページの場所に隠して持っておく
    closing_views: Vec<(i32, BrowserView)>,
    screen_view: Option<BrowserView>,
    menu_window: Option<Window>,
    /// メニューの窓が閉じた時刻と、閉じた部品
    popover_closed: Option<(PopoverKind, Instant)>,
    /// 画面用のブラウザの通信の文脈(app:// を登録したもの)
    ui_context: Option<RequestContext>,
}

thread_local! {
    static UI: RefCell<Ui> = RefCell::new(Ui::default());
}

fn window() -> Option<Window> {
    UI.with_borrow(|ui| ui.window.clone())
}

// ---- 窓を作る ----------------------------------------------------------------

/// 窓を作る(on_context_initialized から呼ぶ)
pub fn create() {
    // 画面用のブラウザの通信の文脈: 専用に作り(保存しない)、そこにだけ app:// を登録する。
    // ページ用のブラウザは既定の文脈を使うので、ページからは app:// に届かない
    let ui_context = request_context_create_context(Some(&RequestContextSettings::default()), None)
        .expect("画面用の通信の文脈を作れませんでした");
    let mut factory = UiSchemeHandlerFactory::new();
    ui_context.register_scheme_handler_factory(
        Some(&CefString::from(scheme::SCHEME)),
        Some(&CefString::from(scheme::UI_HOST)),
        Some(&mut factory),
    );
    UI.with_borrow_mut(|ui| ui.ui_context = Some(ui_context));

    let mut delegate = NoctaWindowDelegate::new();
    window_create_top_level(Some(&mut delegate));
}

/// ブラウザのビューを作る。画面用のブラウザは、app:// を登録した文脈を使う
fn create_view(role: Role, tab_id: u32, url: &str) -> Option<BrowserView> {
    let mut settings = BrowserSettings::default();
    let mut context = None;
    if role.is_ui() {
        settings.background_color = UI_BACKGROUND;
        context = UI.with_borrow(|ui| ui.ui_context.clone());
    }
    let mut client = BrowserClient::new(role, tab_id);
    let mut delegate = NoctaViewDelegate::new(role);
    browser_view_create(
        Some(&mut client),
        Some(&CefString::from(url)),
        Some(&settings),
        None,
        context.as_mut(),
        Some(&mut delegate),
    )
}

/// 横か縦の箱の決まり。交わる向きは、いっぱいに伸ばす
fn box_settings(horizontal: bool) -> BoxLayoutSettings {
    BoxLayoutSettings {
        horizontal: horizontal as i32,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }
}

/// 箱に子のビューを足し、伸び方を決める(0: 伸びない、1: 残りを分ける)
fn add_to_box(parent: &impl ViewParent, layout: &BoxLayout, view: &mut View, flex: i32) {
    parent.add_child(view);
    layout.set_flex_for_view(Some(view), flex);
}

/// 子のビューを持てるもの(窓と Panel)
trait ViewParent {
    fn add_child(&self, view: &mut View);
}

impl ViewParent for Window {
    fn add_child(&self, view: &mut View) {
        self.add_child_view(Some(view));
    }
}

impl ViewParent for Panel {
    fn add_child(&self, view: &mut View) {
        self.add_child_view(Some(view));
    }
}

/// 窓の中身を並べる(上の図)
fn build(window: &Window) {
    // 窓: 縦の箱 [上の帯 / 本体]
    let Some(column) = window.set_to_box_layout(Some(&box_settings(false))) else { return };
    if let Some(top) = create_view(Role::Top, 0, TOP_URL) {
        add_to_box(window, &column, &mut View::from(&top), 0);
    }
    let Some(body) = panel_create(None) else { return };
    add_to_box(window, &column, &mut View::from(&body), 1);

    // 本体: 横の箱 [左の帯 / ページの場所]
    let Some(row) = body.set_to_box_layout(Some(&box_settings(true))) else { return };
    let side_view = create_view(Role::Side, 0, SIDE_URL);
    if let Some(side) = side_view.as_ref() {
        add_to_box(&body, &row, &mut View::from(side), 0);
    }
    let Some(pages_panel) = panel_create(None) else { return };
    add_to_box(&body, &row, &mut View::from(&pages_panel), 1);

    // ページの場所: 横の箱 [画面 / ページ…]。画面は、ページの代わりに出すときだけ見せる。
    // ページ用のブラウザは、組み立てたあと sync_pages で、眠っていないタブの分だけ作る
    let pages_settings = BoxLayoutSettings { between_child_spacing: SPLIT_GAP, ..box_settings(true) };
    let Some(pages_row) = pages_panel.set_to_box_layout(Some(&pages_settings)) else { return };
    View::from(&pages_panel).set_background_color(SPLIT_GAP_COLOR);
    let screen_view = create_view(Role::Screen, 0, SCREEN_URL);
    if let Some(screen) = screen_view.as_ref() {
        let mut view = View::from(screen);
        add_to_box(&pages_panel, &pages_row, &mut view, 1);
        view.set_visible(0);
    }

    UI.with_borrow_mut(|ui| {
        ui.window = Some(window.clone());
        ui.side_view = side_view;
        ui.pages_panel = Some(pages_panel);
        ui.screen_view = screen_view;
    });
    sync_pages();

    // メニューの窓(はじめは隠しておく。部品を開くときに見せる)
    let menu_view = create_view(Role::Menu, 0, MENU_URL);
    let mut delegate = MenuWindowDelegate::new(RefCell::new(menu_view), window.clone());
    let menu_window = window_create_top_level(Some(&mut delegate));
    UI.with_borrow_mut(|ui| ui.menu_window = menu_window);
}

/// PNG を、画面の倍率ごとに1枚ずつ持つ画像にする(倍率, PNG)
fn icon_image(pngs: &[(f32, &[u8])]) -> Option<Image> {
    let image = image_create()?;
    for &(scale, png) in pngs {
        image.add_png(scale, Some(png));
    }
    Some(image)
}

/// 窓のアイコンを付ける。
/// タイトルバーの小さいアイコンと、タスクバー・Alt+Tab の大きいアイコン。
/// Mac は .app のアイコン(余白つき)を Dock に使うので、大きいほうは渡さない
fn set_window_icons(window: &Window) {
    if let Some(mut icon) = icon_image(&[(1.0, ICON_16), (2.0, ICON_32)]) {
        window.set_window_icon(Some(&mut icon));
    }
    if !cfg!(target_os = "macos")
        && let Some(mut icon) = icon_image(&[(1.0, ICON_32), (2.0, ICON_64)])
    {
        window.set_window_app_icon(Some(&mut icon));
    }
}

// ---- 画面からの依頼で動かす(UIのスレッド) ----------------------------------

/// 状態に合わせて、ページ用のブラウザを作り・閉じ・見せる・隠す(tabs.rs が値を変えたあとに呼ぶ)。
/// - いまのワークスペースの、眠っていないタブには、ブラウザを作る
/// - それ以外のタブのブラウザは閉じる
/// - 表示するタブ(分割中は2つ)だけを、左から順に見せる。画面(設定・ワークスペース)を出すときは、ページはすべて隠す
pub fn sync_pages() {
    let (wanted, visible, show_screen) = state::with_model(|m| {
        let wanted: Vec<(u32, String)> = m
            .workspace()
            .map(|w| {
                w.tabs
                    .iter()
                    .filter_map(|id| m.tab(*id))
                    .filter(|tab| !tab.asleep)
                    .map(|tab| (tab.id, tab.url.clone()))
                    .collect()
            })
            .unwrap_or_default();
        (wanted, m.visible_tabs(), m.shows_screen())
    });

    // 要らなくなったブラウザを閉じる
    let stale: Vec<u32> = UI.with_borrow(|ui| {
        ui.page_views.iter().map(|(id, _)| *id).filter(|id| !wanted.iter().any(|(w, _)| w == id)).collect()
    });
    for id in stale {
        close_page(id);
    }

    // 足りないブラウザを作る(作るときは UI を借りるので、借りたまま作らない)
    let missing: Vec<(u32, String)> = UI.with_borrow(|ui| {
        wanted.iter().filter(|(id, _)| !ui.page_views.iter().any(|(v, _)| v == id)).cloned().collect()
    });
    for (id, url) in missing {
        let Some(view) = create_view(Role::Page, id, &url) else { continue };
        let Some(panel) = UI.with_borrow(|ui| ui.pages_panel.clone()) else { return };
        let mut child = View::from(&view);
        // 作ったばかりのブラウザは、見せるまで隠しておく
        child.set_visible(0);
        panel.add_child_view(Some(&mut child));
        if let Some(layout) = panel.get_layout().and_then(|l| l.as_box_layout()) {
            layout.set_flex_for_view(Some(&mut child), 1);
        }
        UI.with_borrow_mut(|ui| ui.page_views.push((id, view)));
    }

    // 見せる・隠す。見せるページは、左から順に並べる
    UI.with_borrow(|ui| {
        let Some(panel) = ui.pages_panel.as_ref() else { return };
        for (id, view) in &ui.page_views {
            let show = !show_screen && visible.contains(id);
            View::from(view).set_visible(show as i32);
        }
        for (index, id) in visible.iter().enumerate() {
            if let Some((_, view)) = ui.page_views.iter().find(|(v, _)| v == id) {
                panel.reorder_child_view(Some(&mut View::from(view)), index as i32);
            }
        }
        if let Some(screen) = ui.screen_view.as_ref() {
            View::from(screen).set_visible(show_screen as i32);
        }
        panel.layout();
    });
}

/// 「閉じてよい」と答えたページ(tabs.rs の close)を、ページの場所から外す。外すと、CEF がブラウザを閉じ終える。
/// close_browser を頼み直さないのは、もう一度尋ねさせないため
pub fn remove_page(tab: u32) {
    let view = UI.with_borrow_mut(|ui| {
        let at = ui.page_views.iter().position(|(id, _)| *id == tab)?;
        Some(ui.page_views.remove(at).1)
    });
    if let Some(view) = view {
        View::from(&view).set_visible(0);
        remove_from_pages(&view);
    }
}

/// タブのページ用のブラウザを閉じる(眠らせた・ワークスペースを消したとき)。
/// ビューは隠して持っておき、閉じ終わったら(page_closed)ページの場所から外す
pub fn close_page(tab: u32) {
    // 終了を尋ねている途中なら、取り消したあとの操作なので、終了をやめる(閉じたことを「よい」の答えにしない)
    quit::cancel();
    let view = UI.with_borrow_mut(|ui| {
        let at = ui.page_views.iter().position(|(id, _)| *id == tab)?;
        Some(ui.page_views.remove(at).1)
    });
    let browser = state::tab_browser(tab).or_else(|| view.as_ref().and_then(|view| view.browser()));
    if let Some(view) = view {
        View::from(&view).set_visible(0);
        match browser.as_ref() {
            Some(browser) => UI.with_borrow_mut(|ui| ui.closing_views.push((browser.identifier(), view))),
            // まだブラウザができていないビューは、そのまま外す
            None => remove_from_pages(&view),
        }
    }
    if let Some(host) = browser.and_then(|b| b.host()) {
        host.close_browser(1);
    }
}

/// ページ用のブラウザを閉じる用意ができたとき(client.rs の do_close から)と、閉じ終わったとき(on_before_close から)。
/// 隠して持っていたビューを外す。外すと、CEF がブラウザを閉じ終える。
/// 返すのは、タブを閉じている途中のページだったか
pub fn page_closed(browser: &Browser) -> bool {
    let id = browser.identifier();
    let view = UI.with_borrow_mut(|ui| {
        let at = ui.closing_views.iter().position(|(b, _)| *b == id)?;
        Some(ui.closing_views.remove(at).1)
    });
    let Some(view) = view else { return false };
    // 通知の中で外さず、あとで外す
    crate::shared::ui_thread::post(move || remove_from_pages(&view));
    true
}

fn remove_from_pages(view: &BrowserView) {
    if let Some(panel) = UI.with_borrow(|ui| ui.pages_panel.clone()) {
        panel.remove_child_view(Some(&mut View::from(view)));
        panel.layout();
    }
}

/// タブのページ用のブラウザ。できたばかりで、まだ覚えていないときは、ビューから取る
pub fn tab_browser(tab: u32) -> Option<Browser> {
    state::tab_browser(tab).or_else(|| {
        UI.with_borrow(|ui| ui.page_views.iter().find(|(id, _)| *id == tab).and_then(|(_, view)| view.browser()))
    })
}

/// ページの場所に出しているもの(ページか画面)に、キーの入力を移す
pub fn focus_content() {
    let (screen, active) = state::with_model(|m| (m.shows_screen(), m.active_tab_id()));
    let browser = if screen { state::ui_browser(Role::Screen) } else { active.and_then(tab_browser) };
    if let Some(host) = browser.and_then(|b| b.host()) {
        host.set_focus(1);
    }
}

/// URL欄へ移る(新しいタブ・Ctrl+L)。上の帯に焦点を移し、URL欄を選ぶよう知らせる
pub fn focus_address() {
    if let Some(host) = state::ui_browser(Role::Top).and_then(|b| b.host()) {
        host.set_focus(1);
    }
    state::notify(serde_json::json!({ "kind": "focusAddress" }));
}

/// 左の帯の幅を変え、並べ直す
pub fn set_side_width(width: i32) {
    if !state::set_side_width(width) {
        return;
    }
    UI.with_borrow(|ui| {
        if let Some(side) = ui.side_view.as_ref() {
            View::from(side).invalidate_layout();
        }
        if let Some(window) = ui.window.as_ref() {
            window.layout();
        }
    });
}

/// メニューの窓に部品を開く。大きさは、メニューの画面が状態を受け取って測り、送ってくる(size_popover)
pub fn open_popover(kind: PopoverKind, x: i32, y: i32, tab: u32) {
    let just_closed = UI.with_borrow(|ui| {
        ui.popover_closed.is_some_and(|(closed, at)| closed == kind && at.elapsed() < REOPEN_GUARD)
    });
    if just_closed {
        return;
    }
    if let Some(Popover { kind: open, tab: open_tab, .. }) = state::popover()
        && open == kind
        && open_tab == tab
    {
        close_popover();
        return;
    }
    state::set_popover(Some(Popover { kind, x, y, tab }));
}

/// メニューの画面が測った、部品の大きさに合わせて、メニューの窓を見せる
pub fn size_popover(width: i32, height: i32) {
    let Some(popover) = state::popover() else { return };
    let Some((window, menu)) = UI.with_borrow(|ui| Some((ui.window.clone()?, ui.menu_window.clone()?))) else {
        return;
    };
    // 窓の外へはみ出さないよう、右と下を寄せる(窓の中の座標)
    let area = window.client_area_bounds_in_screen();
    let x = popover.x.min(area.width - width - POPOVER_MARGIN).max(0);
    // 更新の知らせは、左の帯の下のボタンの上に開く(送られた y は、部品の下の端)
    let top = if popover.kind == PopoverKind::Update { popover.y - height } else { popover.y };
    let y = top.min(area.height - height - POPOVER_MARGIN).max(0);
    menu.set_bounds(Some(&Rect { x: area.x + x, y: area.y + y, width, height }));
    menu.show();
    // 焦点をメニューに移す。外を押すと焦点が外れ、メニューの画面が閉じる依頼を送る
    if let Some(host) = state::ui_browser(Role::Menu).and_then(|b| b.host()) {
        host.set_focus(1);
    }
}

/// メニューの窓を閉じる
pub fn close_popover() {
    let Some(popover) = state::popover() else { return };
    // 許可を尋ねる部品を、選ばずに閉じたら、許可しない
    if popover.kind == PopoverKind::Permission {
        super::permissions::on_popover_closed();
    }
    // パスワードを尋ねる部品を、選ばずに閉じたら、保存しない・入れない
    super::passwords::on_popover_closed(popover.kind);
    let (window, menu) = UI.with_borrow_mut(|ui| {
        ui.popover_closed = Some((popover.kind, Instant::now()));
        (ui.window.clone(), ui.menu_window.clone())
    });
    state::set_popover(None);
    let Some(menu) = menu else { return };
    if menu.is_visible() == 0 {
        return;
    }
    menu.hide();
    // 隠したメニューの窓が焦点を持ったままになり、キーが届かなくなるので、親の窓とページへ戻す(関門3)
    if let Some(window) = window {
        window.activate();
    }
    focus_content();
}

/// 全画面に入る・出る(⌃⌘F・F11)
pub fn toggle_fullscreen() {
    let Some(window) = window() else { return };
    let fullscreen = window.is_fullscreen() == 0;
    window.set_fullscreen(fullscreen as i32);
}

/// 窓のボタン(最小化・最大化・閉じる)
pub fn window_op(op: &str) {
    let Some(window) = window() else { return };
    match op {
        "minimize" => window.minimize(),
        "maximize" => {
            if window.is_maximized() != 0 {
                window.restore();
            } else {
                window.maximize();
            }
        }
        "close" => window.close(),
        _ => {}
    }
}

/// 窓を閉じる(Macの「終了」から)。ブラウザが1つ閉じるたびにも呼ぶ(can_close が、残りのブラウザに閉じるよう頼み直す)
pub fn close() {
    if let Some(window) = window() {
        window.close();
    }
}

/// 2回目に起動されたとき、今の窓を前に出す
pub fn bring_to_front() {
    let Some(window) = window() else { return };
    if window.is_minimized() != 0 {
        window.restore();
    }
    window.show();
    window.activate();
}

/// 窓のタイトル(タスクバー・Alt+Tab に出る)
pub fn set_title(title: &str) {
    let text = if title.is_empty() { "Nocta".to_string() } else { format!("{title} - Nocta") };
    if let Some(window) = window() {
        window.set_title(Some(&CefString::from(text.as_str())));
    }
}

/// 上の帯の「つかめる場所」を、窓に渡す。上の帯は窓の左上にあるので、座標はそのまま使える
pub fn set_draggable_regions(regions: Option<&[DraggableRegion]>) {
    if let Some(window) = window() {
        window.set_draggable_regions(regions);
    }
}

// ---- 窓とビューの決まり ------------------------------------------------------

wrap_window_delegate! {
    struct NoctaWindowDelegate {}

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1280, height: 800 }
        }

        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 640, height: 400 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            build(window);
            set_title("");
            set_window_icons(window);
            window.show();
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            UI.with_borrow_mut(|ui| *ui = Ui::default());
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            // まず、書きかけのあるページに確かめる。すべてよければ、もう一度ここへ来る(quit.rs)
            if !state::is_closing() {
                quit::begin();
                return 0;
            }
            // ページは確かめ終えたので、もう尋ねずに閉じる
            for browser in state::page_browsers() {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
            }
            // メニューの窓を閉じ、すべてのブラウザに閉じるよう頼む。
            // ブラウザが1つ閉じるたびに、もう一度ここへ来る(client.rs の on_before_close)
            if let Some(menu) = UI.with_borrow(|ui| ui.menu_window.clone()) {
                menu.close();
            }
            let mut can_close = 1;
            for browser in state::all_browsers() {
                if let Some(host) = browser.host()
                    && host.try_close_browser() == 0
                {
                    can_close = 0;
                }
            }
            can_close
        }

        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        // cef-rs では、書かないと0が返り、大きさの変更・最大化・最小化ができない(Phase 1)
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> i32 {
            // Mac の信号機(閉じる・しまう・広げる)を残す
            cfg!(target_os = "macos") as i32
        }

        fn titlebar_height(&self, _window: Option<&mut Window>, titlebar_height: Option<&mut f32>) -> i32 {
            // Mac の信号機を、上の帯の真ん中に置く
            match titlebar_height {
                Some(height) if cfg!(target_os = "macos") => {
                    *height = TOP_HEIGHT as f32;
                    1
                }
                _ => 0,
            }
        }

        fn on_window_bounds_changed(&self, window: Option<&mut Window>, _new_bounds: Option<&Rect>) {
            // 最大化のボタンの絵(最大化・元に戻す)を変えるため
            if let Some(window) = window {
                state::set_maximized(window.is_maximized() != 0);
                state::set_fullscreen(window.is_fullscreen() != 0);
            }
            // 窓が動いた・大きさが変わったら、開いている部品は閉じる(位置がずれるため)
            close_popover();
        }

        // 全画面に入る・出る(緑のボタン・⌃⌘F・F11)。Mac では始まりと終わりの2回来るので、終わりで見る
        fn on_window_fullscreen_transition(&self, window: Option<&mut Window>, is_completed: i32) {
            if is_completed == 0 {
                return;
            }
            if let Some(window) = window {
                state::set_fullscreen(window.is_fullscreen() != 0);
            }
            close_popover();
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            STYLE
        }
    }
}

wrap_window_delegate! {
    // メニューの窓。親の窓の子の、枠なしの小さな窓(is_menu)。中は、メニューの画面いっぱい
    struct MenuWindowDelegate {
        view: RefCell<Option<BrowserView>>,
        parent: Window,
    }

    impl ViewDelegate {}

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            window.set_to_fill_layout();
            if let Some(view) = self.view.borrow().as_ref() {
                window.add_child_view(Some(&mut View::from(view)));
            }
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.view.borrow_mut() = None;
        }

        fn parent_window(
            &self,
            _window: Option<&mut Window>,
            is_menu: Option<&mut i32>,
            can_activate_menu: Option<&mut i32>,
        ) -> Option<Window> {
            if let Some(is_menu) = is_menu {
                *is_menu = 1;
            }
            // メニューの中の入力欄にも打てるよう、焦点を受け取れるようにする
            if let Some(can_activate_menu) = can_activate_menu {
                *can_activate_menu = 1;
            }
            Some(self.parent.clone())
        }

        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            STYLE
        }
    }
}

wrap_browser_view_delegate! {
    struct NoctaViewDelegate {
        role: Role,
    }

    impl ViewDelegate {
        // 箱の中での大きさ。幅か高さが0の大きさは「決めない」の扱いになり、ブラウザの既定の大きさが使われる。
        // そのため、決めない向き(箱で伸ばす向き)にも1を入れる(関門3)
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            match self.role {
                Role::Top => Size { width: 1, height: TOP_HEIGHT },
                Role::Side => Size { width: state::side_width(), height: 1 },
                Role::Menu => Size { width: 200, height: 100 },
                Role::Screen | Role::Page => Size { width: 1, height: 1 },
            }
        }
    }

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            STYLE
        }
    }
}
