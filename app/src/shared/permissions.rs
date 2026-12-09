//! ページからの許可(カメラ・マイク・通知・位置情報など。P-18。設計書の補足 browser-design-phase5-20261209)。
//!
//! - 設定が「すべて断る」なら、すぐ断る
//! - 「毎回たずねる」なら、メニューの窓に尋ねる部品(permission)を出す。選ばずに閉じたら、許可しない
//! - 同時に尋ねるのは1つだけで、尋ねている間に来たものは断る
//! - Chromium は答えをサイトごとに覚え、次から尋ねなくなる。「許可しない」は、その場で覚えを消す(次も尋ねる)。
//!   「許可する」は、起動している間だけ覚え(通知などが続けて使えるように)、終わるときに消す(forget_allowed)
//!
//! CEF からの知らせ(client.rs の NoctaPermissionHandler)も、画面からの答え(answer)も、UIのスレッドで扱う。
//! ロックの順: state.rs は、状態のロックを持ったまま json を呼ぶ。ここからは、ロックを外してから state を呼ぶ。

use super::settings;
use super::state::{self, Popover, PopoverKind};
use super::window;
use cef::*;
use serde_json::{Value, json};
use std::sync::Mutex;

/// 返事をする先
enum Reply {
    /// on_show_permission_prompt(通知・位置情報など)
    Prompt(PermissionPromptCallback),
    /// on_request_media_access_permission(カメラ・マイク・画面の共有)。求められた種類の印
    Media(MediaAccessCallback, u32),
}

/// 覚えを消すときの、サイトと種類
type Remembered = (String, Vec<ContentSettingTypes>);

struct Pending {
    /// CEF の番号(カメラ・マイクは番号が無いので0)
    prompt_id: u64,
    tab: u32,
    origin: String,
    /// 求められたものの名前(カメラ・通知など)
    kinds: Vec<&'static str>,
    /// 答えたあとに覚えを消す種類
    settings: Vec<ContentSettingTypes>,
    reply: Reply,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
/// 「許可する」と答えたサイトと種類(終わるときに覚えを消す)
static ALLOWED: Mutex<Vec<Remembered>> = Mutex::new(Vec::new());

fn take_pending(f: impl FnOnce(&Pending) -> bool) -> Option<Pending> {
    let mut guard = PENDING.lock().expect("許可の待ちをロックできませんでした");
    if guard.as_ref().is_some_and(f) { guard.take() } else { None }
}

/// サイトの覚えを消す(次も尋ねるように)
fn forget(origin: &str, settings: &[ContentSettingTypes]) {
    let Some(context) = request_context_get_global_context() else { return };
    let url = CefString::from(origin);
    for setting in settings {
        context.set_content_setting(Some(&url), Some(&url), *setting, ContentSettingValues::DEFAULT);
    }
}

/// 答えを返し、覚えを扱う
fn finish(pending: Pending, allow: bool) {
    reply(pending.reply, allow);
    if allow {
        ALLOWED.lock().expect("許可の覚えをロックできませんでした").push((pending.origin, pending.settings));
    } else {
        forget(&pending.origin, &pending.settings);
    }
}

/// 終わるときに、起動している間に「許可する」と答えた覚えを消す
pub fn forget_allowed() {
    let allowed = std::mem::take(&mut *ALLOWED.lock().expect("許可の覚えをロックできませんでした"));
    for (origin, settings) in allowed {
        forget(&origin, &settings);
    }
}

fn reply(reply: Reply, allow: bool) {
    match reply {
        Reply::Prompt(callback) => {
            callback.cont(if allow { PermissionRequestResult::ACCEPT } else { PermissionRequestResult::DENY });
        }
        Reply::Media(callback, requested) => callback.cont(if allow { requested } else { 0 }),
    }
}

/// 通知・位置情報などの印を、名前にする
pub fn prompt_kinds(requested: u32) -> Vec<&'static str> {
    let names: [(PermissionRequestTypes, &str); 7] = [
        (PermissionRequestTypes::CAMERA_STREAM, "カメラ"),
        (PermissionRequestTypes::CAMERA_PAN_TILT_ZOOM, "カメラの向き"),
        (PermissionRequestTypes::MIC_STREAM, "マイク"),
        (PermissionRequestTypes::NOTIFICATIONS, "通知"),
        (PermissionRequestTypes::GEOLOCATION, "位置情報"),
        (PermissionRequestTypes::CLIPBOARD, "クリップボード"),
        // 同じページから2つ目以降のファイルを落とすとき(Chromium が尋ねる)
        (PermissionRequestTypes::MULTIPLE_DOWNLOADS, "続けてのダウンロード"),
    ];
    let mut kinds: Vec<&str> =
        names.iter().filter(|(t, _)| requested & t.get_raw() as u32 != 0).map(|(_, name)| *name).collect();
    let known = names.iter().fold(0, |all, (t, _)| all | t.get_raw() as u32);
    if requested & !known != 0 {
        kinds.push("そのほかの機能");
    }
    kinds
}

/// カメラ・マイク・画面の共有の印を、名前にする
pub fn media_kinds(requested: u32) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    if requested & MediaAccessPermissionTypes::DEVICE_VIDEO_CAPTURE.get_raw() as u32 != 0 {
        kinds.push("カメラ");
    }
    if requested & MediaAccessPermissionTypes::DEVICE_AUDIO_CAPTURE.get_raw() as u32 != 0 {
        kinds.push("マイク");
    }
    let desktop = MediaAccessPermissionTypes::DESKTOP_AUDIO_CAPTURE.get_raw() as u32
        | MediaAccessPermissionTypes::DESKTOP_VIDEO_CAPTURE.get_raw() as u32;
    if requested & desktop != 0 {
        kinds.push("画面の共有");
    }
    kinds
}

/// 通知・位置情報などの印を、覚えの種類にする
fn prompt_settings(requested: u32) -> Vec<ContentSettingTypes> {
    [
        (PermissionRequestTypes::NOTIFICATIONS, ContentSettingTypes::NOTIFICATIONS),
        (PermissionRequestTypes::GEOLOCATION, ContentSettingTypes::GEOLOCATION),
        (PermissionRequestTypes::CAMERA_STREAM, ContentSettingTypes::MEDIASTREAM_CAMERA),
        (PermissionRequestTypes::MIC_STREAM, ContentSettingTypes::MEDIASTREAM_MIC),
    ]
    .into_iter()
    .filter(|(t, _)| requested & t.get_raw() as u32 != 0)
    .map(|(_, s)| s)
    .collect()
}

/// カメラ・マイクの印を、覚えの種類にする
fn media_settings(requested: u32) -> Vec<ContentSettingTypes> {
    let mut settings = Vec::new();
    if requested & MediaAccessPermissionTypes::DEVICE_VIDEO_CAPTURE.get_raw() as u32 != 0 {
        settings.push(ContentSettingTypes::MEDIASTREAM_CAMERA);
    }
    if requested & MediaAccessPermissionTypes::DEVICE_AUDIO_CAPTURE.get_raw() as u32 != 0 {
        settings.push(ContentSettingTypes::MEDIASTREAM_MIC);
    }
    settings
}

/// ページが許可を求めたとき。設定どおりに、断るか、尋ねる部品を出す
fn request(tab: u32, prompt_id: u64, origin: &str, kinds: Vec<&'static str>, settings: Vec<ContentSettingTypes>, answer: Reply) {
    if settings::get("permissions") != "ask" || tab == 0 {
        reply(answer, false);
        forget(origin, &settings);
        return;
    }
    let busy = {
        let mut guard = PENDING.lock().expect("許可の待ちをロックできませんでした");
        if guard.is_some() {
            Some(answer)
        } else {
            *guard = Some(Pending { prompt_id, tab, origin: origin.to_string(), kinds, settings, reply: answer });
            None
        }
    };
    // 尋ねている間に来たものは断る
    if let Some(answer) = busy {
        reply(answer, false);
        return;
    }
    // ページの場所の左上(URL欄の下)に出す
    state::set_popover(Some(Popover {
        kind: PopoverKind::Permission,
        x: state::side_width() + 8,
        y: window::TOP_HEIGHT,
        tab,
    }));
}

pub fn request_prompt(tab: u32, prompt_id: u64, origin: &str, requested: u32, callback: PermissionPromptCallback) {
    request(tab, prompt_id, origin, prompt_kinds(requested), prompt_settings(requested), Reply::Prompt(callback));
}

pub fn request_media(tab: u32, origin: &str, requested: u32, callback: MediaAccessCallback) {
    request(tab, 0, origin, media_kinds(requested), media_settings(requested), Reply::Media(callback, requested));
}

/// 画面で「許可する」「許可しない」を選んだとき。尋ねる部品も閉じる
pub fn answer(allow: bool) {
    if let Some(pending) = take_pending(|_| true) {
        finish(pending, allow);
    }
    window::close_popover();
}

/// 尋ねる部品を、選ばずに閉じたとき(外を押した・Esc)。許可しない
pub fn on_popover_closed() {
    if let Some(pending) = take_pending(|_| true) {
        finish(pending, false);
    }
}

/// CEF が尋ねるのをやめたとき(タブを閉じた・別のページへ移った)。部品を閉じる
pub fn on_dismissed(prompt_id: u64) {
    if take_pending(|p| p.prompt_id == prompt_id && prompt_id != 0).is_some() {
        window::close_popover();
    }
}

/// タブを閉じたとき。そのタブの待ちは、許可しない
pub fn on_tab_closed(tab: u32) {
    if let Some(pending) = take_pending(|p| p.tab == tab) {
        finish(pending, false);
        window::close_popover();
    }
}

/// 尋ねる部品に出す中身(ui/src/common/types.ts の PermissionRequest)。待ちが無ければ null
pub fn json() -> Value {
    let guard = PENDING.lock().expect("許可の待ちをロックできませんでした");
    match guard.as_ref() {
        Some(p) => json!({ "origin": p.origin, "kinds": p.kinds }),
        None => Value::Null,
    }
}
