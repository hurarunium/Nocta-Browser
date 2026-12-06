//! アプリの起動と、窓(左の帯 + 右のページ)の組み立て

use super::client::BrowserClient;
use super::inject::InjectHandler;
use super::proto;
use super::scheme::{self, UiSchemeHandlerFactory};
use super::state::Role;
use cef::*;
use std::cell::RefCell;

/// 左の帯の幅(仮。Phase 2で見直す)
const UI_WIDTH: i32 = 240;
/// 最初にページで開くURL
const START_URL: &str = "https://www.google.com/";

// 窓とタスクバーのアイコン。絵は tools/icon で、ui/src/assets/nocta.svg から作る(cargo run -p icon)
const ICON_16: &[u8] = include_bytes!("../../resources/icon/nocta-16.png");
const ICON_32: &[u8] = include_bytes!("../../resources/icon/nocta-32.png");
const ICON_64: &[u8] = include_bytes!("../../resources/icon/nocta-64.png");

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
pub(super) fn set_window_icons(window: &Window) {
    if let Some(mut icon) = icon_image(&[(1.0, ICON_16), (2.0, ICON_32)]) {
        window.set_window_icon(Some(&mut icon));
    }
    if !cfg!(target_os = "macos")
        && let Some(mut icon) = icon_image(&[(1.0, ICON_32), (2.0, ICON_64)])
    {
        window.set_window_app_icon(Some(&mut icon));
    }
}

wrap_app! {
    pub struct BrowserApp;

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            // app:// を、普通のWebと同じ扱い(相対パス・fetch・モジュール)ができる形で登録する。
            // どのプロセスでも同じ登録が要る
            let Some(registrar) = registrar else { return };
            let options = SchemeOptions::STANDARD.get_raw()
                | SchemeOptions::SECURE.get_raw()
                | SchemeOptions::CORS_ENABLED.get_raw()
                | SchemeOptions::FETCH_ENABLED.get_raw();
            // 引数の整数の型は、OSで違う(Windowsはu32、Macはi32)。どちらでも通るよう `as _` で合わせる
            registrar.add_custom_scheme(Some(&CefString::from(scheme::SCHEME)), options as _);
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(AppBrowserProcessHandler::new())
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            // ページのプロセスで、ページに小さなスクリプトを差し込む(inject.rs)
            Some(InjectHandler::new())
        }
    }
}

wrap_browser_process_handler! {
    struct AppBrowserProcessHandler;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            debug_assert_ne!(currently_on(ThreadId::UI), 0);
            // --nocta-proto を付けたときは、Phase 1 の試作の窓を作る
            if proto::enabled() {
                proto::create_window();
            } else {
                create_main_window();
            }
        }
    }
}

/// 窓と2つのブラウザの、CEFの形。
/// 1つの窓に2つのブラウザを並べるので「最小の形(Alloy)」に固定する。
/// Chromeの形は、CEF 158で次の理由で使えないと確かめた(2026-12-04、Phase 0):
/// - Chromeの形のブラウザを2つ置けない(Cannot add multiple Chrome style BrowserViews)
/// - Alloyの窓には、Chromeの形のブラウザを置けない(Cannot add Chrome style BrowserView to Alloy style Window)
const STYLE: RuntimeStyle = RuntimeStyle::ALLOY;

fn create_main_window() {
    let style = STYLE;
    let settings = BrowserSettings::default();

    // 画面用のブラウザ: 専用の通信の文脈(保存しない)を作り、そこにだけ app:// を登録する
    let ui_context = request_context_create_context(Some(&RequestContextSettings::default()), None)
        .expect("画面用の通信の文脈を作れませんでした");
    let mut factory = UiSchemeHandlerFactory::new();
    ui_context.register_scheme_handler_factory(
        Some(&CefString::from(scheme::SCHEME)),
        Some(&CefString::from(scheme::UI_HOST)),
        Some(&mut factory),
    );
    let mut ui_context = Some(ui_context);

    let mut ui_client = BrowserClient::new(Role::Ui);
    let mut ui_delegate = AppBrowserViewDelegate::new(style, Some(UI_WIDTH));
    let ui_view = browser_view_create(
        Some(&mut ui_client),
        Some(&CefString::from(scheme::UI_URL)),
        Some(&settings),
        None,
        ui_context.as_mut(),
        Some(&mut ui_delegate),
    );

    // ページ用のブラウザ: 既定の文脈(プロフィールに保存する)。app:// は登録しない
    let mut page_client = BrowserClient::new(Role::Page);
    let mut page_delegate = AppBrowserViewDelegate::new(style, None);
    let page_view = browser_view_create(
        Some(&mut page_client),
        Some(&CefString::from(START_URL)),
        Some(&settings),
        None,
        None,
        Some(&mut page_delegate),
    );

    let mut window_delegate =
        MainWindowDelegate::new(RefCell::new(ui_view), RefCell::new(page_view), style);
    window_create_top_level(Some(&mut window_delegate));
}

wrap_window_delegate! {
    struct MainWindowDelegate {
        ui_view: RefCell<Option<BrowserView>>,
        page_view: RefCell<Option<BrowserView>>,
        runtime_style: RuntimeStyle,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 1280, height: 800 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            let ui_view = self.ui_view.borrow();
            let page_view = self.page_view.borrow();
            let (Some(ui_view), Some(page_view)) = (ui_view.as_ref(), page_view.as_ref()) else {
                return;
            };

            // 左右に並べる。ページだけが伸びる
            let layout = window.set_to_box_layout(Some(&BoxLayoutSettings {
                horizontal: 1,
                cross_axis_alignment: AxisAlignment::STRETCH,
                ..Default::default()
            }));
            let mut ui = View::from(ui_view);
            let mut page = View::from(page_view);
            window.add_child_view(Some(&mut ui));
            window.add_child_view(Some(&mut page));
            if let Some(layout) = layout {
                layout.set_flex_for_view(Some(&mut ui), 0);
                layout.set_flex_for_view(Some(&mut page), 1);
            }

            window.set_title(Some(&CefString::from("browser (Phase 0)")));
            set_window_icons(window);
            window.show();
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.ui_view.borrow_mut() = None;
            *self.page_view.borrow_mut() = None;
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            // 2つのブラウザが、どちらも閉じてよいと言ったときだけ、窓を閉じる
            let mut can_close = 1;
            for view in [&self.ui_view, &self.page_view] {
                if let Some(browser) = view.borrow().as_ref().and_then(|view| view.browser()) {
                    let host = browser.host().expect("BrowserHostがありません");
                    if host.try_close_browser() == 0 {
                        can_close = 0;
                    }
                }
            }
            can_close
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            self.runtime_style
        }
    }
}

wrap_browser_view_delegate! {
    struct AppBrowserViewDelegate {
        runtime_style: RuntimeStyle,
        width: Option<i32>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: self.width.unwrap_or(1040), height: 800 }
        }
    }

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            self.runtime_style
        }
    }
}
