//! 終了の手順。閉じる前に、書きかけのあるページ(beforeunload で「離れますか」を尋ねるページ)に1つずつ確かめる。
//!
//! 終了を取り消したときに、そのまま使い続けられるよう、すべてのページの答えがそろうまでは、何も閉じない。
//! 1. 窓を閉じる依頼が来たら(window.rs の can_close)、ページに1つずつ close_browser(0) を頼む
//! 2. 閉じてよいページは do_close が呼ばれる(client.rs)。そこで1を返して、まだ閉じずに「よい」とだけ覚え、次のページへ進む
//! 3. すべてのページが「よい」なら、窓を本当に閉じる(このときは、もう尋ねない)
//! 4. 「離れますか」を取り消されたら、終了をやめる(cancel)。CEF は取り消しを直接は知らせないので、次で見分ける
//!    - Mac: Chromium が NSApp の cancelTerminate: を呼ぶ(mac.rs)
//!    - 両OS: 尋ねる窓が閉じた知らせ(on_dialog_closed)のあと、しばらく待っても do_close が来ない。
//!      ただし CEF 158.0.7 の Mac では、この知らせは来ない(12/10)
//!    - 両OS: タブを閉じた・ワークスペースを消した(尋ねている間は操作できないので、取り消したあとと分かる)

use super::sleep;
use super::state;
use super::tabs;
use super::ui_thread;
use super::window;
use cef::*;
use std::sync::Mutex;

/// 尋ねる窓が閉じてから、取り消されたとみなすまでの時間。
/// 「離れる」と答えたページは、後片付け(unload。長くて0.5秒ほど)のあとで do_close が来る
const CANCEL_AFTER_MS: i64 = 2000;

#[derive(Default)]
struct Asking {
    /// 何回目の終了の依頼か(前の依頼の待ちを、次の依頼に効かせないため)
    serial: u32,
    active: bool,
    /// いま尋ねているブラウザの番号
    current: Option<i32>,
    /// 閉じてよいと分かったブラウザの番号
    accepted: Vec<i32>,
}

static ASKING: Mutex<Asking> =
    Mutex::new(Asking { serial: 0, active: false, current: None, accepted: Vec::new() });

/// ASKING を触る。中で CEF の関数を呼ばないこと
fn with_asking<T>(f: impl FnOnce(&mut Asking) -> T) -> T {
    f(&mut ASKING.lock().expect("終了の状態をロックできませんでした"))
}

/// 終了してよいかを、ページに(はじめから)尋ね始める。
/// もう尋ねる窓が出ているページに重ねて頼んでも、Chromium は2つ目の窓を出さない
pub fn begin() {
    with_asking(|asking| {
        *asking = Asking { serial: asking.serial + 1, active: true, ..Asking::default() };
    });
    tabs::forget_asking();
    tabs::forget_deleting();
    sleep::forget_all();
    ui_thread::post(advance);
}

/// 終了を取りやめる
pub fn cancel() {
    with_asking(|asking| *asking = Asking { serial: asking.serial, ..Asking::default() });
}

/// 次のページに尋ねる。残っていなければ、窓を閉じる
fn advance() {
    if !with_asking(|asking| asking.active) {
        return;
    }
    let pages = state::page_browsers();
    let next = with_asking(|asking| {
        let next = pages.into_iter().find(|page| !asking.accepted.contains(&page.identifier()));
        asking.current = next.as_ref().map(|page| page.identifier());
        next
    });
    match next {
        Some(page) => {
            if let Some(host) = page.host() {
                host.close_browser(0);
            }
        }
        None => {
            with_asking(|asking| asking.active = false);
            state::set_closing();
            window::close();
        }
    }
}

/// ページが「閉じてよい」と答えたとき(do_close)と、尋ねている間に閉じ終わったとき(on_before_close)
pub fn on_page_accepted(browser: &Browser) {
    let id = browser.identifier();
    let advancing = with_asking(|asking| {
        if !asking.active || asking.accepted.contains(&id) {
            return false;
        }
        asking.accepted.push(id);
        asking.current == Some(id)
    });
    if advancing {
        // 通知の中で次を閉じず、あとで進める
        ui_thread::post(advance);
    }
}

/// 「離れますか」の窓が出るとき。終了の途中で尋ねているページなら true
pub fn on_dialog_opened(browser: &Browser) -> bool {
    let id = browser.identifier();
    with_asking(|asking| asking.active && asking.current == Some(id))
}

/// 「離れますか」の窓が閉じたとき。しばらく待っても「閉じてよい」にならなければ、終了をやめる
pub fn on_dialog_closed(browser: &Browser) {
    let id = browser.identifier();
    let serial = with_asking(|asking| {
        (asking.active && asking.current == Some(id)).then_some(asking.serial)
    });
    let Some(serial) = serial else { return };
    ui_thread::post_delayed(CANCEL_AFTER_MS, move || {
        with_asking(|asking| {
            if asking.active && asking.serial == serial && !asking.accepted.contains(&id) {
                *asking = Asking { serial, ..Asking::default() };
            }
        });
    });
}
