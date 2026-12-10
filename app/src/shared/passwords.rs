//! パスワード(P-11。設計書「パスワード」)。
//!
//! - パスワードそのものは、OSの鍵の保管場所(Windowsの資格情報マネージャー・Macのキーチェーン)にだけ置く。
//!   項目名は「Nocta: <サイト> <ユーザー名>」。SQLite の passwords には、サイトとユーザー名と
//!   「このサイトでは保存しない」の印だけを置く
//! - サイトは、Chromium が知っているフレームの URL の起点(https://example.com など)で決める。
//!   ページが名乗るものは信じない
//! - 保存: 差し込んだスクリプト(inject.rs)がログインの送信をとらえて送ってきたら、メニューの窓に
//!   「保存しますか」を出す。答えを待つあいだのパスワードは、メモリの中にだけ持つ
//! - 自動入力: 利用者が入力欄に触れたら(inject.rs)、保存済みのものを入れる。2つ以上あれば選ぶ部品を出す
//!
//! どれも UI のスレッドで扱う。
//! ロックの順: state.rs は、状態のロックを持ったまま json を呼ぶ。ここからは、自分のロックを外してから state を呼ぶ。

use super::state::{self, Popover, PopoverKind};
use super::store::{self, SavedLogin};
use super::window;
use cef::*;
use serde_json::{Value, json};
use std::sync::Mutex;

/// 受け取るユーザー名・パスワードの長さの上限
const USERNAME_MAX: usize = 256;
const PASSWORD_MAX: usize = 1024;

/// 保存したサイトとユーザー名(「保存しない」のサイトは、ユーザー名を空にして never を立てる)
static LOGINS: Mutex<Vec<SavedLogin>> = Mutex::new(Vec::new());

/// 「保存しますか」の答えを待っているもの
struct PendingSave {
    tab: u32,
    origin: String,
    username: String,
    password: String,
}

/// 2つ以上のユーザー名から選ぶのを待っているもの(選んだら、このフレームに入れる)
struct PendingFill {
    tab: u32,
    frame_id: String,
    origin: String,
    usernames: Vec<String>,
}

static PENDING_SAVE: Mutex<Option<PendingSave>> = Mutex::new(None);
static PENDING_FILL: Mutex<Option<PendingFill>> = Mutex::new(None);

/// 起動したときに、保存していた一覧を入れる
pub fn restore(saved: Vec<SavedLogin>) {
    *LOGINS.lock().expect("パスワードの一覧をロックできませんでした") = saved;
}

/// URL の起点(scheme://host[:port])。http・https でなければ None
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host).to_ascii_lowercase();
    if authority.is_empty() {
        return None;
    }
    // 既定のポートは書かない
    let authority = match (scheme.as_str(), authority.rsplit_once(':')) {
        ("https", Some((host, "443"))) | ("http", Some((host, "80"))) => host.to_string(),
        _ => authority,
    };
    Some(format!("{scheme}://{authority}"))
}

/// パスワードを保存・入力してよいページの起点。暗号化していないサイト(http)は、通信を盗み見られたり
/// 書き換えられたりするので断る。この端末の中(localhost など)だけは、外へ出ないので通す
fn login_origin(url: &str) -> Option<String> {
    let origin = origin_of(url)?;
    let Some(authority) = origin.strip_prefix("http://") else { return Some(origin) };
    // ポートを除いたホスト名([::1]:8080 の形もある)
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    local.then_some(origin)
}

/// 鍵の保管場所の項目
fn entry(origin: &str, username: &str) -> keyring::Result<keyring::Entry> {
    let name = format!("Nocta: {origin} {username}");
    // Windows は、資格情報マネージャーに出る名前(target)を「Nocta: <サイト> <ユーザー名>」にする
    #[cfg(windows)]
    return keyring::Entry::new_with_target(&name, "Nocta", username);
    // Mac は、キーチェーンの項目の名前(サービス)を「Nocta: <サイト> <ユーザー名>」、アカウントをユーザー名にする
    #[cfg(not(windows))]
    return keyring::Entry::new(&name, username);
}

fn read_password(origin: &str, username: &str) -> Option<String> {
    match entry(origin, username).and_then(|e| e.get_password()) {
        Ok(password) => Some(password),
        Err(keyring::Error::NoEntry) => None,
        Err(e) => {
            eprintln!("鍵の保管場所から読めませんでした: {e}");
            None
        }
    }
}

/// 一覧を保存する(SQLite。パスワードは入れない)
fn save_list(list: &[SavedLogin]) {
    store::save_logins(list.to_vec());
}

/// サイトで「保存しない」を選んでいるか
fn is_never(origin: &str) -> bool {
    LOGINS.lock().expect("パスワードの一覧をロックできませんでした").iter().any(|l| l.never && l.origin == origin)
}

/// サイトに保存したユーザー名
fn usernames_of(origin: &str) -> Vec<String> {
    LOGINS
        .lock()
        .expect("パスワードの一覧をロックできませんでした")
        .iter()
        .filter(|l| !l.never && l.origin == origin)
        .map(|l| l.username.clone())
        .collect()
}

/// ページの場所の左上(URL欄の下)に部品を出す
fn show(kind: PopoverKind, tab: u32) {
    state::set_popover(Some(Popover { kind, x: state::side_width() + 8, y: window::TOP_HEIGHT, tab }));
}

/// 尋ねる部品(許可・パスワード)を出しているか。出しているときは、新しく出さない
fn busy() -> bool {
    state::popover().is_some_and(|p| {
        matches!(p.kind, PopoverKind::Permission | PopoverKind::PasswordSave | PopoverKind::PasswordPick)
    })
}

// ---- 保存 ----

/// ログインの送信をとらえたとき(差し込んだスクリプトから)。text は {"u":ユーザー名,"p":パスワード}
pub fn on_login(tab: u32, frame_url: &str, text: &str) {
    let Some(origin) = login_origin(frame_url) else { return };
    let Ok(value) = serde_json::from_str::<Value>(text) else { return };
    let username = value.get("u").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let password = value.get("p").and_then(Value::as_str).unwrap_or_default().to_string();
    if password.is_empty() || password.len() > PASSWORD_MAX || username.len() > USERNAME_MAX || tab == 0 {
        return;
    }
    if is_never(&origin) {
        return;
    }
    // 同じものを保存済みなら、尋ねない
    if usernames_of(&origin).contains(&username) && read_password(&origin, &username).as_deref() == Some(&password) {
        return;
    }
    if busy() {
        return;
    }
    *PENDING_SAVE.lock().expect("保存の待ちをロックできませんでした") =
        Some(PendingSave { tab, origin, username, password });
    show(PopoverKind::PasswordSave, tab);
}

/// 「保存しますか」に答えたとき(save・skip・never)。部品も閉じる
pub fn answer_save(choice: &str) {
    let pending = PENDING_SAVE.lock().expect("保存の待ちをロックできませんでした").take();
    if let Some(p) = pending {
        match choice {
            "save" => match entry(&p.origin, &p.username).and_then(|e| e.set_password(&p.password)) {
                Ok(()) => {
                    let list = {
                        let mut logins = LOGINS.lock().expect("パスワードの一覧をロックできませんでした");
                        if !logins.iter().any(|l| !l.never && l.origin == p.origin && l.username == p.username) {
                            logins.push(SavedLogin { origin: p.origin, username: p.username, never: false });
                        }
                        logins.clone()
                    };
                    save_list(&list);
                }
                Err(e) => eprintln!("鍵の保管場所に保存できませんでした: {e}"),
            },
            "never" => {
                let list = {
                    let mut logins = LOGINS.lock().expect("パスワードの一覧をロックできませんでした");
                    logins.push(SavedLogin { origin: p.origin, username: String::new(), never: true });
                    logins.clone()
                };
                save_list(&list);
            }
            _ => {}
        }
    }
    window::close_popover();
}

// ---- 自動入力 ----

/// 入力欄に触れたとき(差し込んだスクリプトから)。保存済みなら入れる。2つ以上なら選ぶ部品を出す
pub fn on_fill_request(tab: u32, frame: &mut Frame) {
    let Some(origin) = login_origin(&CefString::from(&frame.url()).to_string()) else { return };
    let usernames = usernames_of(&origin);
    match usernames.len() {
        0 => {}
        1 => fill(frame, &origin, &usernames[0]),
        _ => {
            if busy() || tab == 0 {
                return;
            }
            let frame_id = CefString::from(&frame.identifier()).to_string();
            *PENDING_FILL.lock().expect("入力の待ちをロックできませんでした") =
                Some(PendingFill { tab, frame_id, origin, usernames });
            show(PopoverKind::PasswordPick, tab);
        }
    }
}

/// 選ぶ部品で、ユーザー名を選んだとき。部品も閉じる
pub fn answer_pick(username: &str) {
    let pending = PENDING_FILL.lock().expect("入力の待ちをロックできませんでした").take();
    window::close_popover();
    let Some(p) = pending else { return };
    if !p.usernames.iter().any(|u| u == username) {
        return;
    }
    let frame = state::tab_browser(p.tab).and_then(|b| b.frame_by_identifier(Some(&CefString::from(p.frame_id.as_str()))));
    let Some(mut frame) = frame else { return };
    // 選んでいるあいだに、別のサイトへ移っていたら入れない
    if origin_of(&CefString::from(&frame.url()).to_string()).as_deref() != Some(p.origin.as_str()) {
        return;
    }
    fill(&mut frame, &p.origin, username);
}

/// フレームの、いま触れているログインの欄に、ユーザー名とパスワードを入れる
fn fill(frame: &mut Frame, origin: &str, username: &str) {
    let Some(password) = read_password(origin, username) else { return };
    // 値は JSON の文字列にして渡す(引用符などで、スクリプトが壊れないように)
    let code = format!(
        "(function (o, u, p) {{\
           'use strict';\
           if (location.origin !== o) return;\
           const active = document.activeElement;\
           const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;\
           const put = (el, v) => {{ if (!el || el.value === v) return; setter.call(el, v);\
             el.dispatchEvent(new Event('input', {{ bubbles: true }}));\
             el.dispatchEvent(new Event('change', {{ bubbles: true }})); }};\
           /* フォームの送り先が、別のサイトでないか。要素の名前(name=action など)で見かけの値を変えられないよう、\
              属性を、もとの関数で直に読む */\
           const attr = (el, name) => Element.prototype.getAttribute.call(el, name);\
           const home = (target) => {{ if (!target) return true;\
             try {{ const url = new URL(target, active.baseURI); return url.protocol === 'javascript:' || url.origin === o; }}\
             catch {{ return false; }} }};\
           const sendsHome = (el) => !el.form || (home(attr(el.form, 'action')) &&\
             [...Document.prototype.querySelectorAll.call(document, '[formaction]')]\
               .every((button) => button.form !== el.form || home(attr(button, 'formaction'))));\
           const shown = (el) => el.type !== 'hidden' && !el.disabled && el.getClientRects().length > 0;\
           if (!(active instanceof HTMLInputElement)) return;\
           if (!sendsHome(active)) return;\
           const root = active.form || document;\
           const inputs = [...root.querySelectorAll('input')].filter(shown);\
           const pw = active.type === 'password' ? active : inputs.find((el) => el.type === 'password');\
           const userLike = (el) => ['text', 'email', 'tel', ''].includes(el.type) || el.autocomplete === 'username';\
           const before = pw ? inputs.slice(0, inputs.indexOf(pw)) : inputs;\
           const user = active.type !== 'password' && userLike(active) ? active : before.filter(userLike).pop();\
           if (u) put(user, u);\
           put(pw, p);\
         }})({}, {}, {});",
        // 頼まれてから届くまでに別のサイトへ移っていたら、入れない
        serde_json::Value::String(origin.to_string()),
        serde_json::Value::String(username.to_string()),
        serde_json::Value::String(password),
    );
    frame.execute_java_script(Some(&CefString::from(code.as_str())), None, 0);
}

// ---- 部品を閉じた・タブを閉じた ----

/// 尋ねる部品を、選ばずに閉じたとき(外を押した・Esc)。保存しない・入れない
pub fn on_popover_closed(kind: PopoverKind) {
    match kind {
        PopoverKind::PasswordSave => {
            PENDING_SAVE.lock().expect("保存の待ちをロックできませんでした").take();
        }
        PopoverKind::PasswordPick => {
            PENDING_FILL.lock().expect("入力の待ちをロックできませんでした").take();
        }
        _ => {}
    }
}

/// タブを閉じたとき。そのタブの待ちを捨てる
pub fn on_tab_closed(tab: u32) {
    let save = PENDING_SAVE.lock().expect("保存の待ちをロックできませんでした").take_if(|p| p.tab == tab).is_some();
    let fill = PENDING_FILL.lock().expect("入力の待ちをロックできませんでした").take_if(|p| p.tab == tab).is_some();
    if save || fill {
        window::close_popover();
    }
}

// ---- 設定画面の一覧 ----

/// 一覧から消す。保存したものなら、鍵の保管場所からも消す
pub fn delete(origin: &str, username: &str, never: bool) {
    if !never {
        match entry(origin, username).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => {
                eprintln!("鍵の保管場所から消せませんでした: {e}");
                return;
            }
        }
    }
    let list = {
        let mut logins = LOGINS.lock().expect("パスワードの一覧をロックできませんでした");
        logins.retain(|l| !(l.origin == origin && l.username == username && l.never == never));
        logins.clone()
    };
    save_list(&list);
}

/// 設定画面の一覧(ui/src/common/types.ts の SavedLogin。パスワードは入れない)
pub fn json() -> Value {
    let mut list = LOGINS.lock().expect("パスワードの一覧をロックできませんでした").clone();
    list.sort_by(|a, b| (&a.origin, a.never, &a.username).cmp(&(&b.origin, b.never, &b.username)));
    Value::Array(
        list.iter().map(|l| json!({ "origin": l.origin, "username": l.username, "never": l.never })).collect(),
    )
}

/// 尋ねる部品の中身(ui/src/common/types.ts の PasswordPrompt)。待ちが無ければ null
pub fn prompt_json() -> Value {
    if let Some(p) = PENDING_SAVE.lock().expect("保存の待ちをロックできませんでした").as_ref() {
        return json!({ "kind": "save", "origin": p.origin, "usernames": [p.username] });
    }
    if let Some(p) = PENDING_FILL.lock().expect("入力の待ちをロックできませんでした").as_ref() {
        return json!({ "kind": "pick", "origin": p.origin, "usernames": p.usernames });
    }
    Value::Null
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 起点を取り出す() {
        assert_eq!(origin_of("https://Example.com/login?a=1").as_deref(), Some("https://example.com"));
        assert_eq!(origin_of("https://example.com:443/").as_deref(), Some("https://example.com"));
        assert_eq!(origin_of("http://example.com:8080/").as_deref(), Some("http://example.com:8080"));
        assert_eq!(origin_of("https://user@example.com/").as_deref(), Some("https://example.com"));
        assert_eq!(origin_of("about:blank"), None);
        assert_eq!(origin_of("file:///C:/a.html"), None);
    }

    #[test]
    fn 暗号化していないサイトは断る() {
        assert_eq!(login_origin("https://example.com/").as_deref(), Some("https://example.com"));
        assert_eq!(login_origin("http://example.com/"), None);
        assert_eq!(login_origin("http://192.168.0.1/"), None);
        assert_eq!(login_origin("http://localhost.example.com/"), None);
        assert_eq!(login_origin("http://127.0.0.1.example.com/"), None);
        assert_eq!(login_origin("http://localhost:5173/").as_deref(), Some("http://localhost:5173"));
        assert_eq!(login_origin("http://app.localhost/").as_deref(), Some("http://app.localhost"));
        assert_eq!(login_origin("http://127.0.0.1:8099/").as_deref(), Some("http://127.0.0.1:8099"));
        assert_eq!(login_origin("http://[::1]:8099/").as_deref(), Some("http://[::1]:8099"));
    }
}
