//! Phase 1 の試作(試作の関門2)。`--nocta-proto` を付けて起動したときだけ動く。
//! 設計書 browser-design-v1-20261206 の「3つの層」が CEF 158 で作れるかを確かめる。
//!
//! - 殻(Shell): 窓いっぱいの画面用のブラウザ(app://ui/proto/shell.html)。上の帯と左の帯を描く
//! - ページ(Page): 殻が測った四角(ipc/proto/layout)に、add_overlay_view で重ねる
//! - 浮き(Popover): 透明な画面用のブラウザ(app://ui/proto/overlay.html)。メニューを開いている間だけ見せる
//! - 窓は枠なし。殻の `-webkit-app-region: drag` の場所を、つかめる場所として窓に渡す
//!
//! 結果は、殻の左下の記録と、一時フォルダの nocta-proto.log に書く。

use super::app::set_window_icons;
use super::inject::GESTURE_MESSAGE;
use super::scheme::{self, UiSchemeHandlerFactory};
use cef::*;
use std::cell::RefCell;
use std::io::Write as _;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// 試作を動かす印(コマンドラインのスイッチ)
pub const SWITCH: &str = "nocta-proto";

const SHELL_URL: &str = "app://ui/proto/shell.html";
const POPOVER_URL: &str = "app://ui/proto/overlay.html";
const START_URL: &str = "https://www.google.com/";
const STYLE: RuntimeStyle = RuntimeStyle::ALLOY;

/// 試作で使うブラウザの種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Shell,
    Page,
    Popover,
}

/// UIのスレッドだけで触るもの(窓・ビュー・重ねたビューの操作口)
#[derive(Default)]
struct Ui {
    window: Option<Window>,
    page_view: Option<BrowserView>,
    page_overlay: Option<OverlayController>,
    popover_view: Option<BrowserView>,
    popover_overlay: Option<OverlayController>,
    page_rect: Rect,
    window_size: Size,
    ui_context: Option<RequestContext>,
}

thread_local! {
    static UI: RefCell<Ui> = RefCell::new(Ui::default());
}

/// どのスレッドからも触るもの(開いているブラウザ)
static BROWSERS: Mutex<Vec<(Kind, Browser)>> = Mutex::new(Vec::new());
static START: OnceLock<Instant> = OnceLock::new();
/// 窓を閉じる途中か(重ねたブラウザが閉じ終わったら、もう一度窓を閉じる)
static CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 試作を動かすか(コマンドラインに --nocta-proto があるか)
pub fn enabled() -> bool {
    command_line_get_global()
        .map(|line| line.has_switch(Some(&CefString::from(SWITCH))) == 1)
        .unwrap_or(false)
}

fn browser_of(kind: Kind) -> Option<Browser> {
    let browsers = BROWSERS.lock().expect("ブラウザの一覧をロックできませんでした");
    browsers.iter().find(|(k, _)| *k == kind).map(|(_, b)| b.clone())
}

/// 記録する(一時フォルダのファイルと、殻の左下)
fn log(message: impl AsRef<str>) {
    let message = message.as_ref();
    let elapsed = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    let line = format!("[{elapsed:8.2}] {message}");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("nocta-proto.log"))
    {
        let _ = writeln!(file, "{line}");
    }
    call_shell("__protoLog", &serde_json::to_string(&line).unwrap_or_default());
}

/// 殻の関数を呼ぶ(帰り)
fn call_shell(function: &str, json_arg: &str) {
    let Some(frame) = browser_of(Kind::Shell).and_then(|b| b.main_frame()) else { return };
    let code = format!("window.{function} && window.{function}({json_arg});");
    frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
}

// ---- UIのスレッドで動かす --------------------------------------------------

type Job = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct UiTask {
        job: Arc<Mutex<Option<Job>>>,
    }

    impl Task {
        fn execute(&self) {
            let job = self.job.lock().ok().and_then(|mut job| job.take());
            if let Some(job) = job {
                job();
            }
        }
    }
}

/// UIのスレッドで動かす(scheme の処理は IO のスレッドで呼ばれるため)
fn post_ui(job: impl FnOnce() + Send + 'static) {
    let mut task = UiTask::new(Arc::new(Mutex::new(Some(Box::new(job)))));
    post_task(ThreadId::UI, Some(&mut task));
}

// ---- 画面からの依頼(行き) ------------------------------------------------

fn number(query: &str, key: &str) -> Option<i32> {
    scheme::query_value(query, key)?.parse::<f64>().ok().map(|v| v.round() as i32)
}

/// app://ui/ipc/proto/... を処理する。IO のスレッドで呼ばれる
pub fn handle_ipc(command: &str, query: &str) -> Result<(), &'static str> {
    match command {
        "layout" => {
            let rect = Rect {
                x: number(query, "x").ok_or("x がありません")?,
                y: number(query, "y").ok_or("y がありません")?,
                width: number(query, "w").ok_or("w がありません")?.max(0),
                height: number(query, "h").ok_or("h がありません")?.max(0),
            };
            let size = Size {
                width: number(query, "ww").unwrap_or(0),
                height: number(query, "wh").unwrap_or(0),
            };
            post_ui(move || apply_layout(rect, size));
        }
        "popover" => {
            let x = number(query, "x").unwrap_or(0);
            let y = number(query, "y").unwrap_or(0);
            post_ui(move || show_popover(x, y));
        }
        "popover-hide" => post_ui(hide_popover),
        "popover-size" => {
            let width = number(query, "w").ok_or("w がありません")?;
            let height = number(query, "h").ok_or("h がありません")?;
            post_ui(move || size_popover(width, height));
        }
        "win" => {
            let op = scheme::query_value(query, "op").ok_or("op がありません")?;
            post_ui(move || window_op(&op));
        }
        "page" => {
            let op = scheme::query_value(query, "op").ok_or("op がありません")?;
            let url = scheme::query_value(query, "url");
            post_ui(move || page_op(&op, url));
        }
        _ => return Err("知らない依頼です"),
    }
    Ok(())
}

fn apply_layout(rect: Rect, size: Size) {
    UI.with_borrow_mut(|ui| {
        ui.page_rect = rect.clone();
        if let Some(overlay) = ui.page_overlay.as_ref() {
            overlay.set_bounds(Some(&rect));
            if overlay.is_visible() == 0 && rect.width > 0 {
                overlay.set_visible(1);
            }
        }
        if size.width > 0 {
            ui.window_size = size.clone();
        }
    });
}

/// 浮きを開く。窓いっぱいの透明にはできない(窓ありのブラウザは透明にならない)ので、
/// メニューの四角の大きさだけに重ねる。大きさは、浮きの画面が測って popover-size で送る
fn show_popover(x: i32, y: i32) {
    UI.with_borrow(|ui| {
        if let Some(overlay) = ui.popover_overlay.as_ref() {
            overlay.set_bounds(Some(&Rect { x, y, width: 240, height: 200 }));
            overlay.set_visible(1);
        }
    });
    if let Some(popover) = browser_of(Kind::Popover) {
        if let Some(frame) = popover.main_frame() {
            frame.execute_java_script(Some(&CefString::from("window.__protoShowMenu && window.__protoShowMenu();")), None, 0);
        }
        if let Some(host) = popover.host() {
            host.set_focus(1);
        }
    }
    log(format!("浮きを開いた ({x}, {y})"));
}

/// 浮きの画面が測った、メニューの大きさに合わせる
fn size_popover(width: i32, height: i32) {
    UI.with_borrow(|ui| {
        if let Some(overlay) = ui.popover_overlay.as_ref() {
            let mut bounds = overlay.bounds();
            bounds.width = width;
            bounds.height = height;
            overlay.set_bounds(Some(&bounds));
        }
    });
}

fn hide_popover() {
    UI.with_borrow(|ui| {
        if let Some(overlay) = ui.popover_overlay.as_ref() {
            overlay.set_visible(0);
        }
    });
    log("浮きを閉じた");
}

fn window_op(op: &str) {
    let Some(window) = UI.with_borrow(|ui| ui.window.clone()) else { return };
    match op {
        "min" => window.minimize(),
        "max" => {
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

/// 試験のページ(タイマーで、タイトルに回数と経過秒を書く)
const TIMER_PAGE: &str = "<title>tick 0</title><body style='font:18px sans-serif;padding:24px'>\
<h1>timer test</h1><p>title = tick count / elapsed seconds (every 250ms)</p>\
<button id=b>play sound</button> <a href='https://example.com/'>example.com</a><p id=p></p>\
<script>let n=0;const s=Date.now();setInterval(()=>{n++;document.title='tick '+n+' / '+((Date.now()-s)/1000).toFixed(1)+'s'},250);\
b.onclick=()=>{const a=new AudioContext();const o=a.createOscillator();o.frequency.value=440;const g=a.createGain();g.gain.value=0.03;o.connect(g).connect(a.destination);o.start();p.textContent='playing'};</script>";

fn data_url(html: &str) -> String {
    let mut out = String::from("data:text/html;charset=utf-8,");
    for b in html.bytes() {
        if b.is_ascii_alphanumeric() || b" -_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn page_op(op: &str, url: Option<String>) {
    let page = browser_of(Kind::Page);
    match op {
        "back" => page.inspect(|p| p.go_back()).map(|_| ()).unwrap_or(()),
        "forward" => page.inspect(|p| p.go_forward()).map(|_| ()).unwrap_or(()),
        "reload" => page.inspect(|p| p.reload()).map(|_| ()).unwrap_or(()),
        "navigate" | "timer" => {
            let url = if op == "timer" { Some(data_url(TIMER_PAGE)) } else { url };
            if let (Some(url), Some(frame)) = (url, page.and_then(|p| p.main_frame())) {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
        }
        // 重ねたビューを隠す・見せる(ページは動いたまま)
        "hide" | "show" => {
            let visible = (op == "show") as i32;
            UI.with_borrow(|ui| ui.page_overlay.as_ref().map(|o| o.set_visible(visible)));
            log(format!("ページを{}", if visible == 1 { "見せた" } else { "隠した" }));
        }
        // 隠したうえで、ブラウザにも「見えていない」と伝える
        "sleep" | "wake" => {
            let hidden = (op == "sleep") as i32;
            UI.with_borrow(|ui| ui.page_overlay.as_ref().map(|o| o.set_visible(1 - hidden)));
            if let Some(host) = page.and_then(|p| p.host()) {
                host.was_hidden(hidden);
            }
            log(format!("ページを{}", if hidden == 1 { "眠らせた(was_hidden)" } else { "起こした" }));
        }
        // 閉じて、同じURLで作り直す(眠らせ方の「閉じる」案)
        "recreate" => recreate_page(),
        // 右ボタンで左へ引く(OS のマウスの出来事を合成する。試作4の確かめ用)
        "gesture-test" => synth_right_drag(-160),
        // 右クリックだけ(メニューが出るか)
        "rclick-test" => synth_right_drag(0),
        _ => {}
    }
}

/// ページの真ん中で右ボタンを押し、横へ `dx` だけ少しずつ動かして放す
fn synth_right_drag(dx: i32) {
    let Some(rect) = UI.with_borrow(|ui| ui.page_overlay.as_ref().map(|o| o.bounds_in_screen())) else {
        return;
    };
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    let mut steps: Vec<(i32, i32, Option<bool>)> = vec![(x, y, None), (x, y, Some(true))];
    for i in 1..=8 {
        steps.push((x + dx * i / 8, y, None));
    }
    steps.push((x + dx, y, Some(false)));
    log(format!("右ボタンの合成: ({x}, {y}) から横へ {dx}"));
    for (i, (sx, sy, button)) in steps.into_iter().enumerate() {
        let job = move || {
            let Some(window) = UI.with_borrow(|ui| ui.window.clone()) else { return };
            window.send_mouse_move(sx, sy);
            match button {
                Some(true) => window.send_mouse_events(MouseButtonType::RIGHT, 1, 0),
                Some(false) => window.send_mouse_events(MouseButtonType::RIGHT, 0, 1),
                None => {}
            }
        };
        let mut task = UiTask::new(Arc::new(Mutex::new(Some(Box::new(job)))));
        post_delayed_task(ThreadId::UI, Some(&mut task), 300 + 40 * i as i64);
    }
}

fn recreate_page() {
    let url = browser_of(Kind::Page)
        .and_then(|p| p.main_frame())
        .map(|f| CefString::from(&f.url()).to_string())
        .unwrap_or_else(|| START_URL.to_string());
    if let Some(host) = browser_of(Kind::Page).and_then(|p| p.host()) {
        host.close_browser(1);
    }
    UI.with_borrow_mut(|ui| {
        if let Some(overlay) = ui.page_overlay.take() {
            overlay.destroy();
        }
        ui.page_view = None;
        let Some(window) = ui.window.clone() else { return };
        ui.page_view = create_view(Kind::Page, &url, None);
        ui.page_overlay = ui.page_view.as_ref().and_then(|view| attach(&window, view, &ui.page_rect, true));
        // 後から重ねたものが上に来るので、浮きを重ね直して、いちばん上に戻す
        if let (Some(overlay), Some(view)) = (ui.popover_overlay.take(), ui.popover_view.as_ref()) {
            overlay.destroy();
            ui.popover_overlay = attach(&window, view, &Rect::default(), false);
        }
    });
    log(format!("ページを閉じて作り直した: {url}"));
}

// ---- 窓とビューを作る ------------------------------------------------------

fn create_view(kind: Kind, url: &str, context: Option<&mut RequestContext>) -> Option<BrowserView> {
    let mut settings = BrowserSettings::default();
    if kind == Kind::Popover {
        // 浮きの地の色(メニューの色)。窓ありのブラウザは透明にできない(CEF の説明。試作で確かめた)
        settings.background_color = 0xFF17233A;
    }
    let mut client = ProtoClient::new(kind);
    let mut delegate = ProtoViewDelegate::new(STYLE);
    let view = browser_view_create(
        Some(&mut client),
        Some(&CefString::from(url)),
        Some(&settings),
        None,
        context,
        Some(&mut delegate),
    )?;
    Some(view)
}

/// ビューを窓に重ねる。最初の大きさが 0 のうちは隠しておく
fn attach(window: &Window, view: &BrowserView, rect: &Rect, visible: bool) -> Option<OverlayController> {
    let mut view = View::from(view);
    let overlay = window.add_overlay_view(Some(&mut view), DockingMode::CUSTOM, 1)?;
    overlay.set_bounds(Some(rect));
    overlay.set_visible((visible && rect.width > 0) as i32);
    Some(overlay)
}

/// 試作の窓を作る(on_context_initialized から呼ぶ)
pub fn create_window() {
    START.get_or_init(Instant::now);
    let _ = std::fs::remove_file(std::env::temp_dir().join("nocta-proto.log"));

    let ui_context = request_context_create_context(Some(&RequestContextSettings::default()), None)
        .expect("画面用の通信の文脈を作れませんでした");
    let mut factory = UiSchemeHandlerFactory::new();
    ui_context.register_scheme_handler_factory(
        Some(&CefString::from(scheme::SCHEME)),
        Some(&CefString::from(scheme::UI_HOST)),
        Some(&mut factory),
    );
    let mut shell_context = ui_context.clone();
    let shell_view = create_view(Kind::Shell, SHELL_URL, Some(&mut shell_context));
    UI.with_borrow_mut(|ui| ui.ui_context = Some(ui_context));

    let mut delegate = ProtoWindowDelegate::new(RefCell::new(shell_view));
    window_create_top_level(Some(&mut delegate));
}

wrap_window_delegate! {
    struct ProtoWindowDelegate {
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
                let zero = Rect::default();
                // ページを重ねる(殻から四角が届くまでは隠しておく)
                ui.page_view = create_view(Kind::Page, START_URL, None);
                ui.page_overlay = ui.page_view.as_ref().and_then(|view| attach(window, view, &zero, true));
                // 浮きは、ページより後に重ねて、いちばん上にする
                let mut context = ui.ui_context.clone();
                ui.popover_view = create_view(Kind::Popover, POPOVER_URL, context.as_mut());
                ui.popover_overlay = ui.popover_view.as_ref().and_then(|view| attach(window, view, &zero, false));
                log(format!(
                    "窓を作った: ページの重ね={} 浮きの重ね={}",
                    ui.page_overlay.is_some(),
                    ui.popover_overlay.is_some()
                ));
            });

            window.set_title(Some(&CefString::from("Nocta (Phase 1 試作)")));
            set_window_icons(window);
            window.show();
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.shell_view.borrow_mut() = None;
            UI.with_borrow_mut(|ui| *ui = Ui::default());
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            CLOSING.store(true, std::sync::atomic::Ordering::SeqCst);
            let browsers: Vec<Browser> = BROWSERS
                .lock()
                .expect("ブラウザの一覧をロックできませんでした")
                .iter()
                .map(|(_, b)| b.clone())
                .collect();
            let mut can_close = 1;
            for browser in browsers {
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

        fn on_window_bounds_changed(&self, _window: Option<&mut Window>, new_bounds: Option<&Rect>) {
            if let Some(bounds) = new_bounds {
                log(format!("窓の大きさ: {}x{}", bounds.width, bounds.height));
            }
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            STYLE
        }
    }
}

wrap_browser_view_delegate! {
    struct ProtoViewDelegate {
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

// ---- ブラウザごとの出来事 --------------------------------------------------

wrap_client! {
    struct ProtoClient {
        kind: Kind,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(ProtoDisplayHandler::new(self.kind))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(ProtoLifeSpanHandler::new(self.kind))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(ProtoLoadHandler::new(self.kind))
        }

        fn drag_handler(&self) -> Option<DragHandler> {
            Some(ProtoDragHandler::new(self.kind))
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> ::std::os::raw::c_int {
            let (Some(browser), Some(frame), Some(message)) = (browser, frame, message) else { return 0 };
            if self.kind != Kind::Page || CefString::from(&message.name()).to_string() != GESTURE_MESSAGE {
                return 0;
            }
            let dirs = message
                .argument_list()
                .map(|args| CefString::from(&args.string(0)).to_string())
                .unwrap_or_default();
            // 送り元は、Chromium が知っているフレームのURLで見る(ページが名乗るものは見ない)
            let url = CefString::from(&frame.url()).to_string();
            let action = match dirs.as_str() {
                "L" => { browser.go_back(); "戻る" }
                "R" => { browser.go_forward(); "進む" }
                "UD" | "DU" => { browser.reload(); "再読み込み" }
                _ => "(なし)",
            };
            log(format!("ジェスチャー {dirs} → {action} (送り元 {url})"));
            1
        }
    }
}

wrap_display_handler! {
    struct ProtoDisplayHandler {
        kind: Kind,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if self.kind != Kind::Page {
                return;
            }
            let title = title.map(CefString::to_string).unwrap_or_default();
            // タイマーの試験のページは、記録が多くなりすぎないよう、殻の欄だけに出す
            if title.starts_with("tick ") {
                let elapsed = START.get_or_init(Instant::now).elapsed().as_secs_f64();
                let line = format!("[{elapsed:8.2}] {title}");
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(std::env::temp_dir().join("nocta-proto-ticks.log"))
                {
                    let _ = writeln!(file, "{line}");
                }
                call_shell("__protoTitle", &serde_json::to_string(&title).unwrap_or_default());
            } else {
                call_shell("__protoTitle", &serde_json::to_string(&title).unwrap_or_default());
            }
        }
    }
}

wrap_load_handler! {
    struct ProtoLoadHandler {
        kind: Kind,
    }

    impl LoadHandler {
        fn on_load_end(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            http_status_code: ::std::os::raw::c_int,
        ) {
            let (Some(browser), Some(frame)) = (browser, frame) else { return };
            if frame.is_main() == 0 {
                return;
            }
            let url = CefString::from(&frame.url()).to_string();
            let short: String = url.chars().take(80).collect();
            log(format!(
                "{:?} 読み込み完了 {http_status_code} {short} (戻れる={} 進める={})",
                self.kind,
                browser.can_go_back(),
                browser.can_go_forward()
            ));
        }
    }
}

wrap_drag_handler! {
    struct ProtoDragHandler {
        kind: Kind,
    }

    impl DragHandler {
        fn on_draggable_regions_changed(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            regions: Option<&[DraggableRegion]>,
        ) {
            // 殻の「つかめる場所」を、窓に渡す(殻は窓いっぱいなので、座標はそのまま)
            if self.kind != Kind::Shell {
                return;
            }
            let count = regions.map(|r| r.len()).unwrap_or(0);
            UI.with_borrow(|ui| {
                if let Some(window) = ui.window.as_ref() {
                    window.set_draggable_regions(regions);
                }
            });
            log(format!("つかめる場所: {count} 個"));
        }
    }
}

wrap_life_span_handler! {
    struct ProtoLifeSpanHandler {
        kind: Kind,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            BROWSERS
                .lock()
                .expect("ブラウザの一覧をロックできませんでした")
                .push((self.kind, browser.clone()));
            log(format!("{:?} のブラウザができた", self.kind));
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let id = browser.identifier();
            let empty = {
                let mut browsers = BROWSERS.lock().expect("ブラウザの一覧をロックできませんでした");
                browsers.retain(|(_, b)| b.identifier() != id);
                browsers.is_empty()
            };
            if empty {
                quit_message_loop();
            } else if CLOSING.load(std::sync::atomic::Ordering::SeqCst) && self.kind != Kind::Shell {
                // 重ねたブラウザは、閉じても窓へ知らせない。閉じ終わったら、窓をもう一度閉じる
                post_ui(|| {
                    if let Some(window) = UI.with_borrow(|ui| ui.window.clone()) {
                        window.close();
                    }
                });
            }
        }
    }
}
