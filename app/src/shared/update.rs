//! 更新の知らせ(P-21。設計書「更新の知らせ」)。
//!
//! crates.io への問い合わせは、左の帯の画面が、起動したときと24時間ごとに行う(crates.io は、どこからの
//! 問い合わせにも答える CORS の作りなので、画面から直接聞ける)。新しい版があれば update?cef=&crate= を送り、
//! ここで形を確かめて持つ。左の帯の「更新があります」と、メニューの窓の部品(update)が、これを出す。
//! 「あとで」で、この起動の間は出さない。
//!
//! ロックの順: state.rs は、状態のロックを持ったまま json を呼ぶ。ここからは state を呼ばない。

use serde_json::{Value, json};
use std::sync::Mutex;

struct Found {
    /// 新しい cef クレートの版(158.1.0 の形)
    crate_version: String,
    /// その版の CEF の版(158.0.7 の形)
    cef: String,
    dismissed: bool,
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);

/// 数と点だけの版か(158.0.7 の形。長すぎるものは断る)
fn is_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// 画面が見つけた新しい版を持つ。形が違えば false
pub fn found(crate_version: &str, cef: &str) -> bool {
    if !is_version(crate_version) || !is_version(cef) {
        return false;
    }
    let mut guard = FOUND.lock().expect("更新の知らせをロックできませんでした");
    // 同じ版を見つけ直したときは、「あとで」を保つ
    let dismissed = guard.as_ref().is_some_and(|f| f.cef == cef && f.dismissed);
    *guard = Some(Found { crate_version: crate_version.to_string(), cef: cef.to_string(), dismissed });
    true
}

/// 「あとで」: この起動の間は出さない
pub fn dismiss() {
    if let Some(found) = FOUND.lock().expect("更新の知らせをロックできませんでした").as_mut() {
        found.dismissed = true;
    }
}

/// 画面に送る形(ui/src/common/types.ts の UpdateState)。出すものが無ければ null
pub fn json() -> Value {
    let guard = FOUND.lock().expect("更新の知らせをロックできませんでした");
    match guard.as_ref() {
        Some(f) if !f.dismissed => json!({ "crate": f.crate_version, "cef": f.cef }),
        _ => Value::Null,
    }
}
