//! タブとワークスペースの手順(設計書「タブとワークスペース」。P-02・P-14・P-15・P-22)。
//! 値を変えるのは state.rs の Model、ページ用のブラウザを作る・閉じる・並べるのは window.rs。
//! どれもUIのスレッドで呼ぶ。
//!
//! - タブの asleep が false のタブだけ、ページ用のブラウザを持つ。表示しないタブは、隠す(閉じない)
//! - ワークスペースを切り替えたら、開いていないワークスペースのタブを眠らせる(P-14。書きかけのあるタブは残す。sleep.rs)
//! - 起動したときは、表示するタブだけを作り、ほかは眠った形で並べる

use super::quit;
use super::settings;
use super::sleep;
use super::state::{self, CLOSED_TABS_MAX, ClosedTab, Model, Screen, Tab, TabView, WORKSPACE_COLORS, Workspace};
use super::store::Session;
use super::window;
use cef::{ImplBrowser, ImplBrowserHost};
use std::sync::Mutex;

/// 新しいタブの、ページ用のブラウザに開くページ。このURLのタブには、ホームを出す(state.rs の Tab::new)
pub const NEW_TAB_URL: &str = "about:blank";

/// ワークスペースの名前の長さの上限(文字数)
const WORKSPACE_NAME_MAX: usize = 40;

// ---- 起動したとき -------------------------------------------------------------

/// 保存していたワークスペースとタブを入れる。無ければ、1つのワークスペースに1つのタブで始める。
/// 窓を作る前に呼ぶ(ブラウザは、窓を組み立てたあと window::sync_pages で作る)
pub fn restore(session: Option<Session>) {
    state::with_model(|m| {
        let session = session.filter(|s| !s.workspaces.is_empty());
        let Some(session) = session else {
            // 初めて起動したときは、ホームを出す
            let ws = new_workspace(m, NEW_TAB_URL);
            m.active_workspace = ws;
            wake_active(m);
            return;
        };
        let mut ids = Vec::new();
        for saved in session.workspaces {
            let id = m.alloc_workspace_id();
            let mut tabs = Vec::new();
            for saved_tab in &saved.tabs {
                let tab_id = m.alloc_tab_id();
                let mut tab = Tab::new(tab_id, &saved_tab.url);
                tab.title = saved_tab.title.clone();
                tab.favicon = saved_tab.favicon.clone();
                // 開き直したページは、履歴に記録し直さない(history.rs)
                tab.recorded_url = saved_tab.url.clone();
                m.tabs.push(tab);
                tabs.push(tab_id);
            }
            if tabs.is_empty() {
                let tab_id = m.alloc_tab_id();
                m.tabs.push(Tab::new(tab_id, NEW_TAB_URL));
                tabs.push(tab_id);
            }
            let active_tab = tabs[saved.active_tab.min(tabs.len() - 1)];
            m.workspaces.push(Workspace {
                id,
                name: saved.name,
                color: saved.color,
                tabs,
                active_tab,
                split: None,
                recent: vec![active_tab],
            });
            ids.push(id);
        }
        m.active_workspace = ids[session.active_workspace.min(ids.len() - 1)];
        // 設定「起動したとき: ホームを開く」: 前回のタブは眠らせたまま残し、ホームのタブを1つ足して選ぶ
        if settings::get("startup") == "home" {
            let tab_id = m.alloc_tab_id();
            let mut tab = Tab::new(tab_id, NEW_TAB_URL);
            tab.view = TabView::Home;
            tab.home_origin = true;
            m.tabs.push(tab);
            if let Some(w) = m.workspace_mut() {
                let at = w.tabs.iter().position(|t| *t == w.active_tab).map_or(w.tabs.len(), |i| i + 1);
                w.tabs.insert(at, tab_id);
                w.active_tab = tab_id;
                w.recent = vec![tab_id];
            }
        }
        wake_active(m);
    });
}

/// ワークスペースを1つ作り、1つのタブ(眠った形)を入れる。番号を返す
fn new_workspace(m: &mut Model, url: &str) -> u32 {
    let id = m.alloc_workspace_id();
    let tab_id = m.alloc_tab_id();
    m.tabs.push(Tab::new(tab_id, url));
    let name = (1..)
        .map(|n| format!("ワークスペース {n}"))
        .find(|name| !m.workspaces.iter().any(|w| &w.name == name))
        .unwrap_or_default();
    let color = WORKSPACE_COLORS[m.workspaces.len() % WORKSPACE_COLORS.len()].to_string();
    m.workspaces.push(Workspace {
        id,
        name,
        color,
        tabs: vec![tab_id],
        active_tab: tab_id,
        split: None,
        recent: vec![tab_id],
    });
    id
}

/// いまのワークスペースの、表示するタブを起こす(ブラウザを持たせる)
fn wake_active(m: &mut Model) {
    for id in m.visible_tabs() {
        if let Some(tab) = m.tab_mut(id) {
            tab.asleep = false;
        }
    }
}

// ---- 変えたあとに -------------------------------------------------------------

/// 変えた値に合わせて、ページ用のブラウザを作る・閉じる・並べ、画面に知らせる
fn apply() {
    window::sync_pages();
    state::broadcast();
}

/// 変えたあとに、ページの場所に出したものへキーの入力を移す
fn apply_and_focus() {
    apply();
    window::focus_content();
}

/// タブを選ぶ(いまのワークスペースの中で)。分割の外のタブなら、分割をやめる
fn select(m: &mut Model, id: u32) -> bool {
    let Some(w) = m.workspace_mut() else { return false };
    if !w.tabs.contains(&id) {
        return false;
    }
    w.active_tab = id;
    w.recent.retain(|r| *r != id);
    w.recent.push(id);
    if w.split.is_some_and(|(a, b)| a != id && b != id) {
        w.split = None;
    }
    m.screen = None;
    wake_active(m);
    true
}

// ---- タブ ----------------------------------------------------------------------

/// タブを選ぶ(左の帯で押したとき)
pub fn activate(id: u32) {
    if state::with_model(|m| select(m, id)) {
        apply_and_focus();
    }
}

/// 分割中のページに焦点が移ったら、そちらを「いまのタブ」にする(焦点は動かさない)
pub fn focus_pane(id: u32) {
    let changed = state::with_model(|m| {
        let Some(w) = m.workspace_mut() else { return false };
        if w.active_tab == id || !w.split.is_some_and(|(a, b)| a == id || b == id) {
            return false;
        }
        w.active_tab = id;
        w.recent.retain(|r| *r != id);
        w.recent.push(id);
        true
    });
    if changed {
        apply();
    }
}

/// 新しいタブを開く。after のタブの右(無ければ、いまのタブの右)に入れる。
/// background なら、選ばずに裏で読み込む(リンクを新しいタブで開くとき)
pub fn open(url: &str, after: Option<u32>, background: bool) -> Option<u32> {
    let id = state::with_model(|m| {
        let id = m.alloc_tab_id();
        let mut tab = Tab::new(id, url);
        tab.asleep = false;
        m.tabs.push(tab);
        let w = m.workspace_mut()?;
        let anchor = after.filter(|a| w.tabs.contains(a)).unwrap_or(w.active_tab);
        let at = w.tabs.iter().position(|t| *t == anchor).map_or(w.tabs.len(), |i| i + 1);
        w.tabs.insert(at, id);
        if !background {
            select(m, id);
        }
        Some(id)
    })?;
    if background {
        apply();
    } else {
        apply_and_focus();
    }
    Some(id)
}

/// 新しいタブ(ホーム)を開き、URL欄へ移る
pub fn open_new() {
    if open(NEW_TAB_URL, None, false).is_some() {
        window::focus_address();
    }
}

/// 閉じてよいかを、ページに尋ねているタブ。取り消されても CEF は知らせないので残るが、
/// 使うのは、ページが「よい」と答えたとき(client.rs の do_close)だけなので害はない
static ASKING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// タブを閉じる。書きかけのあるページなら「離れますか」を尋ねるので、ページが「よい」と答えてから閉じる
/// (on_page_accepted)。取り消されたら、タブはそのまま残る
pub fn close(id: u32) {
    let host = window::tab_browser(id).and_then(|browser| browser.host());
    let Some(host) = host else {
        // 眠っているタブは、尋ねるページが無い
        close_now(id);
        return;
    };
    // 終了を尋ねている途中なら、取り消したあとの操作なので、終了をやめる(この答えを、終了の答えにしない)
    quit::cancel();
    sleep::forget(id);
    {
        let mut asking = ASKING.lock().expect("閉じるタブをロックできませんでした");
        if !asking.contains(&id) {
            asking.push(id);
        }
    }
    host.close_browser(0);
}

/// 閉じてよいかを尋ねているタブか
pub fn is_asking(id: u32) -> bool {
    ASKING.lock().expect("閉じるタブをロックできませんでした").contains(&id)
}

/// 尋ねたことを忘れる(終了を尋ね始めるとき。このあとの答えは、終了の答えにする)
pub fn forget_asking() {
    ASKING.lock().expect("閉じるタブをロックできませんでした").clear();
}

/// ページが「閉じてよい」と答えたとき(client.rs の do_close)。尋ねていたタブなら、閉じて true を返す
pub fn on_page_accepted(id: u32) -> bool {
    if !is_asking(id) {
        return false;
    }
    // 通知の中で閉じず、あとで閉じる
    super::ui_thread::post(move || close_now(id));
    true
}

/// タブを閉じる(もう尋ねない)。閉じたら、設定の移り先(直前に見ていたタブ・左・右)へ移る。最後の1つなら、新しいタブを残す
fn close_now(id: u32) {
    ASKING.lock().expect("閉じるタブをロックできませんでした").retain(|tab| *tab != id);
    let closed = state::with_model(|m| {
        let w_id = m.workspace_of(id)?.id;
        let tab = m.tab(id)?.clone();
        let w = m.workspaces.iter_mut().find(|w| w.id == w_id)?;
        let index = w.tabs.iter().position(|t| *t == id)?;
        w.tabs.remove(index);
        w.recent.retain(|r| *r != id);
        if w.split.is_some_and(|(a, b)| a == id || b == id) {
            w.split = None;
        }
        let was_active = w.active_tab == id;
        // 左(上)・右(下)は、閉じたタブの隣。端なら、残った側
        let left = index.checked_sub(1).and_then(|i| w.tabs.get(i)).copied();
        let right = w.tabs.get(index).copied();
        let next = match settings::get("after_close").as_str() {
            "left" => left.or(right),
            "right" => right.or(left),
            _ => w.recent.last().copied().or(right).or(left),
        };
        m.tabs.retain(|t| t.id != id);
        if tab.url != NEW_TAB_URL {
            m.closed.push_front(ClosedTab {
                url: tab.url,
                title: tab.title,
                favicon: tab.favicon,
                workspace: w_id,
                index,
            });
            m.closed.truncate(CLOSED_TABS_MAX);
        }

        if was_active {
            let w = m.workspaces.iter_mut().find(|w| w.id == w_id)?;
            match next {
                Some(next) => {
                    w.active_tab = next;
                }
                None => {
                    // 最後のタブを閉じたら、新しいタブを1つ残す
                    let new_id = m.alloc_tab_id();
                    m.tabs.push(Tab::new(new_id, NEW_TAB_URL));
                    let w = m.workspaces.iter_mut().find(|w| w.id == w_id)?;
                    w.tabs.push(new_id);
                    w.active_tab = new_id;
                    w.recent = vec![new_id];
                }
            }
            if m.active_workspace == w_id {
                wake_active(m);
            }
        }
        Some(was_active)
    });
    let Some(was_active) = closed else { return };
    super::permissions::on_tab_closed(id);
    super::passwords::on_tab_closed(id);
    window::remove_page(id);
    if was_active {
        apply_and_focus();
    } else {
        apply();
    }
}

/// 閉じたタブを、閉じた位置に開き直す(P-22)。別のワークスペースのタブなら、そちらへ切り替える
pub fn reopen() {
    let Some(closed) = state::with_model(|m| m.closed.pop_front()) else { return };
    let exists = state::with_model(|m| m.workspaces.iter().any(|w| w.id == closed.workspace));
    if exists && state::with_model(|m| m.active_workspace) != closed.workspace {
        switch_workspace(closed.workspace);
    }
    state::with_model(|m| {
        let id = m.alloc_tab_id();
        let mut tab = Tab::new(id, &closed.url);
        tab.title = closed.title;
        tab.favicon = closed.favicon;
        m.tabs.push(tab);
        let Some(w) = m.workspace_mut() else { return };
        let at = closed.index.min(w.tabs.len());
        w.tabs.insert(at, id);
        select(m, id);
    });
    apply_and_focus();
}

/// タブを並べ替える。ids(分割中の2つはまとめて)を、残りのタブの並びの index の位置へ入れる
pub fn move_tabs(ids: &[u32], index: usize) {
    let changed = state::with_model(|m| {
        let Some(w) = m.workspace_mut() else { return false };
        let moving: Vec<u32> = w.tabs.iter().copied().filter(|t| ids.contains(t)).collect();
        if moving.is_empty() {
            return false;
        }
        let mut rest: Vec<u32> = w.tabs.iter().copied().filter(|t| !ids.contains(t)).collect();
        let at = index.min(rest.len());
        rest.splice(at..at, moving);
        let changed = rest != w.tabs;
        w.tabs = rest;
        changed
    });
    if changed {
        apply();
    }
}

/// タブを複製する(同じURLを、右隣の新しいタブで開く。戻る・進むの履歴は写さない)
pub fn duplicate(id: u32) {
    let Some(url) = state::with_model(|m| m.tab(id).map(|t| t.url.clone())) else { return };
    open(&url, Some(id), false);
}

/// 1つのタブを再読み込みする(タブの右クリックのメニューから)
pub fn reload(id: u32) {
    if let Some(page) = state::tab_browser(id) {
        page.reload();
    }
}

/// 次・前のタブへ(delta は +1・-1。端では反対の端へ回る)
pub fn cycle(delta: i32) {
    let next = state::with_model(|m| {
        let w = m.workspace()?;
        let len = w.tabs.len() as i32;
        let at = w.tabs.iter().position(|t| *t == w.active_tab)? as i32;
        Some(w.tabs[(at + delta).rem_euclid(len) as usize])
    });
    if let Some(next) = next {
        activate(next);
    }
}

// ---- 画面分割(P-15) ----------------------------------------------------------

/// 選んだタブを、いまのタブの右に並べる。一覧でも隣り合うよう、選んだタブをいまのタブの右へ動かす
pub fn split_with(id: u32) {
    let changed = state::with_model(|m| {
        let Some(w) = m.workspace_mut() else { return false };
        let active = w.active_tab;
        if active == id || !w.tabs.contains(&id) {
            return false;
        }
        w.tabs.retain(|t| *t != id);
        let at = w.tabs.iter().position(|t| *t == active).map_or(w.tabs.len(), |i| i + 1);
        w.tabs.insert(at, id);
        w.split = Some((active, id));
        m.screen = None;
        wake_active(m);
        true
    });
    if changed {
        apply_and_focus();
    }
}

/// 分割をやめる(いまのタブだけを出す)
pub fn unsplit() {
    let changed = state::with_model(|m| m.workspace_mut().is_some_and(|w| w.split.take().is_some()));
    if changed {
        apply_and_focus();
    }
}

// ---- ワークスペース(P-14) ---------------------------------------------------

/// ワークスペースを切り替える。開いていないワークスペースのタブは、このあと眠らせる(sleep.rs)。
/// 書きかけのあるタブは眠らせずに残すので、戻れば続きから使える
pub fn switch_workspace(id: u32) {
    let switched = state::with_model(|m| {
        if !m.workspaces.iter().any(|w| w.id == id) {
            return None;
        }
        m.screen = None;
        if m.active_workspace == id {
            return Some(false);
        }
        m.active_workspace = id;
        wake_active(m);
        Some(true)
    });
    let Some(switched) = switched else { return };
    if switched {
        // 「離れますか」を取り消したあとなので、前に尋ねたことは忘れる
        forget_asking();
        forget_deleting();
    }
    apply_and_focus();
    if switched {
        sleep::leave_workspace();
    }
}

/// タブを前に出す。ほかのワークスペースのタブなら、そこへ切り替える(「離れますか」を尋ねるとき)
pub fn bring_to_front(id: u32) {
    let ws = state::with_model(|m| {
        let ws = m.workspace_of(id)?.id;
        // 切り替えると、そのワークスペースの「いまのタブ」を起こすので、先に選んでおく
        if ws != m.active_workspace {
            let w = m.workspaces.iter_mut().find(|w| w.id == ws)?;
            w.split = w.split.filter(|(a, b)| *a == id || *b == id);
            w.active_tab = id;
            m.active_workspace = ws;
            wake_active(m);
        }
        Some(ws)
    });
    if ws.is_some() {
        activate(id);
    }
}

/// 次のワークスペースへ切り替える(最後なら最初へ。ジェスチャーから)
pub fn next_workspace() {
    let next = state::with_model(|m| {
        let at = m.workspaces.iter().position(|w| w.id == m.active_workspace)?;
        let next = &m.workspaces[(at + 1) % m.workspaces.len()];
        (next.id != m.active_workspace).then_some(next.id)
    });
    if let Some(next) = next {
        switch_workspace(next);
    }
}

/// ワークスペースを作る(切り替えはしない。ワークスペースの画面で、名前を付けてから選ぶ)
pub fn create_workspace() -> u32 {
    let id = state::with_model(|m| new_workspace(m, NEW_TAB_URL));
    apply();
    id
}

/// ワークスペースの名前を変える。空なら変えない
pub fn rename_workspace(id: u32, name: &str) {
    let name: String = name.trim().chars().take(WORKSPACE_NAME_MAX).collect();
    if name.is_empty() {
        return;
    }
    state::with_model(|m| {
        if let Some(w) = m.workspaces.iter_mut().find(|w| w.id == id) {
            w.name = name;
        }
    });
    apply();
}

/// ワークスペースの色を変える(決まった色のどれか)
pub fn recolor_workspace(id: u32, color: &str) {
    if !WORKSPACE_COLORS.contains(&color) {
        return;
    }
    state::with_model(|m| {
        if let Some(w) = m.workspaces.iter_mut().find(|w| w.id == id) {
            w.color = color.to_string();
        }
    });
    apply();
}

/// 消してよいかを、ページに尋ねているワークスペース
struct Deleting {
    workspace: u32,
    /// いま尋ねているタブ
    current: u32,
    /// 閉じてよいと分かったタブ
    accepted: Vec<u32>,
}

static DELETING: Mutex<Option<Deleting>> = Mutex::new(None);

fn with_deleting<T>(f: impl FnOnce(&mut Option<Deleting>) -> T) -> T {
    f(&mut DELETING.lock().expect("消すワークスペースをロックできませんでした"))
}

/// ワークスペースを消す。そのタブも閉じる。残りが無くなるときは消さない。
/// 書きかけのあるページには、先に1つずつ「離れますか」を尋ねる。取り消されたら、何も閉じずに残す
pub fn delete_workspace(id: u32) {
    // 終了を尋ねている途中なら、取り消したあとの操作なので、終了をやめる(この答えを、終了の答えにしない)
    quit::cancel();
    forget_asking();
    with_deleting(|d| *d = Some(Deleting { workspace: id, current: 0, accepted: Vec::new() }));
    advance_delete();
}

/// 次のページに尋ねる。残っていなければ、ワークスペースを消す
fn advance_delete() {
    let Some((workspace, accepted)) = with_deleting(|d| d.as_ref().map(|d| (d.workspace, d.accepted.clone()))) else {
        return;
    };
    let tabs: Vec<u32> = state::with_model(|m| {
        if m.workspaces.len() <= 1 {
            return None;
        }
        let w = m.workspaces.iter().find(|w| w.id == workspace)?;
        Some(w.tabs.iter().copied().filter(|t| !accepted.contains(t)).collect())
    })
    .unwrap_or_default();
    let next = tabs.into_iter().find_map(|t| Some((t, window::tab_browser(t)?.host()?)));
    match next {
        Some((tab, host)) => {
            sleep::forget(tab);
            with_deleting(|d| {
                if let Some(d) = d {
                    d.current = tab;
                }
            });
            host.close_browser(0);
        }
        None => {
            forget_deleting();
            delete_now(workspace, &accepted);
        }
    }
}

/// ワークスペースを消してよいかを尋ねているタブか
pub fn is_asking_delete(tab: u32) -> bool {
    with_deleting(|d| d.as_ref().is_some_and(|d| d.current == tab))
}

/// 尋ねたことを忘れる(取り消したあとの操作のとき)
pub fn forget_deleting() {
    with_deleting(|d| *d = None);
}

/// ページが「閉じてよい」と答えたとき(client.rs の do_close)。ワークスペースを消すために尋ねていたなら true を返す
pub fn on_delete_accepted(tab: u32) -> bool {
    let ours = with_deleting(|d| match d {
        Some(d) if d.current == tab => {
            d.accepted.push(tab);
            d.current = 0;
            true
        }
        _ => false,
    });
    if ours {
        // 通知の中で次を閉じず、あとで進める
        super::ui_thread::post(advance_delete);
    }
    ours
}

/// ワークスペースを消す(もう尋ねない)。いまのワークスペースなら、先に隣のワークスペースへ切り替える
fn delete_now(id: u32, accepted: &[u32]) {
    let neighbor = state::with_model(|m| {
        if m.workspaces.len() <= 1 {
            return None;
        }
        let at = m.workspaces.iter().position(|w| w.id == id)?;
        let other = if at + 1 < m.workspaces.len() { at + 1 } else { at - 1 };
        Some((m.active_workspace == id, m.workspaces[other].id))
    });
    let Some((is_active, neighbor)) = neighbor else { return };
    if is_active {
        switch_workspace(neighbor);
    }
    let closing = state::with_model(|m| {
        let Some(at) = m.workspaces.iter().position(|w| w.id == id) else { return Vec::new() };
        let removed = m.workspaces.remove(at);
        m.tabs.retain(|t| !removed.tabs.contains(&t.id));
        m.closed.retain(|c| c.workspace != id);
        removed.tabs
    });
    for tab in closing {
        super::permissions::on_tab_closed(tab);
        super::passwords::on_tab_closed(tab);
        if accepted.contains(&tab) {
            window::remove_page(tab);
        } else {
            window::close_page(tab);
        }
    }
    // 画面は開いたまま(ワークスペースの画面から消したので)
    state::with_model(|m| m.screen = Some(Screen::Workspaces));
    apply();
}

// ---- 画面 ------------------------------------------------------------------------

/// ページの場所に、タブに属さない画面を出す・やめる
pub fn set_screen(screen: Option<Screen>) {
    let changed = state::with_model(|m| std::mem::replace(&mut m.screen, screen) != screen);
    if changed {
        apply_and_focus();
    }
}

// ---- ページから --------------------------------------------------------------

/// ページが新しいタブ・窓を開こうとしたとき(target=_blank・window.open・Ctrl+クリック・中ボタン)。
/// 開いたタブの右に、新しいタブとして開く
pub fn open_from_page(opener: u32, url: &str, background: bool) {
    open(url, Some(opener), background);
}
