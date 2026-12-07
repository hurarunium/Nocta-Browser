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
//!       ├ ページ(Role::Page。伸びる)
//!       └ 画面(Role::Screen。設定など。ふだんは隠す)
//! メニューの窓(親の窓の子の、枠なしの小さな別の窓。中は Role::Menu)
//! ```
//!
//! 窓・ビューは、UIのスレッドだけで触る。

use super::client::BrowserClient;
use super::scheme::{self, UiSchemeHandlerFactory};
use super::state::{self, FIRST_TAB, Popover, PopoverKind, Role, TabView};
use cef::*;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// 窓と各ブラウザの、CEFの形。
/// 1つの窓に複数のブラウザを置くので「最小の形(Alloy)」に固定する。
/// Chromeの形は、CEF 158で次の理由で使えないと確かめた(2026-12-04、Phase 0):
/// - Chromeの形のブラウザを2つ置けない(Cannot add multiple Chrome style BrowserViews)
/// - Alloyの窓には、Chromeの形のブラウザを置けない(Cannot add Chrome style BrowserView to Alloy style Window)
const STYLE: RuntimeStyle = RuntimeStyle::ALLOY;

/// 最初にページで開くURL(ホームは Phase 4)
const START_URL: &str = "https://www.google.com/";
const TOP_URL: &str = "app://ui/top.html";
const SIDE_URL: &str = "app://ui/side.html";
const SCREEN_URL: &str = "app://ui/screen.html";
const MENU_URL: &str = "app://ui/menu.html";

/// 上の帯の高さ(CSSの --titlebar-height と同じ)
const TOP_HEIGHT: i32 = 40;

/// 画面用のブラウザの、描く前の地の色(暗い配色の帯の色。ui の CSS の --strip)。白く光らないようにする
const UI_BACKGROUND: u32 = 0xFF0A101B;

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
    page_view: Option<BrowserView>,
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

    // ページの場所: 横の箱 [ページ / 画面]。画面は、ページの代わりに出すときだけ見せる
    let Some(pages_row) = pages_panel.set_to_box_layout(Some(&box_settings(true))) else { return };
    state::add_tab(FIRST_TAB, START_URL);
    let page_view = create_view(Role::Page, FIRST_TAB, START_URL);
    if let Some(page) = page_view.as_ref() {
        add_to_box(&pages_panel, &pages_row, &mut View::from(page), 1);
    }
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
        ui.page_view = page_view;
        ui.screen_view = screen_view;
    });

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

/// いまのタブに合わせて、ページの場所にページか画面(設定など)を出す
pub fn refresh_tab_view() {
    let web = state::active_tab().is_none_or(|tab| tab.view == TabView::Web);
    UI.with_borrow(|ui| {
        if let Some(page) = ui.page_view.as_ref() {
            View::from(page).set_visible(web as i32);
        }
        if let Some(screen) = ui.screen_view.as_ref() {
            View::from(screen).set_visible((!web) as i32);
        }
        if let Some(panel) = ui.pages_panel.as_ref() {
            panel.layout();
        }
    });
}

/// ページの場所に出しているもの(ページか画面)に、キーの入力を移す
pub fn focus_content() {
    let web = state::active_tab().is_none_or(|tab| tab.view == TabView::Web);
    let browser = if web { state::page_browser() } else { state::ui_browser(Role::Screen) };
    if let Some(host) = browser.and_then(|b| b.host()) {
        host.set_focus(1);
    }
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
pub fn open_popover(kind: PopoverKind, x: i32, y: i32) {
    let just_closed = UI.with_borrow(|ui| {
        ui.popover_closed.is_some_and(|(closed, at)| closed == kind && at.elapsed() < REOPEN_GUARD)
    });
    if just_closed {
        return;
    }
    if let Some(Popover { kind: open, .. }) = state::popover()
        && open == kind
    {
        close_popover();
        return;
    }
    state::set_popover(Some(Popover { kind, x, y }));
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
    let y = popover.y.min(area.height - height - POPOVER_MARGIN).max(0);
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
            // メニューの窓を閉じ、すべてのブラウザに閉じるよう頼む。
            // ブラウザが1つ閉じるたびに、もう一度ここへ来る(client.rs の on_before_close)
            state::set_closing();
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
            }
            // 窓が動いた・大きさが変わったら、開いている部品は閉じる(位置がずれるため)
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
