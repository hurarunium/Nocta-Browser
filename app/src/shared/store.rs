//! 保存(設計書「保存」)。プロフィールのフォルダの nocta.sqlite に、次を置く。
//! - ワークスペースとタブ(URL・タイトル・ファビコンと並び順だけ。Phase 3)
//! - 設定のキーと値(Phase 3)
//! - ブックマーク(タイトル・URL・並び順)と、履歴(URL・タイトル・見た時刻。Phase 4)
//! - 広告と追跡を止めないサイト(ホスト名。Phase 7)
//!
//! 読むのは起動したときに1回だけ(本体のスレッド)。書くのは専用のスレッドで行い、UIのスレッドを止めない。
//! 書き込みの依頼が続けて来たら、ワークスペースとタブ・ブックマークは最後のものだけを書き、
//! 履歴は来た順に書く(足す・タイトルを変える・消すの順を守るため)。

use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

/// 表の形の版。形を変えたら上げ、migrate で古い形から移す
const SCHEMA_VERSION: i32 = 4;

/// 起動したときに読み込む履歴の数(新しい順。一覧に出すのはこの分だけ)
pub const HISTORY_LOADED: usize = 500;

/// 保存したタブ1つ
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub favicon: String,
}

/// 保存したワークスペース1つ
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedWorkspace {
    pub name: String,
    pub color: String,
    pub tabs: Vec<SavedTab>,
    /// 表示していたタブの、tabs の中の位置
    pub active_tab: usize,
}

/// ワークスペースとタブの全体(起動し直したときに続きから使うためのもの)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub workspaces: Vec<SavedWorkspace>,
    /// 開いていたワークスペースの、workspaces の中の位置
    pub active_workspace: usize,
}

/// 保存したブックマーク1つ(並びは、一覧の上から)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedBookmark {
    pub url: String,
    pub title: String,
}

/// 履歴1件。番号は裏側が決め、そのまま表の番号にする(タイトルを変える・消すときに使う)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    /// 見た時刻(1970年からのミリ秒)
    pub time: i64,
}

/// パスワードを保存したサイトとユーザー名(パスワードそのものは、OSの鍵の保管場所にだけ置く。passwords.rs)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedLogin {
    /// サイトの起点(https://example.com)
    pub origin: String,
    /// never のときは空
    pub username: String,
    /// このサイトでは保存しない
    pub never: bool,
}

/// 起動したときに読み込んだもの
#[derive(Debug, Default)]
pub struct Loaded {
    pub session: Option<Session>,
    pub settings: Vec<(String, String)>,
    pub bookmarks: Vec<SavedBookmark>,
    /// 新しい順に、HISTORY_LOADED 件まで
    pub history: Vec<HistoryEntry>,
    /// 履歴の表で、いちばん大きい番号(次の番号はこれより大きくする)
    pub last_history_id: i64,
    /// 広告と追跡を止めないサイト(ホスト名)
    pub site_exceptions: Vec<String>,
    /// パスワードを保存したサイトとユーザー名
    pub logins: Vec<SavedLogin>,
}

enum Job {
    Session(Session),
    Setting(String, String),
    Bookmarks(Vec<SavedBookmark>),
    SiteExceptions(Vec<String>),
    Logins(Vec<SavedLogin>),
    AddHistory(HistoryEntry),
    HistoryTitle(i64, String),
    HistoryUrl(i64, String),
    DeleteHistory(i64),
    ClearHistory,
}

struct Writer {
    sender: Sender<Job>,
    thread: JoinHandle<()>,
}

static WRITER: Mutex<Option<Writer>> = Mutex::new(None);

/// 保存の置き場所を開き、中身を読み込み、書き込み用のスレッドを始める。
/// 開けないときは、保存せずに動く(記録だけ残す)
pub fn open(dir: &Path) -> Loaded {
    let path = dir.join("nocta.sqlite");
    let result = std::fs::create_dir_all(dir)
        .map_err(|e| e.to_string())
        .and_then(|_| Connection::open(&path).map_err(|e| e.to_string()))
        .and_then(|conn| {
            migrate(&conn).map_err(|e| e.to_string())?;
            let loaded = load(&conn).map_err(|e| e.to_string())?;
            Ok((conn, loaded))
        });
    let (conn, loaded) = match result {
        Ok(ok) => ok,
        Err(e) => {
            eprintln!("保存の置き場所を開けませんでした。保存せずに動きます: {e}");
            return Loaded::default();
        }
    };

    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("nocta-store".into())
        .spawn(move || write_loop(conn, receiver))
        .expect("保存のスレッドを始められませんでした");
    *WRITER.lock().expect("保存の印をロックできませんでした") = Some(Writer { sender, thread });
    loaded
}

/// 書き残しを書き終えてから、書き込み用のスレッドを終える(アプリを終えるとき)
pub fn close() {
    let writer = WRITER.lock().expect("保存の印をロックできませんでした").take();
    if let Some(Writer { sender, thread }) = writer {
        drop(sender);
        let _ = thread.join();
    }
}

fn send(job: Job) {
    if let Some(writer) = WRITER.lock().expect("保存の印をロックできませんでした").as_ref() {
        let _ = writer.sender.send(job);
    }
}

/// ワークスペースとタブを保存する
pub fn save_session(session: Session) {
    send(Job::Session(session));
}

/// 設定を1つ保存する
pub fn save_setting(key: &str, value: &str) {
    send(Job::Setting(key.to_string(), value.to_string()));
}

/// ブックマークの一覧を、まるごと保存する
pub fn save_bookmarks(bookmarks: Vec<SavedBookmark>) {
    send(Job::Bookmarks(bookmarks));
}

/// 広告と追跡を止めないサイトの一覧を、まるごと保存する
/// パスワードを保存したサイトとユーザー名の一覧を保存する(表ごと置き換える)
pub fn save_logins(logins: Vec<SavedLogin>) {
    send(Job::Logins(logins));
}

pub fn save_site_exceptions(hosts: Vec<String>) {
    send(Job::SiteExceptions(hosts));
}

/// 履歴を1件足す
pub fn add_history(entry: HistoryEntry) {
    send(Job::AddHistory(entry));
}

/// 履歴のタイトルを変える(ページのタイトルは、開いたあとに届くため)
pub fn set_history_title(id: i64, title: &str) {
    send(Job::HistoryTitle(id, title.to_string()));
}

/// 履歴のURLを変える(同じページの中で、ページがURLを書き換えたとき)
pub fn set_history_url(id: i64, url: &str) {
    send(Job::HistoryUrl(id, url.to_string()));
}

/// 履歴を1件消す
pub fn delete_history(id: i64) {
    send(Job::DeleteHistory(id));
}

/// 履歴をすべて消す
pub fn clear_history() {
    send(Job::ClearHistory);
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    if version < 1 {
        migrate_v1(conn)?;
    }
    if version < 2 {
        migrate_v2(conn)?;
    }
    if version < 3 {
        migrate_v3(conn)?;
    }
    if version < 4 {
        migrate_v4(conn)?;
    }
    Ok(())
}

/// 版1: 設定・ワークスペース・タブ(Phase 3)
fn migrate_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS settings (
             key   TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS workspaces (
             position   INTEGER PRIMARY KEY,
             name       TEXT NOT NULL,
             color      TEXT NOT NULL,
             active_tab INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS tabs (
             workspace INTEGER NOT NULL,
             position  INTEGER NOT NULL,
             url       TEXT NOT NULL,
             title     TEXT NOT NULL,
             favicon   TEXT NOT NULL DEFAULT '',
             PRIMARY KEY (workspace, position)
         );
         PRAGMA user_version = 1;
         COMMIT;",
    )
}

/// 版2: ブックマークと履歴(Phase 4)
fn migrate_v2(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS bookmarks (
             position INTEGER PRIMARY KEY,
             url      TEXT NOT NULL,
             title    TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS history (
             id         INTEGER PRIMARY KEY,
             url        TEXT NOT NULL,
             title      TEXT NOT NULL,
             visited_at INTEGER NOT NULL
         );
         PRAGMA user_version = 2;
         COMMIT;",
    )
}

/// 版3: 広告と追跡を止めないサイト(Phase 7)
fn migrate_v3(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS site_exceptions (
             host TEXT PRIMARY KEY
         );
         PRAGMA user_version = 3;
         COMMIT;",
    )
}

/// 版4: パスワードを保存したサイトとユーザー名(Phase 8)。パスワードそのものは置かない
fn migrate_v4(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS passwords (
             origin   TEXT NOT NULL,
             username TEXT NOT NULL,
             never    INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (origin, username, never)
         );
         PRAGMA user_version = 4;
         COMMIT;",
    )
}

/// 開いていたワークスペースの位置は、設定の表にこの名前で置く
const ACTIVE_WORKSPACE_KEY: &str = "session.active_workspace";

fn load(conn: &Connection) -> rusqlite::Result<Loaded> {
    let mut settings = Vec::new();
    let mut active_workspace = 0;
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    for row in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
        let (key, value) = row?;
        if key == ACTIVE_WORKSPACE_KEY {
            active_workspace = value.parse().unwrap_or(0);
        } else {
            settings.push((key, value));
        }
    }

    let mut workspaces = Vec::new();
    let mut stmt = conn.prepare("SELECT position, name, color, active_tab FROM workspaces ORDER BY position")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?))
    })?;
    let mut tab_stmt =
        conn.prepare("SELECT url, title, favicon FROM tabs WHERE workspace = ?1 ORDER BY position")?;
    for row in rows {
        let (position, name, color, active_tab) = row?;
        let tabs = tab_stmt
            .query_map([position], |row| {
                Ok(SavedTab { url: row.get(0)?, title: row.get(1)?, favicon: row.get(2)? })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        workspaces.push(SavedWorkspace { name, color, tabs, active_tab: active_tab.max(0) as usize });
    }

    let session = (!workspaces.is_empty()).then_some(Session { workspaces, active_workspace });

    let mut stmt = conn.prepare("SELECT url, title FROM bookmarks ORDER BY position")?;
    let bookmarks = stmt
        .query_map([], |row| Ok(SavedBookmark { url: row.get(0)?, title: row.get(1)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut stmt = conn.prepare("SELECT id, url, title, visited_at FROM history ORDER BY id DESC LIMIT ?1")?;
    let history = stmt
        .query_map([HISTORY_LOADED as i64], |row| {
            Ok(HistoryEntry { id: row.get(0)?, url: row.get(1)?, title: row.get(2)?, time: row.get(3)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let last_history_id: i64 = conn.query_row("SELECT COALESCE(MAX(id), 0) FROM history", [], |row| row.get(0))?;

    let mut stmt = conn.prepare("SELECT host FROM site_exceptions ORDER BY host")?;
    let site_exceptions = stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;


    let mut stmt = conn.prepare("SELECT origin, username, never FROM passwords ORDER BY origin, username")?;
    let logins = stmt
        .query_map([], |row| {
            Ok(SavedLogin { origin: row.get(0)?, username: row.get(1)?, never: row.get::<_, i64>(2)? != 0 })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Loaded { session, settings, bookmarks, history, last_history_id, site_exceptions, logins })
}

fn write_session(conn: &mut Connection, session: &Session) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM tabs", [])?;
    tx.execute("DELETE FROM workspaces", [])?;
    for (wi, workspace) in session.workspaces.iter().enumerate() {
        tx.execute(
            "INSERT INTO workspaces (position, name, color, active_tab) VALUES (?1, ?2, ?3, ?4)",
            params![wi as i64, workspace.name, workspace.color, workspace.active_tab as i64],
        )?;
        for (ti, tab) in workspace.tabs.iter().enumerate() {
            tx.execute(
                "INSERT INTO tabs (workspace, position, url, title, favicon) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![wi as i64, ti as i64, tab.url, tab.title, tab.favicon],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![ACTIVE_WORKSPACE_KEY, session.active_workspace.to_string()],
    )?;
    tx.commit()
}

fn write_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn write_site_exceptions(conn: &mut Connection, hosts: &[String]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM site_exceptions", [])?;
    for host in hosts {
        tx.execute("INSERT OR IGNORE INTO site_exceptions (host) VALUES (?1)", params![host])?;
    }
    tx.commit()
}

fn write_logins(conn: &mut Connection, logins: &[SavedLogin]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM passwords", [])?;
    for l in logins {
        tx.execute(
            "INSERT OR IGNORE INTO passwords (origin, username, never) VALUES (?1, ?2, ?3)",
            params![l.origin, l.username, l.never as i64],
        )?;
    }
    tx.commit()
}

fn write_bookmarks(conn: &mut Connection, bookmarks: &[SavedBookmark]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM bookmarks", [])?;
    for (i, b) in bookmarks.iter().enumerate() {
        tx.execute(
            "INSERT INTO bookmarks (position, url, title) VALUES (?1, ?2, ?3)",
            params![i as i64, b.url, b.title],
        )?;
    }
    tx.commit()
}

/// 履歴の依頼を1つ書く
fn write_history(conn: &Connection, job: &Job) -> rusqlite::Result<()> {
    match job {
        Job::AddHistory(e) => conn.execute(
            "INSERT OR REPLACE INTO history (id, url, title, visited_at) VALUES (?1, ?2, ?3, ?4)",
            params![e.id, e.url, e.title, e.time],
        )?,
        Job::HistoryTitle(id, title) => conn.execute("UPDATE history SET title = ?2 WHERE id = ?1", params![id, title])?,
        Job::HistoryUrl(id, url) => conn.execute("UPDATE history SET url = ?2 WHERE id = ?1", params![id, url])?,
        Job::DeleteHistory(id) => conn.execute("DELETE FROM history WHERE id = ?1", params![id])?,
        Job::ClearHistory => conn.execute("DELETE FROM history", [])?,
        _ => 0,
    };
    Ok(())
}

fn write_loop(mut conn: Connection, receiver: Receiver<Job>) {
    // 依頼が来るのを待ち、そのとき溜まっている分をまとめて書く
    while let Ok(first) = receiver.recv() {
        let mut session = None;
        let mut bookmarks = None;
        let mut exceptions = None;
        let mut logins = None;
        let mut settings = Vec::new();
        let mut history = Vec::new();
        for job in std::iter::once(first).chain(receiver.try_iter()) {
            match job {
                // ワークスペースとタブ・ブックマークは、最後のものだけでよい
                Job::Session(s) => session = Some(s),
                Job::Bookmarks(b) => bookmarks = Some(b),
                Job::SiteExceptions(h) => exceptions = Some(h),
                Job::Logins(l) => logins = Some(l),
                Job::Setting(key, value) => settings.push((key, value)),
                // 履歴は、来た順に書く
                other => history.push(other),
            }
        }
        for (key, value) in settings {
            if let Err(e) = write_setting(&conn, &key, &value) {
                eprintln!("設定を保存できませんでした({key}): {e}");
            }
        }
        if !history.is_empty() {
            // まとめて1つの書き込みにする(1件ずつだと、ページを開くたびにディスクへ書きに行くため)
            let result = conn.execute_batch("BEGIN").and_then(|_| {
                for job in &history {
                    write_history(&conn, job)?;
                }
                conn.execute_batch("COMMIT")
            });
            if let Err(e) = result {
                let _ = conn.execute_batch("ROLLBACK");
                eprintln!("履歴を保存できませんでした: {e}");
            }
        }
        if let Some(bookmarks) = bookmarks
            && let Err(e) = write_bookmarks(&mut conn, &bookmarks)
        {
            eprintln!("ブックマークを保存できませんでした: {e}");
        }
        if let Some(hosts) = exceptions
            && let Err(e) = write_site_exceptions(&mut conn, &hosts)
        {
            eprintln!("止めないサイトを保存できませんでした: {e}");
        }
        if let Some(logins) = logins
            && let Err(e) = write_logins(&mut conn, &logins)
        {
            eprintln!("パスワードの一覧を保存できませんでした: {e}");
        }
        if let Some(session) = session
            && let Err(e) = write_session(&mut conn, &session)
        {
            eprintln!("ワークスペースとタブを保存できませんでした: {e}");
        }
    }
}
