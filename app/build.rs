//! 広告と追跡の規則(EasyList・EasyPrivacy・日本向けの AdGuard Japanese)を、はじめてビルドしたときに落とし、実行ファイルに同梱する
//! (設計書「広告と追跡」: 初めての起動用に、ビルドに同梱した版を持つ)。
//! 規則の本文はリポジトリに入れない。落とせなかったときは空にして、起動したあとの取得に任せる。

use std::path::Path;

const LISTS: [(&str, &str); 3] = [
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy.txt", "https://easylist.to/easylist/easyprivacy.txt"),
    ("adguard-japanese.txt", "https://filters.adtidy.org/extension/ublock/filters/7.txt"),
];

fn main() {
    // 一度落としたら、build.rs を変えるまで落とし直さない(新しい規則は、起動したあとに取る)
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var("OUT_DIR").expect("OUT_DIR がありません");
    for (name, url) in LISTS {
        let path = Path::new(&out).join(name);
        if path.exists() {
            continue;
        }
        let text = match fetch(url) {
            Ok(text) => text,
            Err(e) => {
                println!("cargo:warning={name} を落とせませんでした。同梱せずにビルドします: {e}");
                String::new()
            }
        };
        std::fs::write(&path, text).expect("規則を書き込めませんでした");
    }
}

fn fetch(url: &str) -> Result<String, String> {
    let mut response = ureq::get(url).header("User-Agent", "Nocta build").call().map_err(|e| e.to_string())?;
    response.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())
}
