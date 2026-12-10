//! 広告と追跡を止める(P-08・P-13。設計書「広告と追跡」)。
//!
//! - ページ用のブラウザの通信を、読み込む前(client.rs の on_before_resource_load)に、ここで判定する。
//!   EasyList・日本向けの規則(AdGuard Japanese)に当たれば広告、EasyPrivacy に当たれば追跡として止め、タブごとに数える
//! - 設定で、止めること全体と、日本向けの規則を、それぞれ切れる(settings.rs の blocking・blocking_japan)
//! - 規則は、起動したときと24時間ごとに取り、プロフィールのフォルダの filters/ に置く。
//!   取れないときは前回のものを、それも無ければビルドに同梱した版(build.rs)を使う
//! - 止めないサイト(例外)は、ページのホスト名で持ち、SQLite の site_exceptions に保存する
//! - 判定は IO のスレッドで行う。規則を読み込み終えるまでは、何も止めない
//!
//! ロックの順: state.rs は、状態のロックを持ったまま json・tab_json を呼ぶ。ここからは、
//! 自分のロックを持ったまま state を呼ばない。

use super::settings;
use super::store;
use super::ui_thread;
use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

/// 規則を取り直す間隔
const REFRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// 盾の部品に出す、止めた先のホスト名の数(タブごと)
const HOSTS_KEPT: usize = 8;

/// 規則1つ(置く名前・取る先・ビルドに同梱した版・読み解いた形の控えの名前)
struct List {
    file: &'static str,
    url: &'static str,
    bundled: &'static str,
    cache: &'static str,
}

const ADS: List = List {
    file: "easylist.txt",
    url: "https://easylist.to/easylist/easylist.txt",
    bundled: include_str!(concat!(env!("OUT_DIR"), "/easylist.txt")),
    cache: "engine-ads-2.dat",
};

const TRACKERS: List = List {
    file: "easyprivacy.txt",
    url: "https://easylist.to/easylist/easyprivacy.txt",
    bundled: include_str!(concat!(env!("OUT_DIR"), "/easyprivacy.txt")),
    cache: "engine-trackers-2.dat",
};

/// 日本向けの広告の規則(EasyList は英語圏のサイトが中心で、日本の広告はほとんど止まらない)。
/// 切り替えてすぐ効くよう、ほかと分けて読み解いておく
const JAPAN: List = List {
    file: "adguard-japanese.txt",
    url: "https://filters.adtidy.org/extension/ublock/filters/7.txt",
    bundled: include_str!(concat!(env!("OUT_DIR"), "/adguard-japanese.txt")),
    cache: "engine-japan-2.dat",
};

/// 前の版の控えの名前(選択子を確かめずに読み解いたものなので、使わずに消す)
const OLD_CACHES: [&str; 3] = ["engine-ads.dat", "engine-trackers.dat", "engine-japan.dat"];

const LISTS: [&List; 3] = [&ADS, &TRACKERS, &JAPAN];

/// 読み込んだ規則(広告・追跡・日本向けの広告)
struct Engines {
    ads: Engine,
    trackers: Engine,
    japan: Engine,
}

/// 止めるか(設定の blocking)。通信ごとに設定のロックを取らないよう、ここに写しておく
static ENABLED: AtomicBool = AtomicBool::new(true);

/// 日本向けの規則を使うか(設定の blocking_japan)
static JAPAN_ENABLED: AtomicBool = AtomicBool::new(true);

static ENGINES: RwLock<Option<Arc<Engines>>> = RwLock::new(None);

/// タブ1つで止めたもの
#[derive(Default)]
struct Blocked {
    ads: u32,
    trackers: u32,
    /// 止めた先のホスト名(はじめの HOSTS_KEPT 個。重ねない)
    hosts: Vec<String>,
}

static BLOCKED: Mutex<Option<HashMap<u32, Blocked>>> = Mutex::new(None);

/// 止めないサイト(ページのホスト名)
static EXCEPTIONS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// 数が変わったことを、画面に知らせる予約があるか(止めるたびに送らず、まとめて送る)
static NOTIFY_PENDING: AtomicBool = AtomicBool::new(false);

/// 止めたものの種類
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Ad,
    Tracker,
}

/// 保存していた例外と、読み解いた規則の控えを読み込み、規則の取り直しを、別のスレッドで始める(本体のプロセスで1回)。
/// 控えがあれば、起動してすぐ(前回のタブを開く前)から止められる
pub fn start(root: &Path, exceptions: Vec<String>) {
    *EXCEPTIONS.lock().expect("例外をロックできませんでした") = Some(exceptions.into_iter().collect());
    apply_settings();
    let dir = root.join("filters");
    for old in OLD_CACHES {
        // 無ければ何もしない
        let _ = std::fs::remove_file(dir.join(old));
    }
    let cached = load_cache(&dir);
    let spawned = std::thread::Builder::new().name("nocta-blocker".into()).spawn(move || refresh_loop(dir, cached));
    if let Err(e) = spawned {
        eprintln!("広告と追跡の規則を読み込むスレッドを始められませんでした: {e}");
    }
}

/// 設定(blocking・blocking_japan)を写す。起動したときと、設定を変えたときに呼ぶ。
/// 次に読み込むページから効く
pub fn apply_settings() {
    ENABLED.store(settings::get("blocking") == "on", Ordering::Release);
    JAPAN_ENABLED.store(settings::get("blocking_japan") == "on", Ordering::Release);
}

/// 止めることを、設定で切っていないか
fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

/// ファイルの更新時刻
fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// 控えが、規則の文より新しければ読み込む。読めたら true
fn load_cache(dir: &Path) -> bool {
    let read = |list: &List| -> Option<Engine> {
        let (cached, text) = (modified(&dir.join(list.cache))?, modified(&dir.join(list.file))?);
        if cached < text {
            return None;
        }
        let bytes = std::fs::read(dir.join(list.cache)).ok()?;
        let mut engine = Engine::default();
        engine.deserialize(&bytes).ok()?;
        Some(engine)
    };
    let (Some(ads), Some(trackers), Some(japan)) = (read(&ADS), read(&TRACKERS), read(&JAPAN)) else { return false };
    *ENGINES.write().expect("規則をロックできませんでした") = Some(Arc::new(Engines { ads, trackers, japan }));
    true
}

fn refresh_loop(dir: PathBuf, cached: bool) {
    // 控えが無ければ、手元のもの(無ければ同梱の版)を読み解いて、すぐ止め始める
    if !cached {
        load_engines(&dir);
    }
    loop {
        let wait = next_fetch_in(&dir);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        let fetched = fetch_lists(&dir);
        if fetched > 0 {
            load_engines(&dir);
        }
        if fetched < LISTS.len() {
            // 1つでも取れなかったら、1時間おいてやり直す(そのあいだは前回のものを使う)
            std::thread::sleep(Duration::from_secs(60 * 60));
        }
    }
}

/// 次に取り直すまでの時間(手元のものが無い・古いなら0)
fn next_fetch_in(dir: &Path) -> Duration {
    let oldest = LISTS
        .iter()
        .map(|list| {
            std::fs::metadata(dir.join(list.file))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .unwrap_or(REFRESH)
        })
        .max()
        .unwrap_or(REFRESH);
    REFRESH.saturating_sub(oldest)
}

/// 規則を取り、手元に置く。取れた数を返す
fn fetch_lists(dir: &Path) -> usize {
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("規則の置き場所を作れませんでした: {e}");
        return 0;
    }
    let mut fetched = 0;
    for list in LISTS {
        match fetch(list.url) {
            // 途中で切れたものを置かないよう、いったん別の名前で書いてから差し替える
            Ok(text) if text.starts_with('[') || text.starts_with('!') => {
                let tmp = dir.join(format!("{}.part", list.file));
                let done = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, dir.join(list.file)));
                match done {
                    Ok(()) => fetched += 1,
                    Err(e) => eprintln!("{} を置けませんでした: {e}", list.file),
                }
            }
            Ok(_) => eprintln!("{} の中身が規則の形ではありませんでした", list.file),
            Err(e) => eprintln!("{} を取れませんでした: {e}", list.file),
        }
    }
    fetched
}

fn fetch(url: &str) -> Result<String, String> {
    // 問い合わせる側の名前は「Nocta」だけにする(個人の情報を入れない)
    let mut response = ureq::get(url).header("User-Agent", "Nocta").call().map_err(|e| e.to_string())?;
    response.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())
}

/// 手元のもの(無ければ同梱の版)から、規則を作り直して差し替える
fn load_engines(dir: &Path) {
    let engine_of = |list: &List| {
        let text = std::fs::read_to_string(dir.join(list.file)).unwrap_or_else(|_| list.bundled.to_string());
        let mut set = FilterSet::new(false);
        set.add_filter_list(text, ParseOptions::default());
        Engine::new_with_filter_set(set)
    };
    let engines = Engines { ads: engine_of(&ADS), trackers: engine_of(&TRACKERS), japan: engine_of(&JAPAN) };
    // 次の起動のために、読み解いた形を控える(規則の文が手元にあるときだけ。同梱の版は毎回読み解く)
    if LISTS.iter().all(|list| dir.join(list.file).exists()) {
        for (list, engine) in [(&ADS, &engines.ads), (&TRACKERS, &engines.trackers), (&JAPAN, &engines.japan)] {
            if let Err(e) = std::fs::write(dir.join(list.cache), engine.serialize()) {
                eprintln!("規則の控えを書けませんでした({}): {e}", list.cache);
            }
        }
    }
    *ENGINES.write().expect("規則をロックできませんでした") = Some(Arc::new(engines));
}

/// URL のホスト名(無ければ空)
pub fn host_of(url: &str) -> String {
    let Some(rest) = url.split_once("://").map(|(_, rest)| rest) else { return String::new() };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    host.to_ascii_lowercase()
}

/// このサイト(ページのホスト名)では止めないか
pub fn is_exception(host: &str) -> bool {
    EXCEPTIONS.lock().expect("例外をロックできませんでした").as_ref().is_some_and(|set| set.contains(host))
}

/// サイトを例外にする・外す。保存もする
pub fn set_exception(host: &str, exception: bool) {
    if host.is_empty() {
        return;
    }
    let list = {
        let mut guard = EXCEPTIONS.lock().expect("例外をロックできませんでした");
        let set = guard.get_or_insert_with(HashSet::new);
        if exception {
            set.insert(host.to_string());
        } else {
            set.remove(host);
        }
        let mut list: Vec<String> = set.iter().cloned().collect();
        list.sort();
        list
    };
    store::save_site_exceptions(list);
}

/// 資源の種類(CEF)を、規則の書き方の名前にする
pub fn request_type_of(resource_type: &cef::ResourceType) -> &'static str {
    use cef::sys::cef_resource_type_t as R;
    match resource_type.as_ref() {
        R::RT_SUB_FRAME => "sub_frame",
        R::RT_STYLESHEET => "stylesheet",
        R::RT_SCRIPT => "script",
        R::RT_IMAGE | R::RT_FAVICON => "image",
        R::RT_FONT_RESOURCE => "font",
        R::RT_OBJECT | R::RT_PLUGIN_RESOURCE => "object",
        R::RT_MEDIA => "media",
        R::RT_XHR => "xmlhttprequest",
        R::RT_PING => "ping",
        R::RT_CSP_REPORT => "csp_report",
        _ => "other",
    }
}

/// 通信1つを判定する(IO のスレッド)。止めるなら、その種類を返す。
/// page_url はタブのいちばん上のページの URL(どのサイトの中の通信か)
pub fn check(url: &str, page_url: &str, request_type: &str, method: &str) -> Option<Kind> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ws")) {
        return None;
    }
    if !enabled() || is_exception(&host_of(page_url)) {
        return None;
    }
    let engines = ENGINES.read().ok()?.clone()?;
    let request = Request::new(url, page_url, request_type, method).ok()?;
    if engines.ads.check_network_request(&request).should_block()
        || (JAPAN_ENABLED.load(Ordering::Acquire) && engines.japan.check_network_request(&request).should_block())
    {
        Some(Kind::Ad)
    } else if engines.trackers.check_network_request(&request).should_block() {
        Some(Kind::Tracker)
    } else {
        None
    }
}

/// 要素を隠す規則(cosmetic filter)から、フレームに差し込む CSS を作る(UI のスレッド)。
/// - first: そのフレームで最初の依頼なら、サイトごとの規則(url_cosmetic_resources)も入れる
/// - classes・ids: ページにある class と id。一般の規則(##.ad など)は、これに当たるものだけを引く
///
/// 止めないサイト・規則を読み込む前・隠すものが無いときは None。
/// 1つの規則に読めない選択子が混ざると、まとめた規則ごと効かなくなるので、選択子ごとに1つの規則にする
pub fn cosmetic_css(frame_url: &str, page_url: &str, first: bool, classes: &[String], ids: &[String]) -> Option<String> {
    let lower = frame_url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://"))
        || !enabled()
        || is_exception(&host_of(page_url))
    {
        return None;
    }
    let engines = ENGINES.read().ok()?.clone()?;
    let mut selectors: Vec<String> = Vec::new();
    let mut list = vec![&engines.ads, &engines.trackers];
    if JAPAN_ENABLED.load(Ordering::Acquire) {
        list.push(&engines.japan);
    }
    for engine in list {
        let resources = engine.url_cosmetic_resources(frame_url);
        if first {
            selectors.extend(resources.hide_selectors.iter().cloned());
        }
        // $generichide のサイトでは、一般の規則を使わない
        if !resources.generichide && (!classes.is_empty() || !ids.is_empty()) {
            selectors.extend(engine.hidden_class_id_selectors(classes, ids, &resources.exceptions));
        }
    }
    if selectors.is_empty() {
        return None;
    }
    // 規則の区切り({ })を含むもの・@ で始まるもの(@import など)は、ほかの規則を壊したり、外の CSS を読んだりするので使わない
    selectors.retain(|s| !s.contains(['{', '}']) && !s.trim_start().starts_with('@'));
    selectors.sort();
    selectors.dedup();
    Some(selectors.iter().map(|s| format!("{s}{{display:none!important}}\n")).collect())
}

/// 止めたことを数え、画面に知らせる予約をする(IO のスレッド)
pub fn record(tab_id: u32, kind: Kind, url: &str) {
    {
        let mut guard = BLOCKED.lock().expect("止めた数をロックできませんでした");
        let blocked = guard.get_or_insert_with(HashMap::new).entry(tab_id).or_default();
        match kind {
            Kind::Ad => blocked.ads += 1,
            Kind::Tracker => blocked.trackers += 1,
        }
        let host = host_of(url);
        if blocked.hosts.len() < HOSTS_KEPT && !host.is_empty() && !blocked.hosts.contains(&host) {
            blocked.hosts.push(host);
        }
    }
    // 止めるたびに送ると重いので、0.4秒ぶんをまとめて送る
    if !NOTIFY_PENDING.swap(true, Ordering::AcqRel) {
        ui_thread::post_delayed(400, || {
            NOTIFY_PENDING.store(false, Ordering::Release);
            super::state::broadcast();
        });
    }
}

/// タブが新しいページへ移ったら、数を0に戻す(IO のスレッドからも、UI のスレッドからも呼ぶ)
pub fn reset(tab_id: u32) {
    if let Some(map) = BLOCKED.lock().expect("止めた数をロックできませんでした").as_mut() {
        map.remove(&tab_id);
    }
}

/// タブの止めた数(画面に送る形。ui/src/common/types.ts の TabState.blocked)
pub fn tab_json(tab_id: u32, page_url: &str) -> Value {
    let off = !enabled() || is_exception(&host_of(page_url));
    let guard = BLOCKED.lock().expect("止めた数をロックできませんでした");
    let (ads, trackers) = guard.as_ref().and_then(|m| m.get(&tab_id)).map_or((0, 0), |b| (b.ads, b.trackers));
    json!({ "ads": ads, "trackers": trackers, "off": off })
}

/// 盾の部品に出す中身(ui/src/common/types.ts の ShieldState)
pub fn shield_json(tab_id: u32, page_url: &str) -> Value {
    let host = host_of(page_url);
    let off = is_exception(&host);
    let guard = BLOCKED.lock().expect("止めた数をロックできませんでした");
    let blocked = guard.as_ref().and_then(|m| m.get(&tab_id));
    json!({
        "host": host,
        "off": off,
        "ads": blocked.map_or(0, |b| b.ads),
        "trackers": blocked.map_or(0, |b| b.trackers),
        "hosts": blocked.map_or(Vec::new(), |b| b.hosts.clone()),
        "ready": ENGINES.read().is_ok_and(|e| e.is_some()),
        // 設定で、止めること全体を切っているか
        "disabled": !enabled(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ホスト名を取り出す() {
        assert_eq!(host_of("https://www.Example.com:8080/a?b#c"), "www.example.com");
        assert_eq!(host_of("http://user@example.org/"), "example.org");
        assert_eq!(host_of("about:blank"), "");
    }
}
