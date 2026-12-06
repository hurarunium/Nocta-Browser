//! Nocta のアイコンを、元の絵(ui/src/assets/nocta.svg)から作る道具。
//! 使い方: `cargo run -p icon`(絵を変えたときだけ動かし、できたファイルはリポジトリに入れる)
//!
//! 作るもの(app/resources/ の下):
//! - `icon/nocta.ico` … Windows の Nocta.exe に入れるアイコン(まとめる処理 tools/bundle が差し替える)
//! - `icon/nocta-{16,32,64}.png` … 窓とタスクバーのアイコン(app/src/shared/app.rs が埋め込む)
//! - `mac/nocta.icns` … Mac の .app のアイコン(cef-rs の build_bundle が Info.plist に書く)

use anyhow::Context;
use resvg::{tiny_skia, usvg};
use std::path::{Path, PathBuf};

/// 元の絵の大きさ(viewBox は 0 0 64 64)
const SOURCE_SIZE: f32 = 64.0;

/// Windows の .ico に入れる大きさ。Nocta.exe(bootstrap.exe)にもとからある CEF のアイコンも8つなので、同じ数にする
const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// 窓のアイコンに使う大きさ(小さいアイコンの 1倍・2倍、大きいアイコンの 2倍)
const WINDOW_SIZES: [u32; 3] = [16, 32, 64];

/// Mac の .icns の中身(種類の4文字と、大きさ)。どれも PNG で入れる
const ICNS_ENTRIES: [(&[u8; 4], u32); 10] = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"ic11", 32),   // 16 の 2倍
    (b"ic12", 64),   // 32 の 2倍
    (b"ic07", 128),
    (b"ic13", 256),  // 128 の 2倍
    (b"ic08", 256),
    (b"ic14", 512),  // 256 の 2倍
    (b"ic09", 512),
    (b"ic10", 1024), // 512 の 2倍
];

/// Mac のアイコンは、Apple の型に合わせて、1024 の中に 824 の四角を置き、周りを空ける
const MAC_BODY: f32 = 824.0 / 1024.0;

fn main() -> anyhow::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let svg_path = root.join("ui/src/assets/nocta.svg");
    let svg = std::fs::read(&svg_path).with_context(|| format!("{} を読めませんでした", svg_path.display()))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())?;

    let icon_dir = root.join("app/resources/icon");
    let mac_dir = root.join("app/resources/mac");
    std::fs::create_dir_all(&icon_dir)?;
    std::fs::create_dir_all(&mac_dir)?;

    // Windows: 四角を、絵の大きさいっぱいに描く
    let ico_images = ICO_SIZES
        .iter()
        .map(|&size| Ok((size, render(&tree, size, 1.0)?)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    write(&icon_dir.join("nocta.ico"), &ico(&ico_images))?;

    for size in WINDOW_SIZES {
        write(&icon_dir.join(format!("nocta-{size}.png")), &render(&tree, size, 1.0)?)?;
    }

    // Mac: 周りを空けて描く
    let icns_images = ICNS_ENTRIES
        .iter()
        .map(|&(kind, size)| Ok((kind, render(&tree, size, MAC_BODY)?)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    write(&mac_dir.join("nocta.icns"), &icns(&icns_images))?;

    Ok(())
}

/// 絵を `size` の正方形の PNG に描く。`body` は、正方形のうち絵が占める割合(残りは透明の余白)
fn render(tree: &usvg::Tree, size: u32, body: f32) -> anyhow::Result<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("画像を用意できませんでした")?;
    let scale = size as f32 * body / SOURCE_SIZE;
    let offset = size as f32 * (1.0 - body) / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(offset, offset);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Ok(pixmap.encode_png()?)
}

/// .ico を組み立てる(中身はどれも PNG。Windows Vista 以降で読める)
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // 予約
    out.extend_from_slice(&1u16.to_le_bytes()); // 1 = アイコン
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        // 256 は 0 と書く決まり
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // 面の数
        out.extend_from_slice(&32u16.to_le_bytes()); // 色のビット数
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}

/// .icns を組み立てる(長さは、どれもビッグエンディアン)
fn icns(images: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let body_len: usize = images.iter().map(|(_, png)| 8 + png.len()).sum();
    let mut out = Vec::new();
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&((8 + body_len) as u32).to_be_bytes());
    for (kind, png) in images {
        out.extend_from_slice(*kind);
        out.extend_from_slice(&((8 + png.len()) as u32).to_be_bytes());
        out.extend_from_slice(png);
    }
    out
}

fn write(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    std::fs::write(path, data).with_context(|| format!("{} に書けませんでした", path.display()))?;
    println!("作った: {}", path.display());
    Ok(())
}
