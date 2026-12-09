//! 保存(設計書「保存」)。プロフィールのフォルダの nocta.sqlite に、ワークスペースとタブ・設定を置く。
//! Phase 3 では、ワークスペースとタブ(URL・タイトル・ファビコンと並び順だけ)と、設定のキーと値。
//! ブックマーク・履歴などの表は、それぞれの Phase で足す。
//!
//! 読むのは起動したときに1回だけ(本体のスレッド)。書くのは専用のスレッドで行い、UIのスレッドを止めない。
//! 書き込みの依頼が続けて来たら、ワークスペースとタブは最後のものだけを書く。

use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

/// 表の形の版。形を変えたら上げ、migrate で古い形から移す
const SCHEMA_VERSION: i32 = 1;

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

/// 起動したときに読み込んだもの
#[derive(Debug, Default)]
pub struct Loaded {
    pub session: Option<Session>,
    pub settings: Vec<(String, String)>,
}

enum Job {
    Session(Session),
    Setting(String, String),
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

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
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
    Ok(Loaded { session, settings })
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

fn write_loop(mut conn: Connection, receiver: Receiver<Job>) {
    // 依頼が来るのを待ち、そのとき溜まっている分をまとめて書く
    while let Ok(first) = receiver.recv() {
        let mut session = None;
        let mut settings = Vec::new();
        for job in std::iter::once(first).chain(receiver.try_iter()) {
            match job {
                // ワークスペースとタブは、最後のものだけでよい
                Job::Session(s) => session = Some(s),
                Job::Setting(key, value) => settings.push((key, value)),
            }
        }
        for (key, value) in settings {
            if let Err(e) = write_setting(&conn, &key, &value) {
                eprintln!("設定を保存できませんでした({key}): {e}");
            }
        }
        if let Some(session) = session
            && let Err(e) = write_session(&mut conn, &session)
        {
            eprintln!("ワークスペースとタブを保存できませんでした: {e}");
        }
    }
}
