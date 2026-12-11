//! ダウンロード(P-12。設計書「ダウンロード」)。
//!
//! - OSの「ダウンロード」フォルダに、尋ねずに保存する。同じ名前があれば「名前 (1).拡張子」のように番号を付ける
//! - 進み具合は、上の帯のボタンと、メニューの窓のパネル(downloads)に出す。一覧は起動している間だけ持つ
//! - 終わったものは、パネルから開く・フォルダで表示できる。途中のものは止められる
//!
//! CEF の知らせ(client.rs の NoctaDownloadHandler)は、UIのスレッドで届く。
//! ロックの順: state.rs は、状態のロックを持ったまま json を呼ぶ。ここからは、ロックを外してから state を呼ぶ。

use super::state;
use cef::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 一覧に残す数(古いものから消す)
const KEEP: usize = 50;
/// ファイル名の長さの上限(文字数)
const NAME_MAX: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Progress,
    Done,
    Canceled,
    Failed,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Self::Progress => "progress",
            Self::Done => "done",
            Self::Canceled => "canceled",
            Self::Failed => "failed",
        }
    }
}

struct Download {
    /// CEF の番号(起動している間だけのもの)
    id: u32,
    name: String,
    path: PathBuf,
    received: i64,
    /// 大きさ(分からなければ0以下)
    total: i64,
    status: Status,
    /// 途中で止めるための口(進んでいる間だけ)
    callback: Option<DownloadItemCallback>,
}

/// 新しいものが先頭
static DOWNLOADS: Mutex<Vec<Download>> = Mutex::new(Vec::new());

fn with<T>(f: impl FnOnce(&mut Vec<Download>) -> T) -> T {
    f(&mut DOWNLOADS.lock().expect("ダウンロードの一覧をロックできませんでした"))
}

/// 途中のダウンロードがあるか
pub fn in_progress() -> bool {
    with(|list| list.iter().any(|d| d.status == Status::Progress))
}

/// OSの「ダウンロード」フォルダ
fn downloads_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(target_os = "windows"))]
    let home = std::env::var_os("HOME");
    home.map(|home| PathBuf::from(home).join("Downloads"))
}

/// ページが勧めた名前を、ファイル名として安全な形にする(フォルダの区切り・OSで使えない文字を外す)
fn safe_name(suggested: &str) -> String {
    let name: String = suggested
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .take(NAME_MAX)
        .collect();
    // 先頭の点(隠しファイル・「..」)と、前後の空白は外す
    let name = name.trim().trim_start_matches('.').trim();
    if name.is_empty() { "download".to_string() } else { name.to_string() }
}

/// 同じ名前のファイル(と、いま落としている途中のもの)があれば、番号を付けた名前にする
fn unique_path(dir: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (0..)
        .map(|n| if n == 0 { dir.join(name) } else { dir.join(format!("{stem} ({n}){ext}")) })
        .find(|path| !path.exists() && !taken.contains(path))
        .expect("使える名前が見つかりませんでした")
}

/// ダウンロードを始める前に、保存する場所を決める。決められなければ None(CEF に任せず、止める)
pub fn path_for(id: u32, suggested: &str) -> Option<PathBuf> {
    let dir = downloads_dir()?;
    let _ = std::fs::create_dir_all(&dir);
    let name = safe_name(suggested);
    let path = with(|list| {
        let taken: Vec<PathBuf> =
            list.iter().filter(|d| d.status == Status::Progress).map(|d| d.path.clone()).collect();
        let path = unique_path(&dir, &name, &taken);
        list.insert(0, Download {
            id,
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name.clone()),
            path: path.clone(),
            received: 0,
            total: 0,
            status: Status::Progress,
            callback: None,
        });
        list.truncate(KEEP);
        path
    });
    Some(path)
}

/// 進み具合が変わったとき。画面に知らせるほど変わったら true
pub fn update(item: &DownloadItem, callback: Option<DownloadItemCallback>) -> bool {
    let id = item.id();
    let status = if item.is_complete() != 0 {
        Status::Done
    } else if item.is_canceled() != 0 {
        Status::Canceled
    } else if item.is_interrupted() != 0 {
        Status::Failed
    } else {
        Status::Progress
    };
    let received = item.received_bytes();
    let total = item.total_bytes();
    with(|list| {
        let Some(d) = list.iter_mut().find(|d| d.id == id) else { return false };
        // 1%ごと(大きさが分からなければ1MBごと)か、状態が変わったときだけ知らせる
        let step = if total > 0 { (total / 100).max(1) } else { 1 << 20 };
        let changed = d.status != status || received / step != d.received / step || total != d.total;
        d.received = received;
        d.total = total;
        d.status = status;
        d.callback = if status == Status::Progress { callback.or(d.callback.take()) } else { None };
        changed
    })
}

/// 途中のダウンロードを止める
pub fn cancel(id: u32) {
    let callback = with(|list| list.iter_mut().find(|d| d.id == id).and_then(|d| d.callback.take()));
    if let Some(callback) = callback {
        callback.cancel();
    }
}

/// 終わったファイルの場所(終わったものだけ)
fn done_path(id: u32) -> Option<PathBuf> {
    with(|list| list.iter().find(|d| d.id == id && d.status == Status::Done).map(|d| d.path.clone()))
        .filter(|path| path.is_file())
}

/// 終わったファイルを、OSの決まったアプリで開く
pub fn open(id: u32) {
    let Some(path) = done_path(id) else { return };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(&path).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("explorer").arg(&path).spawn();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = std::process::Command::new("xdg-open").arg(&path).spawn();
    if let Err(e) = result {
        eprintln!("ダウンロードしたファイルを開けませんでした: {e}");
    }
}

/// 終わったファイルを、フォルダで選んだ形で見せる
pub fn reveal(id: u32) {
    let Some(path) = done_path(id) else { return };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg("-R").arg(&path).spawn();
    #[cfg(target_os = "windows")]
    let result = {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(&path);
        std::process::Command::new("explorer").arg(arg).spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(&path)).spawn();
    if let Err(e) = result {
        eprintln!("ダウンロードのフォルダを開けませんでした: {e}");
    }
}

/// 一覧から、終わったもの(完了・中止・失敗)を消す。ファイルは消さない
pub fn clear_finished() {
    with(|list| list.retain(|d| d.status == Status::Progress));
    state::broadcast();
}

/// 画面に送る形(ui/src/common/types.ts の DownloadState)。新しいものが先頭
pub fn json() -> Value {
    with(|list| {
        list.iter()
            .map(|d| json!({ "id": d.id, "name": d.name, "received": d.received, "total": d.total, "status": d.status.name() }))
            .collect()
    })
}
