//! app://ui/ の中身を返す仕組み。画面用のブラウザ(上の帯・左の帯・画面・メニュー)の通信の文脈(RequestContext)にだけ登録する。
//! ページ用のブラウザの文脈には登録しないので、普通のWebページからは app:// に届かない(設計書「画面と裏側のやり取り」)。
//!
//! - app://ui/top.html などは、ui/dist の中身(ビルドのときに埋め込む)を返す
//! - app://ui/ipc/... は、画面から裏側への依頼(行き)として扱う

use super::about;
use super::blocker;
use super::bookmarks;
use super::downloads;
use super::history;
use super::home;
use super::navigation;
use super::passwords;
use super::permissions;
use super::settings;
use super::state::{self, PopoverKind, Screen, TabView, Theme};
use super::tabs;
use super::tools::{self, ZoomKind};
use super::ui_thread;
use super::update;
use super::window;
use cef::*;
use rust_embed::RustEmbed;
use std::sync::{Arc, Mutex};

pub const SCHEME: &str = "app";
pub const UI_HOST: &str = "ui";

/// 画面(app://ui/...)の URL か
pub fn is_ui_url(url: &str) -> bool {
    url.strip_prefix(SCHEME).and_then(|rest| rest.strip_prefix("://")).and_then(|rest| rest.strip_prefix(UI_HOST)).is_some_and(|rest| rest.starts_with('/'))
}

#[derive(RustEmbed)]
#[folder = "../ui/dist"]
struct UiAssets;

/// 返す中身
struct Reply {
    status: i32,
    mime: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn ok(mime: &'static str, body: Vec<u8>) -> Self {
        Self { status: 200, mime, body }
    }

    fn json(body: String) -> Self {
        Self::ok("application/json", body.into_bytes())
    }

    fn error(status: i32, message: &str) -> Self {
        Self { status, mime: "text/plain", body: message.as_bytes().to_vec() }
    }
}

fn mime_of(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

/// URLのクエリから、値を取り出す(%xx を戻す)
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn number(query: &str, key: &str) -> Option<i32> {
    query_value(query, key)?.parse::<f64>().ok().map(|v| v.round() as i32)
}

/// タブ・ワークスペースの番号
fn id(query: &str, key: &str) -> Option<u32> {
    query_value(query, key)?.parse().ok()
}

/// 依頼の値が足りないとき
fn missing(keys: &str) -> Reply {
    Reply::error(400, &format!("{keys} がありません"))
}

/// 画面から裏側への依頼を処理する(行き)。IOのスレッドで呼ばれるので、
/// 窓・ビュー・ブラウザを触る処理は、UIのスレッドへ回す
fn handle_ipc(command: &str, query: &str) -> Reply {
    match command {
        // 状態を取り直す(画面を読み込んだ直後)
        "state" => return Reply::json(state::state_json()),
        // 左の帯の幅(右端のつまみのドラッグ)
        "side" => {
            let Some(width) = number(query, "w") else {
                return Reply::error(400, "w がありません");
            };
            ui_thread::post(move || window::set_side_width(width));
        }
        // URL欄の入力(URLか、検索の言葉)
        "navigate" => {
            let Some(input) = query_value(query, "input") else {
                return Reply::error(400, "input がありません");
            };
            ui_thread::post(move || navigation::navigate(&input));
        }
        "back" => ui_thread::post(navigation::go_back),
        "forward" => ui_thread::post(navigation::go_forward),
        "reload" => ui_thread::post(navigation::reload),
        // いまのタブに出すもの(web・settings・home)
        "view" => {
            let view = match query_value(query, "name").as_deref() {
                Some("web") => TabView::Web,
                Some("settings") => TabView::Settings,
                Some("home") => TabView::Home,
                _ => return Reply::error(400, "name が違います"),
            };
            ui_thread::post(move || navigation::set_view(view));
        }
        "settings" => {
            let (Some(key), Some(value)) = (query_value(query, "key"), query_value(query, "value")) else {
                return Reply::error(400, "key・value がありません");
            };
            match key.as_str() {
                "theme" => {
                    let Some(theme) = Theme::parse(&value) else {
                        return Reply::error(400, "theme の値が違います");
                    };
                    state::set_theme(theme);
                }
                // ほかは settings.rs の項目(選べない値は断る)
                other => {
                    if !settings::set(other, &value) {
                        return Reply::error(400, "設定のキーか値が違います");
                    }
                    if other.starts_with("blocking") {
                        blocker::apply_settings();
                    }
                    state::broadcast();
                }
            }
        }
        // メニューの窓に部品を開く(x・y は、窓の中の座標。上の帯は窓の左上にあるので、上の帯の座標と同じ)
        // from=side のときは、左の帯の中の座標なので、窓の中の座標に直す(左の帯は上の帯の下にある)
        // ブックマーク・履歴の一覧は、位置を送らない(ページの場所の左上に出す。完成図のパネルと同じ)
        "popover/open" => {
            let Some(kind) = query_value(query, "kind").as_deref().and_then(PopoverKind::parse) else {
                return Reply::error(400, "kind が違います");
            };
            let (mut x, mut y) = (number(query, "x").unwrap_or(0), number(query, "y").unwrap_or(0));
            if query_value(query, "from").as_deref() == Some("side") {
                y += window::TOP_HEIGHT;
            }
            // ダウンロードは、上の帯のボタンから開くときだけ位置を送る(メニューから開くときは、ほかの一覧と同じ所)
            let placed = kind == PopoverKind::Downloads && number(query, "x").is_some();
            if !placed && matches!(kind, PopoverKind::Bookmarks | PopoverKind::History | PopoverKind::Downloads) {
                (x, y) = (state::side_width(), window::TOP_HEIGHT);
            }
            let tab = id(query, "tab").unwrap_or(0);
            ui_thread::post(move || window::open_popover(kind, x, y, tab));
        }
        // メニューの画面が測った、部品の大きさ
        "popover/size" => {
            let (Some(width), Some(height)) = (number(query, "w"), number(query, "h")) else {
                return Reply::error(400, "w・h がありません");
            };
            ui_thread::post(move || window::size_popover(width.max(1), height.max(1)));
        }
        "popover/close" => ui_thread::post(window::close_popover),
        // ---- 広告と追跡(P-08・P-13) ----
        // いまのタブのサイトで、止める・止めないを切り替え、読み込み直して効かせる
        "shield/toggle" => ui_thread::post(|| {
            let Some(tab) = state::active_tab() else { return };
            let host = blocker::host_of(&tab.url);
            blocker::set_exception(&host, !blocker::is_exception(&host));
            navigation::reload();
            state::broadcast();
        }),
        // ---- タブ(P-02・P-22) ----
        "tab/new" => ui_thread::post(tabs::open_new),
        "tab/activate" => {
            let Some(tab) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::activate(tab));
        }
        "tab/close" => {
            let Some(tab) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::close(tab));
        }
        "tab/duplicate" => {
            let Some(tab) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::duplicate(tab));
        }
        "tab/reload" => {
            let Some(tab) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::reload(tab));
        }
        "tab/reopen" => ui_thread::post(tabs::reopen),
        // 並べ替え: ids(カンマ区切り。分割中の2つはまとめて)を、残りの並びの index の位置へ
        "tab/move" => {
            let ids: Vec<u32> = query_value(query, "ids")
                .unwrap_or_default()
                .split(',')
                .filter_map(|v| v.parse().ok())
                .collect();
            let Some(index) = number(query, "index") else { return missing("index") };
            ui_thread::post(move || tabs::move_tabs(&ids, index.max(0) as usize));
        }
        // ---- ブックマーク(P-03)・履歴(P-04)・ホーム(P-16) ----
        // tab が無ければ、いまのタブ
        "bookmark/toggle" => {
            let tab = id(query, "tab").unwrap_or(0);
            ui_thread::post(move || bookmarks::toggle(tab));
        }
        "bookmark/delete" => {
            let Some(mark) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || bookmarks::delete(mark));
        }
        "history/delete" => {
            let Some(entry) = query_value(query, "id").and_then(|v| v.parse::<i64>().ok()) else {
                return missing("id");
            };
            ui_thread::post(move || history::delete(entry));
        }
        "history/clear" => ui_thread::post(history::clear),
        // ---- 拡大・縮小(P-19)・開発者ツール(P-20)・許可(P-18) ----
        "zoom" => {
            let Some(kind) = query_value(query, "op").as_deref().and_then(ZoomKind::parse) else {
                return Reply::error(400, "op が違います");
            };
            ui_thread::post(move || tools::zoom_page(kind, false));
        }
        "devtools" => ui_thread::post(|| {
            window::close_popover();
            tools::toggle_page_dev_tools();
        }),
        "permission" => {
            let allow = query_value(query, "allow").as_deref() == Some("1");
            ui_thread::post(move || permissions::answer(allow));
        }
        // ---- パスワード(P-11) ----
        "password/save" => {
            let choice = query_value(query, "choice").unwrap_or_default();
            ui_thread::post(move || passwords::answer_save(&choice));
        }
        "password/pick" => {
            let Some(user) = query_value(query, "user") else { return missing("user") };
            ui_thread::post(move || passwords::answer_pick(&user));
        }
        "password/delete" => {
            let (Some(origin), Some(user)) = (query_value(query, "origin"), query_value(query, "user")) else {
                return missing("origin・user");
            };
            let never = query_value(query, "never").as_deref() == Some("1");
            ui_thread::post(move || {
                passwords::delete(&origin, &user, never);
                state::broadcast();
            });
        }
        "home/picture/clear" => home::clear_picture(),
        // 設定画面の「Nocta について」: ライセンスを新しいタブで開く(license・third-party・credits)
        "about/open" => {
            let Some(doc) = query_value(query, "doc") else { return missing("doc") };
            if !about::open(&doc) {
                return Reply::error(404, "開けるライセンスがありません");
            }
        }
        // ---- ダウンロード(P-12)・更新の知らせ(P-21) ----
        "download/open" | "download/reveal" | "download/cancel" => {
            let Some(download) = id(query, "id") else { return missing("id") };
            let command = command.to_string();
            ui_thread::post(move || match command.as_str() {
                "download/open" => downloads::open(download),
                "download/reveal" => downloads::reveal(download),
                _ => downloads::cancel(download),
            });
        }
        "download/clear" => ui_thread::post(downloads::clear_finished),
        // 左の帯が crates.io で見つけた、新しい版
        "update" => {
            let (Some(crate_version), Some(cef)) = (query_value(query, "crate"), query_value(query, "cef")) else {
                return missing("crate・cef");
            };
            if !update::found(&crate_version, &cef) {
                return Reply::error(400, "版の形が違います");
            }
            state::broadcast();
        }
        "update/dismiss" => {
            update::dismiss();
            ui_thread::post(window::close_popover);
        }
        // ホームの世界観の中身(home/ から、そのつど読む)
        "home" => return Reply::json(home::info_json()),
        // ---- 画面分割(P-15) ----
        "split" => {
            let Some(tab) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::split_with(tab));
        }
        "unsplit" => ui_thread::post(tabs::unsplit),
        // ---- ワークスペース(P-14) ----
        "workspace/switch" => {
            let Some(ws) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::switch_workspace(ws));
        }
        "workspace/new" => ui_thread::post(|| {
            tabs::create_workspace();
        }),
        "workspace/rename" => {
            let (Some(ws), Some(name)) = (id(query, "id"), query_value(query, "name")) else {
                return missing("id・name");
            };
            ui_thread::post(move || tabs::rename_workspace(ws, &name));
        }
        "workspace/color" => {
            let (Some(ws), Some(color)) = (id(query, "id"), query_value(query, "color")) else {
                return missing("id・color");
            };
            ui_thread::post(move || tabs::recolor_workspace(ws, &color));
        }
        "workspace/delete" => {
            let Some(ws) = id(query, "id") else { return missing("id") };
            ui_thread::post(move || tabs::delete_workspace(ws));
        }
        // タブに属さない画面(name=workspaces)を出す。name=none でやめる
        "screen" => {
            let name = query_value(query, "name").unwrap_or_default();
            let screen = match name.as_str() {
                "none" => None,
                other => match Screen::parse(other) {
                    Some(screen) => Some(screen),
                    None => return Reply::error(400, "name が違います"),
                },
            };
            ui_thread::post(move || tabs::set_screen(screen));
        }
        // 窓のボタン(minimize・maximize・close)
        "window" => {
            let Some(op) = query_value(query, "op") else {
                return Reply::error(400, "op がありません");
            };
            ui_thread::post(move || window::window_op(&op));
        }
        _ => return Reply::error(404, "知らない依頼です"),
    }
    Reply::json("{}".to_string())
}

/// 依頼の本文(POST)のバイト。無ければ空
fn body_of(request: &Request) -> Vec<u8> {
    let Some(post) = request.post_data() else { return Vec::new() };
    // 受け取る数は、渡す Vec の長さで決まるので、数だけ空の場所を用意する
    let mut elements = vec![None; post.element_count()];
    post.elements(Some(&mut elements));
    let mut body = Vec::new();
    for element in elements.into_iter().flatten() {
        let size = element.bytes_count();
        if size == 0 {
            continue;
        }
        let start = body.len();
        body.resize(start + size, 0);
        let read = element.bytes(size, body[start..].as_mut_ptr());
        body.truncate(start + read);
    }
    body
}

/// app://ui/... のURLから、返す中身を決める。body は依頼の本文(POST のときだけ)
fn route(url: &str, body: Option<Vec<u8>>) -> Reply {
    let prefix = format!("{SCHEME}://{UI_HOST}/");
    let Some(rest) = url.strip_prefix(&prefix) else {
        return Reply::error(404, "見つかりません");
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split('#').next().unwrap_or("");

    // 設定画面で選んだ、ホームの自分の絵(本文が絵のバイト)
    if path == "ipc/home/picture" {
        return match home::save_picture(&body.unwrap_or_default()) {
            Ok(()) => Reply::json("{}".to_string()),
            Err(message) => Reply::error(400, message),
        };
    }
    if let Some(command) = path.strip_prefix("ipc/") {
        return handle_ipc(command, query);
    }
    // ホームの自分の絵(プロフィールのフォルダの home/ から)
    if path == "home/picture" {
        return match home::picture() {
            Some((mime, body)) => Reply::ok(mime, body),
            None => Reply::error(404, "絵がありません"),
        };
    }

    let path = if path.is_empty() { "top.html" } else { path };
    match UiAssets::get(path) {
        Some(file) => Reply::ok(mime_of(path), file.data.into_owned()),
        None => Reply::error(404, "見つかりません"),
    }
}

wrap_scheme_handler_factory! {
    pub struct UiSchemeHandlerFactory;

    impl SchemeHandlerFactory {
        fn create(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _scheme_name: Option<&CefString>,
            request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let request = request?;
            let url = CefString::from(&request.url()).to_string();
            let post = CefString::from(&request.method()).to_string() == "POST";
            // 裏側への依頼は、自分の画面(app://ui/)を出しているフレームからだけ受ける。
            // 画面用のブラウザに外のサイトが出てしまったときの、2つ目の守り(1つ目は client.rs の on_before_browse)
            let from_ui = frame.is_some_and(|f| is_ui_url(&CefString::from(&f.url()).to_string()));
            let ipc = url.strip_prefix("app://ui/").is_some_and(|path| path.starts_with("ipc/"));
            let reply = if ipc && !from_ui {
                Reply::error(403, "画面のほかからの依頼は受けません")
            } else {
                route(&url, post.then(|| body_of(request)))
            };
            Some(UiResourceHandler::new(
                Arc::new(reply.body),
                reply.mime,
                reply.status,
                Arc::new(Mutex::new(0)),
            ))
        }
    }
}

wrap_resource_handler! {
    struct UiResourceHandler {
        body: Arc<Vec<u8>>,
        mime: &'static str,
        status: i32,
        offset: Arc<Mutex<usize>>,
    }

    impl ResourceHandler {
        fn open(
            &self,
            _request: Option<&mut Request>,
            handle_request: Option<&mut ::std::os::raw::c_int>,
            _callback: Option<&mut Callback>,
        ) -> ::std::os::raw::c_int {
            // 中身はもう手元にあるので、すぐに返す
            if let Some(handle_request) = handle_request {
                *handle_request = 1;
            }
            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            if let Some(response) = response {
                response.set_status(self.status);
                response.set_mime_type(Some(&CefString::from(self.mime)));
            }
            if let Some(response_length) = response_length {
                *response_length = self.body.len() as i64;
            }
        }

        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: ::std::os::raw::c_int,
            bytes_read: Option<&mut ::std::os::raw::c_int>,
            _callback: Option<&mut ResourceReadCallback>,
        ) -> ::std::os::raw::c_int {
            let mut offset = self.offset.lock().expect("読み出しの位置をロックできませんでした");
            let remaining = self.body.len().saturating_sub(*offset);
            let count = remaining.min(bytes_to_read.max(0) as usize);
            if count > 0 && !data_out.is_null() {
                // SAFETY: CEFが bytes_to_read バイト分の書き込み先を渡す
                unsafe {
                    std::ptr::copy_nonoverlapping(self.body.as_ptr().add(*offset), data_out, count);
                }
                *offset += count;
            }
            if let Some(bytes_read) = bytes_read {
                *bytes_read = count as _;
            }
            // 0を返すと、読み終わり
            (count > 0) as _
        }
    }
}
