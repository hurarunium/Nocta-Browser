//! 履歴(設計書「保存」。P-04)。見たページの記録・一覧・1件とまとめての削除。
//! 表(store.rs の history)がすべてを持ち、メモリには一覧に出す新しい分(HISTORY_LOADED 件)だけを持つ。
//!
//! 記録するのは、ページの場所が変わったとき(on_address_change。リンク・URL欄・戻る/進むなど)。
//! 次のときは記録しない:
//! - http・https でないページ(空白のページなど)
//! - タブが最後に記録したURLと同じ(再読み込み・眠らせたタブを起こしたとき・起動し直して開いたとき)
//!
//! タイトルは、開いた時点ではまだ前のページのものなので、空で記録し、タイトルが届いたら書き換える。
//!
//! 同じページの中でURLだけが変わったとき(history.replaceState など。Google の検索結果は、表示のあとに
//! &sei=… を足す)は、記録してから SAME_PAGE_WINDOW の間なら、新しく足さずに前の記録のURLを書き換える。
//! 新しいページか同じページの中かは、on_load_start(新しいページのときだけ来る)の数で見分ける。
//! 間をおいた同じページの中の移動(動画のサイトで次の動画へ移るなど)は、別の記録として足す。

use super::state;
use super::store::{self, HISTORY_LOADED, HistoryEntry};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

struct History {
    /// 新しい順
    recent: VecDeque<HistoryEntry>,
    last_id: i64,
}

static HISTORY: Mutex<History> = Mutex::new(History { recent: VecDeque::new(), last_id: 0 });

/// タイトルの長さの上限(文字数)
const TITLE_MAX: usize = 300;

fn with<T>(f: impl FnOnce(&mut History) -> T) -> T {
    f(&mut HISTORY.lock().expect("履歴をロックできませんでした"))
}

/// 起動したときに、保存していた新しい分を入れる
pub fn restore(recent: Vec<HistoryEntry>, last_id: i64) {
    with(|h| {
        h.recent = recent.into();
        h.last_id = last_id;
    });
}

fn recordable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// 同じページの中のURLの書き換えを、前の記録にまとめる間(ミリ秒)
const SAME_PAGE_WINDOW: i64 = 3_000;

/// タブで新しいページを読み込み始めたとき(client.rs の on_load_start から)
pub fn on_load_start(tab: u32) {
    state::with_model(|m| {
        if let Some(t) = m.tab_mut(tab) {
            t.documents = t.documents.wrapping_add(1);
        }
    });
}

fn now_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// タブのページの場所が変わったとき(client.rs の on_address_change から。タブの url を変える前に呼ぶ)
pub fn on_address(tab: u32, url: &str) {
    if !recordable(url) {
        // 記録しないページへ移ったら、前の履歴のタイトルを、このページのタイトルで書き換えないようにする
        state::with_model(|m| {
            if let Some(t) = m.tab_mut(tab) {
                t.recorded_url.clear();
                t.history_entry = 0;
            }
        });
        return;
    }
    // 記録する(Some)なら、同じページの中の書き換えとして前の記録をまとめる候補の番号(無ければ0)
    let record = state::with_model(|m| {
        let t = m.tab_mut(tab)?;
        if t.recorded_url == url {
            return None;
        }
        t.recorded_url = url.to_string();
        let same_page = t.history_entry != 0 && t.documents == t.history_document;
        t.history_document = t.documents;
        Some(if same_page { t.history_entry } else { 0 })
    });
    let Some(previous) = record else { return };
    let now = now_millis();
    if previous != 0 {
        let merged = with(|h| {
            let e = h.recent.iter_mut().find(|e| e.id == previous && now - e.time < SAME_PAGE_WINDOW)?;
            e.url = url.to_string();
            Some(())
        });
        if merged.is_some() {
            store::set_history_url(previous, url);
            return;
        }
    }
    let entry = with(|h| {
        h.last_id += 1;
        let entry = HistoryEntry { id: h.last_id, url: url.to_string(), title: String::new(), time: now };
        h.recent.push_front(entry.clone());
        h.recent.truncate(HISTORY_LOADED);
        entry
    });
    let id = entry.id;
    store::add_history(entry);
    state::with_model(|m| {
        if let Some(t) = m.tab_mut(tab) {
            t.history_entry = id;
        }
    });
}

/// タブのページのタイトルが変わったとき(client.rs の on_title_change から)。
/// そのタブが最後に記録した履歴のタイトルを書き換える
pub fn on_title(tab: u32, title: &str) {
    let Some(id) = state::with_model(|m| m.tab(tab).map(|t| t.history_entry)).filter(|id| *id != 0) else {
        return;
    };
    let title: String = title.chars().take(TITLE_MAX).collect();
    let changed = with(|h| {
        let e = h.recent.iter_mut().find(|e| e.id == id)?;
        if e.title == title {
            return None;
        }
        e.title = title.clone();
        Some(())
    });
    // 一覧から外れていても(消した・古くなった)、表のほうは書き換える。消したものは、書き換えても何も起きない
    if changed.is_some() || with(|h| !h.recent.iter().any(|e| e.id == id)) {
        store::set_history_title(id, &title);
    }
}

/// 1件消す
pub fn delete(id: i64) {
    with(|h| h.recent.retain(|e| e.id != id));
    store::delete_history(id);
    state::broadcast();
}

/// すべて消す
pub fn clear() {
    with(|h| h.recent.clear());
    store::clear_history();
    state::broadcast();
}

/// 画面に送る一覧(ui/src/common/types.ts の HistoryEntry)
pub fn json() -> serde_json::Value {
    with(|h| {
        h.recent.iter().map(|e| json!({ "id": e.id, "url": e.url, "title": e.title, "time": e.time })).collect()
    })
}
