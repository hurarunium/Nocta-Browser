//! しばらく見ていない裏のタブを眠らせる(メモリを減らすため)。
//! 眠らせたタブは、ブラウザを閉じて URL・タイトル・ファビコンだけを残し、選んだときに読み込み直す(tabs.rs)。
//!
//! 消えて困るものがあるタブは眠らせない:
//! - 「離れますか」を尋ねるページ(close_browser(0) で確かめ、尋ねようとしたら黙ってやめる)
//! - 書きかけの入力欄・音を出しているページ(差し込んだスクリプトが知らせる。inject.rs)
//! - カメラ・マイクを使っているページ、開発者ツールを開いているページ、読み込み中のページ
//! - ダウンロードの途中(どのタブのものかは見ず、どれも眠らせない)
//!
//! ワークスペースを切り替えたときは、開いていないワークスペースのタブをすぐに眠らせる(P-14)。このときは、
//! 書きかけのあるタブだけを残す(音・カメラなどは、これまでどおり止める)。残したタブは、あとの見回りで試し直す。
//!
//! どれもUIのスレッドで呼ぶ。

use super::downloads;
use super::passwords;
use super::permissions;
use super::settings;
use super::state;
use super::tabs;
use super::ui_thread;
use super::window;
use cef::{BrowserHost, ImplBrowser, ImplBrowserHost};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// ワークスペースを切り替えてから、開いていないタブを眠らせるまでの間(ミリ秒)。
/// 隠れたページが、書きかけの有無を知らせてくるのを待つ(inject.rs)
const LEAVE_MS: i64 = 500;

/// 見回る間隔
const TICK_MS: i64 = 60_000;

/// 開いていないワークスペースに残ったタブを、眠らせない設定のときに試し直すまでの時間
const LEFT_LIMIT: Duration = Duration::from_secs(30 * 60);

/// 1つのフレームについて、差し込んだスクリプトが知らせたこと
#[derive(Default)]
struct FrameState {
    /// 書きかけの入力欄がある
    typed: bool,
    /// 音の出る動画・音声を再生している
    playing: bool,
    /// 動画・音声の再生を、これまでに1回でも知らせた
    has_media: bool,
}

/// 1つのタブについて覚えること
struct Page {
    /// 最後に見えていた時刻
    seen: Instant,
    frames: HashMap<String, FrameState>,
    /// いまのページで、音が出たことがある
    sounded: bool,
    /// カメラかマイクを使っている
    capturing: bool,
}

impl Page {
    fn new() -> Self {
        Self { seen: Instant::now(), frames: HashMap::new(), sounded: false, capturing: false }
    }

    /// 新しいページに移った
    fn reset(&mut self) {
        self.frames.clear();
        self.sounded = false;
    }

    fn busy(&self) -> bool {
        let frames = || self.frames.values();
        // 音が出たのに、動画・音声の要素が見つからないページ(Web Audio など)は、止まったかが分からないので、
        // 鳴っているとみなす
        self.capturing
            || frames().any(|f| f.typed || f.playing)
            || (self.sounded && !frames().any(|f| f.has_media))
    }
}

#[derive(Default)]
struct Sleep {
    pages: HashMap<u32, Page>,
    /// 閉じてよいかを、黙って確かめているタブ
    trying: Vec<u32>,
}

static SLEEP: Mutex<Option<Sleep>> = Mutex::new(None);

/// 覚えていることを触る。中で CEF の関数や state を呼ばないこと
fn with<T>(f: impl FnOnce(&mut Sleep) -> T) -> T {
    f(SLEEP.lock().expect("眠らせるタブをロックできませんでした").get_or_insert_with(Sleep::default))
}

fn with_page(tab: u32, f: impl FnOnce(&mut Page)) {
    with(|s| f(s.pages.entry(tab).or_insert_with(Page::new)));
}

/// 眠らせるまでの時間。眠らせない設定なら None
fn limit() -> Option<Duration> {
    let minutes: u64 = settings::get("sleep_tabs").parse().ok()?;
    // 試験用(デバッグ版だけ): 待つ秒数を短くする
    #[cfg(debug_assertions)]
    if let Some(seconds) = test_seconds() {
        return Some(Duration::from_secs(seconds));
    }
    Some(Duration::from_secs(minutes * 60))
}

#[cfg(debug_assertions)]
fn test_seconds() -> Option<u64> {
    std::env::var("NOCTA_SLEEP_SECONDS").ok()?.parse().ok()
}

fn tick_ms() -> i64 {
    #[cfg(debug_assertions)]
    if test_seconds().is_some() {
        return 1000;
    }
    TICK_MS
}

// ---- 見回り --------------------------------------------------------------------

/// 見回りを始める(窓を作ったあとに1回)
pub fn start() {
    ui_thread::post_delayed(tick_ms(), || {
        if !state::is_closing() {
            check();
            start();
        }
    });
}

fn check() {
    let (visible, awake, here) = state::with_model(|m| {
        let awake: Vec<(u32, bool)> = m.tabs.iter().filter(|t| !t.asleep).map(|t| (t.id, t.loading)).collect();
        (m.visible_tabs(), awake, m.workspace().map(|w| w.tabs.clone()).unwrap_or_default())
    });
    with(|s| s.pages.retain(|id, _| awake.iter().any(|(a, _)| a == id)));
    touch(&visible);
    for (id, _) in &awake {
        with_page(*id, |_| {});
    }
    let limit = limit();
    if downloads::in_progress() {
        return;
    }
    for (id, loading) in awake {
        // 開いていないワークスペースに残ったタブは、眠らせない設定でも試す
        let limit = match limit {
            Some(limit) => limit,
            None if !here.contains(&id) => LEFT_LIMIT,
            None => continue,
        };
        let due = with(|s| s.pages.get(&id).is_some_and(|p| p.seen.elapsed() >= limit && !p.busy()));
        if !due || loading || visible.contains(&id) || tabs::is_asking(id) {
            continue;
        }
        let Some(host) = window::tab_browser(id).and_then(|b| b.host()) else { continue };
        if host.has_dev_tools() != 0 {
            continue;
        }
        try_sleep(id, &host);
    }
}

/// 眠らせてよいかを、ページに黙って確かめる。よければ on_page_accepted が来る
fn try_sleep(id: u32, host: &BrowserHost) {
    with(|s| {
        if !s.trying.contains(&id) {
            s.trying.push(id);
        }
    });
    host.close_browser(0);
}

/// ワークスペースを切り替えた。開いていないワークスペースのタブを、書きかけのあるものを除いて眠らせる
pub fn leave_workspace() {
    ui_thread::post_delayed(LEAVE_MS, || {
        if state::is_closing() {
            return;
        }
        let left: Vec<u32> = state::with_model(|m| {
            let here = m.workspace().map(|w| w.tabs.clone()).unwrap_or_default();
            m.tabs.iter().filter(|t| !t.asleep && !here.contains(&t.id)).map(|t| t.id).collect()
        });
        for id in left {
            let typed = with(|s| s.pages.get(&id).is_some_and(|p| p.frames.values().any(|f| f.typed)));
            if typed {
                continue;
            }
            match window::tab_browser(id).and_then(|b| b.host()) {
                Some(host) => try_sleep(id, &host),
                // まだブラウザができていない
                None => sleep_now(id),
            }
        }
    });
}

/// 見えているタブ。眠らせようとしていたなら、やめる
pub fn touch(visible: &[u32]) {
    with(|s| {
        for id in visible {
            s.pages.entry(*id).or_insert_with(Page::new).seen = Instant::now();
        }
        s.trying.retain(|id| !visible.contains(id));
    });
}

/// 眠らせるのをやめる(利用者がタブを閉じたときなど)
pub fn forget(tab: u32) {
    with(|s| s.trying.retain(|id| *id != tab));
}

/// すべてやめる(終了してよいかを尋ね始めるとき)
pub fn forget_all() {
    with(|s| s.trying.clear());
}

/// 「離れますか」を尋ねようとしたとき。眠らせようとしていたタブなら、やめて true を返す(窓は出さない)
pub fn on_dialog(tab: u32) -> bool {
    with(|s| {
        let trying = s.trying.contains(&tab);
        if trying {
            s.trying.retain(|id| *id != tab);
            // すぐに試し直さないよう、見たことにする
            s.pages.entry(tab).or_insert_with(Page::new).seen = Instant::now();
        }
        trying
    })
}

/// ページが「閉じてよい」と答えたとき(client.rs の do_close)。眠らせようとしていたタブなら、眠らせて true を返す
pub fn on_page_accepted(tab: u32) -> bool {
    let trying = with(|s| {
        let at = s.trying.iter().position(|id| *id == tab)?;
        Some(s.trying.remove(at))
    });
    if trying.is_none() {
        return false;
    }
    // 通知の中で閉じず、あとで閉じる
    ui_thread::post(move || sleep_now(tab));
    true
}

fn sleep_now(tab: u32) {
    let slept = state::with_model(|m| {
        if m.visible_tabs().contains(&tab) {
            return false;
        }
        let Some(tab) = m.tab_mut(tab).filter(|tab| !tab.asleep) else { return false };
        tab.asleep = true;
        tab.loading = false;
        tab.can_go_back = false;
        tab.can_go_forward = false;
        true
    });
    if !slept {
        return;
    }
    with(|s| s.pages.remove(&tab));
    permissions::on_tab_closed(tab);
    passwords::on_tab_closed(tab);
    window::remove_page(tab);
    state::broadcast();
}

// ---- ページから ----------------------------------------------------------------

/// いちばん上のページが、新しい文書を読み込み始めた
pub fn on_load_start(tab: u32) {
    with_page(tab, Page::reset);
}

/// 音が出始めた
pub fn on_sound(tab: u32) {
    with_page(tab, |p| p.sounded = true);
}

/// カメラ・マイクを使い始めた・やめた
pub fn on_capture(tab: u32, capturing: bool) {
    with_page(tab, |p| p.capturing = capturing);
}

/// 差し込んだスクリプトの知らせ(inject.rs)
pub fn on_message(tab: u32, frame: String, text: &str) {
    with_page(tab, |p| {
        let frame = p.frames.entry(frame).or_default();
        match text {
            "typed1" => frame.typed = true,
            "typed0" => frame.typed = false,
            "media1" => {
                frame.playing = true;
                frame.has_media = true;
            }
            "media0" => frame.playing = false,
            _ => {}
        }
    });
}
