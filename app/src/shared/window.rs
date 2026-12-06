//! 窓の組み立て(設計書「窓の組み立て」「窓の枠」。P-07)。Phase 1 の試作 proto.rs を本物に移したもの。
//!
//! - 殻(Role::Shell): 窓いっぱいの画面用のブラウザ。上の帯・左の帯・設定を描く
//! - ページ(Role::Page): 殻が測ったページの四角(ipc/layout)に、add_overlay_view で重ねる
//! - 浮き(Role::Overlay): 開いた部品の四角だけに重ねる、不透明の画面用のブラウザ。
//!   窓ありのブラウザは透明にできない(Phase 1)ので、影と部品の外の幕は無い
//! - 窓は枠なし。殻の `-webkit-app-region: drag` の場所を、つかめる場所として窓に渡す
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
const SHELL_URL: &str = "app://ui/index.html";
const OVERLAY_URL: &str = "app://ui/overlay.html";

/// 殻と浮きの、描く前の地の色(暗い配色の帯の色。ui の CSS の --strip)。白く光らないようにする
const UI_BACKGROUND: u32 = 0xFF0A101B;

/// 浮きを開く位置を、窓の端からこれだけ離す
const POPOVER_MARGIN: i32 = 8;

/// 浮きが閉じた直後に、同じ部品を開く依頼が来たら、開き直さない。
/// ロゴをもう一度押して閉じようとしたとき、浮きの焦点が外れて先に閉じるため
const REOPEN_GUARD: Duration = Duration::from_millis(300);

// 窓とタスクバーのアイコン。絵は tools/icon で、ui/src/assets/nocta.svg から作る(cargo run -p icon)
const ICON_16: &[u8] = include_bytes!("../../resources/icon/nocta-16.png");
const ICON_32: &[u8] = include_bytes!("../../resources/icon/nocta-32.png");
const ICON_64: &[u8] = include_bytes!("../../resources/icon/nocta-64.png");

/// UIのスレッドだけで触るもの
#[derive(Default)]
struct Ui {
    window: Option<Window>,
    page_view: Option<BrowserView>,
    page_overlay: Option<OverlayController>,
    overlay_view: Option<BrowserView>,
    overlay_controller: Option<OverlayController>,
    /// 殻が測ったページの四角
    page_rect: Rect,
    /// 浮きが閉じた時刻と、閉じた部品
    popover_closed: Option<(PopoverKind, Instant)>,
    /// 殻と浮きの通信の文脈(app:// を登録したもの)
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
    // 殻と浮きの通信の文脈: 専用に作り(保存しない)、そこにだけ app:// を登録する。
    // ページ用のブラウザは既定の文脈を使うので、ページからは app:// に届かない
    let ui_context = request_context_create_context(Some(&RequestContextSettings::default()), None)
        .expect("画面用の通信の文脈を作れませんでした");
    let mut factory = UiSchemeHandlerFactory::new();
    ui_context.register_scheme_handler_factory(
        Some(&CefString::from(scheme::SCHEME)),
        Some(&CefString::from(scheme::UI_HOST)),
        Some(&mut factory),
    );
    let mut shell_context = ui_context.clone();
    let shell_view = create_view(Role::Shell, 0, SHELL_URL, Some(&mut shell_context));
    UI.with_borrow_mut(|ui| ui.ui_context = Some(ui_context));

    let mut delegate = NoctaWindowDelegate::new(RefCell::new(shell_view));
    window_create_top_level(Some(&mut delegate));
}

fn create_view(role: Role, tab_id: u32, url: &str, context: Option<&mut RequestContext>) -> Option<BrowserView> {
    let mut settings = BrowserSettings::default();
    if role != Role::Page {
        settings.background_color = UI_BACKGROUND;
    }
    let mut client = BrowserClient::new(role, tab_id);
    let mut delegate = NoctaViewDelegate::new(STYLE);
    browser_view_create(
        Some(&mut client),
        Some(&CefString::from(url)),
        Some(&settings),
        None,
        context,
        Some(&mut delegate),
    )
}

/// ビューを窓に重ねる。はじめは隠しておく(ページは殻から四角が届いてから、浮きは部品を開いてから見せる)
fn attach(window: &Window, view: &BrowserView) -> Option<OverlayController> {
    let mut view = View::from(view);
    let overlay = window.add_overlay_view(Some(&mut view), DockingMode::CUSTOM, 1)?;
    overlay.set_bounds(Some(&Rect::default()));
    overlay.set_visible(0);
    Some(overlay)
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

// ---- 殻からの依頼で動かす(UIのスレッド) ------------------------------------

/// 殻が測った、ページの四角を受け取る
pub fn set_page_rect(rect: Rect) {
    UI.with_borrow_mut(|ui| ui.page_rect = rect);
    refresh_page_visibility();
}

/// ページを、四角に合わせて見せる。四角が無いときと、設定を開いているときは隠す
pub fn refresh_page_visibility() {
    let web = state::active_tab().is_some_and(|tab| tab.view == TabView::Web);
    UI.with_borrow(|ui| {
        let Some(overlay) = ui.page_overlay.as_ref() else { return };
        let rect = &ui.page_rect;
        overlay.set_bounds(Some(rect));
        let visible = web && rect.width > 0 && rect.height > 0;
        if (overlay.is_visible() != 0) != visible {
            overlay.set_visible(visible as i32);
        }
    });
}

/// 浮きに部品を開く。大きさは、浮きの画面が測って送ってくる(size_popover)ので、それまでは見せない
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

/// 浮きの画面が測った、部品の大きさに合わせて見せる
pub fn size_popover(width: i32, height: i32) {
    let Some(popover) = state::popover() else { return };
    let Some(window) = window() else { return };
    let size = window.bounds();
    // 窓の外へはみ出さないよう、右と下を寄せる
    let x = popover.x.min(size.width - width - POPOVER_MARGIN).max(0);
    let y = popover.y.min(size.height - height - POPOVER_MARGIN).max(0);
    UI.with_borrow(|ui| {
        if let Some(overlay) = ui.overlay_controller.as_ref() {
            overlay.set_bounds(Some(&Rect { x, y, width, height }));
            overlay.set_visible(1);
        }
    });
    // 焦点を浮きに移す。外(殻・ページ)を押すと焦点が外れ、浮きの画面が閉じる依頼を送る
    if let Some(host) = state::overlay_browser().and_then(|b| b.host()) {
        host.set_focus(1);
    }
}

/// 浮きを閉じる
pub fn close_popover() {
    let Some(popover) = state::popover() else { return };
    UI.with_borrow_mut(|ui| {
        ui.popover_closed = Some((popover.kind, Instant::now()));
        if let Some(overlay) = ui.overlay_controller.as_ref() {
            overlay.set_visible(0);
        }
    });
    state::set_popover(None);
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

/// 窓を閉じる(Macの「終了」から)
#[allow(dead_code)] // Windowsでは使わない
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

/// 殻の「つかめる場所」を、窓に渡す(殻は窓いっぱいなので、座標はそのまま)
pub fn set_draggable_regions(regions: Option<&[DraggableRegion]>) {
    if let Some(window) = window() {
        window.set_draggable_regions(regions);
    }
}

/// 重ねたブラウザが閉じ終わったら、窓をもう一度閉じる。
/// 重ねたブラウザは、閉じても窓に知らせないため(Phase 1)
pub fn close_again() {
    if let Some(window) = window() {
        window.close();
    }
}

// ---- 窓とビューの決まり ------------------------------------------------------

wrap_window_delegate! {
    struct NoctaWindowDelegate {
        shell_view: RefCell<Option<BrowserView>>,
    }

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
            let shell_view = self.shell_view.borrow();
            let Some(shell_view) = shell_view.as_ref() else { return };

            // 殻は窓いっぱい
            window.set_to_fill_layout();
            let mut shell = View::from(shell_view);
            window.add_child_view(Some(&mut shell));

            UI.with_borrow_mut(|ui| {
                ui.window = Some(window.clone());
                // ページを重ねる(殻から四角が届くまでは隠しておく)
                state::add_tab(FIRST_TAB, START_URL);
                ui.page_view = create_view(Role::Page, FIRST_TAB, START_URL, None);
                ui.page_overlay = ui.page_view.as_ref().and_then(|view| attach(window, view));
                // 浮きは、ページより後に重ねて、いちばん上にする(後から重ねたものが上に来る)。
                // Phase 3 でタブのページを足したら、浮きを外して重ね直す
                let mut context = ui.ui_context.clone();
                ui.overlay_view = create_view(Role::Overlay, 0, OVERLAY_URL, context.as_mut());
                ui.overlay_controller = ui.overlay_view.as_ref().and_then(|view| attach(window, view));
            });

            set_title("");
            set_window_icons(window);
            window.show();
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.shell_view.borrow_mut() = None;
            UI.with_borrow_mut(|ui| *ui = Ui::default());
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            // すべてのブラウザに閉じるよう頼む。重ねたブラウザが閉じ終わると、もう一度ここへ来る(close_again)
            state::set_closing();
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
            // Mac の信号機を、上の帯(40px)の真ん中に置く
            match titlebar_height {
                Some(height) if cfg!(target_os = "macos") => {
                    *height = 40.0;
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
            // 窓の大きさが変わったら、開いている部品は閉じる(位置がずれるため)
            close_popover();
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            STYLE
        }
    }
}

wrap_browser_view_delegate! {
    struct NoctaViewDelegate {
        runtime_style: RuntimeStyle,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 800, height: 600 }
        }
    }

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            self.runtime_style
        }
    }
}
