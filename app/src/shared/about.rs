//! 設定画面の「Nocta について」から開く、ライセンスの表示。
//!
//! リリース版には、tools/bundle が次のファイルを添える(Windows は Nocta.exe の横、Mac は Contents/Resources):
//! - LICENSE.txt: Nocta 自身のライセンス
//! - THIRD-PARTY-LICENSES.html: Rust の依存のライセンス(cargo-about で作る)
//!
//! Chromium と CEF の分は、CEF が持っている chrome://credits で見せる(両OSで同じに開けるため)。
//! どれも、新しいタブ(ページ用のブラウザ)で開く。ページ用のブラウザには app:// を与えないので、
//! 添えたファイルは file:// で開く。デバッグ版にはファイルが無いので、画面は押せない形で出す。

use super::{tabs, ui_thread};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Nocta 自身のライセンスのファイル名
const LICENSE: &str = "LICENSE.txt";
/// Rust の依存のライセンスの一覧のファイル名(tools/bundle の THIRD_PARTY と同じ)
const THIRD_PARTY: &str = "THIRD-PARTY-LICENSES.html";
/// Chromium と CEF のライセンス
const CREDITS_URL: &str = "chrome://credits";

/// 添えたファイルを置く場所(Windows は実行ファイルの横、Mac は .app の Contents/Resources)
fn license_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if cfg!(target_os = "macos") {
        // Contents/MacOS/nocta → Contents/Resources
        Some(dir.parent()?.join("Resources"))
    } else {
        Some(dir.to_path_buf())
    }
}

/// 添えたファイルの場所。無ければ None(デバッグ版)
fn file(name: &str) -> Option<PathBuf> {
    license_dir().map(|dir| dir.join(name)).filter(|path| path.is_file())
}

/// パスを file:// の URL にする。英数字と一部の記号のほかは、%XX にする
fn file_url(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from(if text.starts_with('/') { "file://" } else { "file:///" });
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// 画面に送る形(ui/src/common/types.ts の AboutState)。添えたファイルがあるか。
/// 状態を送るたびに呼ばれるので、起動して最初の1回だけ調べる(起動の間にファイルは変わらない)
pub fn json() -> Value {
    static FOUND: OnceLock<Value> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            json!({
                "license": file(LICENSE).is_some(),
                "thirdParty": file(THIRD_PARTY).is_some(),
            })
        })
        .clone()
}

/// license・third-party・credits のどれかを、新しいタブで開く。知らない名前やファイルが無ければ false
pub fn open(doc: &str) -> bool {
    let url = match doc {
        "license" => file(LICENSE).map(|path| file_url(&path)),
        "third-party" => file(THIRD_PARTY).map(|path| file_url(&path)),
        "credits" => Some(CREDITS_URL.to_string()),
        _ => None,
    };
    let Some(url) = url else { return false };
    ui_thread::post(move || {
        tabs::open(&url, None, false);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn file_url_windows() {
        assert_eq!(
            file_url(Path::new(r"C:\Program Files\Nocta\LICENSE.txt")),
            "file:///C:/Program%20Files/Nocta/LICENSE.txt"
        );
    }

    #[test]
    fn file_url_unix() {
        assert_eq!(
            file_url(Path::new("/Applications/Nocta.app/Contents/Resources/THIRD-PARTY-LICENSES.html")),
            "file:///Applications/Nocta.app/Contents/Resources/THIRD-PARTY-LICENSES.html"
        );
    }

    #[test]
    fn file_url_encodes_non_ascii() {
        assert_eq!(file_url(Path::new("/a/ノ#.txt")), "file:///a/%E3%83%8E%23.txt");
    }
}
