//! ブラウザを、起動できる形(CEFの本体を並べたフォルダ、Macでは .app)にまとめる道具。
//! 使い方: `cargo run -p bundle -- [--release]`(出力先は リポジトリ直下の bundle/)

use std::path::PathBuf;

/// まとめる対象のパッケージ名(= 実行ファイルの名前)
const APP_NAME: &str = "browser";

fn main() -> anyhow::Result<()> {
    let release = std::env::args().any(|arg| arg == "--release");

    // リポジトリ直下の bundle/ に出す
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../bundle")
        .canonicalize()
        .or_else(|_| {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bundle");
            std::fs::create_dir_all(&path)?;
            path.canonicalize()
        })?;

    let path = build(&output, release)?;
    println!("起動するもの: {}", path.display());
    Ok(())
}

#[cfg(target_os = "windows")]
fn build(output: &std::path::Path, release: bool) -> anyhow::Result<PathBuf> {
    Ok(cef::build_util::win::build_bundle(output, APP_NAME, release)?)
}

#[cfg(target_os = "macos")]
fn build(output: &std::path::Path, release: bool) -> anyhow::Result<PathBuf> {
    // cef-rs の build_bundle は、デバッグ版(target/debug)だけをまとめる
    if release {
        anyhow::bail!("Macの --release は、まだ用意していません(cef-rsの build_bundle がデバッグ版だけをまとめるため)");
    }
    use cef::build_util::mac::*;
    let info = BundleInfo {
        name: APP_NAME.to_string(),
        identifier: format!("com.hurarunium.{APP_NAME}"),
        display_name: APP_NAME.to_string(),
        development_region: "English".to_string(),
        version: semver::Version::new(0, 1, 0),
    };
    Ok(build_bundle(output, APP_NAME, info)?)
}
