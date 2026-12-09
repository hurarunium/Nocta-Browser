//! ブックマーク(設計書「保存」。P-03)。登録・一覧・削除。
//! 一覧の正本はここ(メモリの中)で、変えるたびに store.rs へまるごと保存を頼む。
//! 並びは、新しく入れたものが上(完成図と同じ)。同じURLは1つだけ。

use super::state::{self, TabView};
use super::store::{self, SavedBookmark};
use serde_json::json;
use std::sync::Mutex;

/// ブックマーク1つ。番号は起動している間だけのもの(画面から消すときに使う)
#[derive(Clone, Debug)]
struct Bookmark {
    id: u32,
    url: String,
    title: String,
}

struct Bookmarks {
    list: Vec<Bookmark>,
    next_id: u32,
}

static BOOKMARKS: Mutex<Bookmarks> = Mutex::new(Bookmarks { list: Vec::new(), next_id: 0 });

/// タイトルの長さの上限(文字数)
const TITLE_MAX: usize = 300;

fn with<T>(f: impl FnOnce(&mut Bookmarks) -> T) -> T {
    f(&mut BOOKMARKS.lock().expect("ブックマークをロックできませんでした"))
}

fn alloc(b: &mut Bookmarks, url: String, title: String) -> Bookmark {
    b.next_id += 1;
    Bookmark { id: b.next_id, url, title }
}

fn save(b: &Bookmarks) {
    store::save_bookmarks(b.list.iter().map(|x| SavedBookmark { url: x.url.clone(), title: x.title.clone() }).collect());
}

/// 起動したときに、保存していた一覧を入れる
pub fn restore(saved: Vec<SavedBookmark>) {
    with(|b| {
        for s in saved {
            let mark = alloc(b, s.url, s.title);
            b.list.push(mark);
        }
    });
}

/// ブックマークに入れてよいURLか(Webのページだけ。空白のページ・画面は入れない)
fn bookmarkable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file://")
}

/// タブのページを、ブックマークに入れる・外す(上の帯の星・タブの右クリックのメニュー)。
/// tab が 0 なら、いまのタブ。Webのページでないタブは何もしない
pub fn toggle(tab: u32) {
    let target = state::with_model(|m| {
        let id = if tab == 0 { m.active_tab_id()? } else { tab };
        let t = m.tab(id)?;
        (t.view == TabView::Web && bookmarkable(&t.url)).then(|| (t.url.clone(), t.title.clone()))
    });
    let Some((url, title)) = target else { return };
    with(|b| {
        if let Some(at) = b.list.iter().position(|x| x.url == url) {
            b.list.remove(at);
        } else {
            let title: String = if title.is_empty() { url.clone() } else { title.chars().take(TITLE_MAX).collect() };
            let mark = alloc(b, url, title);
            b.list.insert(0, mark);
        }
        save(b);
    });
    state::broadcast();
}

/// 一覧から1つ消す
pub fn delete(id: u32) {
    let removed = with(|b| {
        let at = b.list.iter().position(|x| x.id == id)?;
        b.list.remove(at);
        save(b);
        Some(())
    });
    if removed.is_some() {
        state::broadcast();
    }
}

/// 画面に送る一覧(ui/src/common/types.ts の Bookmark)
pub fn json() -> serde_json::Value {
    with(|b| b.list.iter().map(|x| json!({ "id": x.id, "url": x.url, "title": x.title })).collect())
}
