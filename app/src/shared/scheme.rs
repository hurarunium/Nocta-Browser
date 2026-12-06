//! app://ui/ の中身を返す仕組み。画面用のブラウザの通信の文脈(RequestContext)にだけ登録する。
//! ページ用のブラウザの文脈には登録しないので、普通のWebページからは app:// に届かない(設計書「画面と裏側のやり取り」)。
//!
//! - app://ui/index.html などは、ui/dist の中身(ビルドのときに埋め込む)を返す
//! - app://ui/ipc/... は、画面から裏側への依頼(行き)として扱う

use super::state;
use cef::*;
use rust_embed::RustEmbed;
use std::sync::{Arc, Mutex};

pub const SCHEME: &str = "app";
pub const UI_HOST: &str = "ui";
pub const UI_URL: &str = "app://ui/index.html";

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
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

/// URLのクエリから、値を取り出す(%xx を戻す)
pub(super) fn query_value(query: &str, key: &str) -> Option<String> {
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

/// 画面から裏側への依頼を処理する(行き)
fn handle_ipc(command: &str, query: &str) -> Reply {
    match command {
        "navigate" => {
            let Some(url) = query_value(query, "url") else {
                return Reply::error(400, "url がありません");
            };
            // Phase 0では http(s) だけを開く
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Reply::error(400, "http(s) のURLだけを開けます");
            }
            let Some(frame) = state::page_browser().and_then(|page| page.main_frame()) else {
                return Reply::error(503, "ページ用のブラウザがまだありません");
            };
            frame.load_url(Some(&CefString::from(url.as_str())));
            Reply::json("{}".to_string())
        }
        "state" => Reply::json(state::page_state_json()),
        _ => Reply::error(404, "知らない依頼です"),
    }
}

/// app://ui/... のURLから、返す中身を決める
fn route(url: &str) -> Reply {
    let prefix = format!("{SCHEME}://{UI_HOST}/");
    let Some(rest) = url.strip_prefix(&prefix) else {
        return Reply::error(404, "見つかりません");
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split('#').next().unwrap_or("");

    // Phase 1 の試作の依頼(proto.rs)
    if let Some(command) = path.strip_prefix("ipc/proto/") {
        return match super::proto::handle_ipc(command, query) {
            Ok(()) => Reply::json("{}".to_string()),
            Err(message) => Reply::error(400, message),
        };
    }
    if let Some(command) = path.strip_prefix("ipc/") {
        return handle_ipc(command, query);
    }

    let path = if path.is_empty() { "index.html" } else { path };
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
            _frame: Option<&mut Frame>,
            _scheme_name: Option<&CefString>,
            request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let url = CefString::from(&request?.url()).to_string();
            let reply = route(&url);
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
