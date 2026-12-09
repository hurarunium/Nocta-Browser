//! ホームの世界観の中身(設計書「ホーム」。P-16)。プロフィールのフォルダの home/ から読む。リポジトリには入れない。
//!
//! - home/home.json: { "name": 世界の名前, "era": 暦の印, "words": [一言, …] }(完成図の型 HomePack と同じ)
//! - home/picture.(png|jpg|jpeg|webp): 自分の絵
//!
//! 画面(screen.html)がホームを出すたびに app://ui/ipc/home で読み直すので、置き換えたら起動し直さなくても出る。
//! 絵は app://ui/home/picture で返す。設定画面で選んだ絵は save_picture で写し、clear_picture で消す(P-18)。
//! home/ が無い・読めないときは、名前・暦・一言を出さない(時計と日付だけ)。

use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

/// 絵として読む名前(この順に探す)
const PICTURES: [(&str, &str); 4] = [
    ("picture.png", "image/png"),
    ("picture.jpg", "image/jpeg"),
    ("picture.jpeg", "image/jpeg"),
    ("picture.webp", "image/webp"),
];

/// 読む大きさの上限(これより大きいものは読まない)
const PACK_MAX_BYTES: u64 = 256 * 1024;
const PICTURE_MAX_BYTES: u64 = 20 * 1024 * 1024;

/// 文字の長さの上限(文字数)と、一言の数の上限
const TEXT_MAX: usize = 200;
const WORDS_MAX: usize = 1000;

fn home_dir() -> Option<PathBuf> {
    super::profile_dir().map(|root| root.join("home"))
}

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().chars().take(TEXT_MAX).collect()
}

/// home.json を読み、形を確かめて返す。無い・読めない・形が違うときは None
fn read_pack() -> Option<Value> {
    let path = home_dir()?.join("home.json");
    if std::fs::metadata(&path).ok()?.len() > PACK_MAX_BYTES {
        eprintln!("home/home.json が大きすぎるので読みません");
        return None;
    }
    let raw = std::fs::read_to_string(&path).ok()?;
    let value: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(e) => {
            eprintln!("home/home.json を読めませんでした: {e}");
            return None;
        }
    };
    let words: Vec<String> = value
        .get("words")
        .and_then(Value::as_array)
        .map(|words| {
            words
                .iter()
                .filter_map(Value::as_str)
                .map(|w| w.chars().take(TEXT_MAX).collect::<String>())
                .filter(|w| !w.trim().is_empty())
                .take(WORDS_MAX)
                .collect()
        })
        .unwrap_or_default();
    Some(json!({ "name": text(value.get("name")), "era": text(value.get("era")), "words": words }))
}

/// 絵のファイル(あれば)
fn picture_path() -> Option<(PathBuf, &'static str)> {
    let dir = home_dir()?;
    PICTURES.iter().map(|(name, mime)| (dir.join(name), *mime)).find(|(path, _)| path.is_file())
}

/// 画面に返す中身: { pack: HomePack | null, picture: 絵の版(変わったら読み直すための数) | null }
pub fn info_json() -> String {
    let picture = picture_path().and_then(|(path, _)| {
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        Some(modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
    });
    json!({ "pack": read_pack(), "picture": picture }).to_string()
}

/// 先頭のバイトから、絵の種類(拡張子)を決める。PNG・JPEG・WebP だけ
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// 設定画面で選んだ絵を、home/picture.<拡張子> に写す。ほかの拡張子の古い絵は消す。
/// 形が違う・大きすぎるときは、理由を返す(何も書かない)
pub fn save_picture(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() as u64 > PICTURE_MAX_BYTES {
        return Err("絵が大きすぎます(20MBまで)");
    }
    let ext = picture_kind(bytes).ok_or("PNG・JPEG・WebP の絵を選んでください")?;
    let dir = home_dir().ok_or("プロフィールのフォルダがありません")?;
    std::fs::create_dir_all(&dir).map_err(|_| "home/ を作れませんでした")?;
    // 書きかけの絵を読まないよう、別の名前で書いてから置き換える
    let target = dir.join(format!("picture.{ext}"));
    let temp = dir.join(format!("picture.{ext}.part"));
    std::fs::write(&temp, bytes).map_err(|_| "絵を書けませんでした")?;
    std::fs::rename(&temp, &target).map_err(|_| "絵を置けませんでした")?;
    for (name, _) in PICTURES {
        let path = dir.join(name);
        if path != target && path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

/// 自分の絵を外す(home/ の絵を消す。home.json は残す)
pub fn clear_picture() {
    let Some(dir) = home_dir() else { return };
    for (name, _) in PICTURES {
        let path = dir.join(name);
        if path.is_file() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 絵の中身と種類。無い・大きすぎるときは None
pub fn picture() -> Option<(&'static str, Vec<u8>)> {
    let (path, mime) = picture_path()?;
    if std::fs::metadata(&path).ok()?.len() > PICTURE_MAX_BYTES {
        eprintln!("home/ の絵が大きすぎるので読みません");
        return None;
    }
    Some((mime, std::fs::read(path).ok()?))
}
