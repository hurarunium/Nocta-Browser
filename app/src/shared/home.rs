//! ホームの世界観の中身(設計書「ホーム」。P-16)。プロフィールのフォルダの home/ から読む。リポジトリには入れない。
//!
//! - home/home.json: { "name": 世界の名前, "era": 暦の印, "words": [一言, …] }(完成図の型 HomePack と同じ)
//! - home/picture.(png|jpg|jpeg|webp): 自分の絵
//!
//! 画面(screen.html)がホームを出すたびに app://ui/ipc/home で読み直すので、置き換えたら起動し直さなくても出る。
//! 絵は app://ui/home/picture で返す。home/ が無い・読めないときは、名前・暦・一言を出さない(時計と日付だけ)。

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

/// 絵の中身と種類。無い・大きすぎるときは None
pub fn picture() -> Option<(&'static str, Vec<u8>)> {
    let (path, mime) = picture_path()?;
    if std::fs::metadata(&path).ok()?.len() > PICTURE_MAX_BYTES {
        eprintln!("home/ の絵が大きすぎるので読みません");
        return None;
    }
    Some((mime, std::fs::read(path).ok()?))
}
