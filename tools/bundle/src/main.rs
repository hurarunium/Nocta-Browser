//! Nocta を、起動できる形(CEFの本体を並べたフォルダ、Macでは .app)にまとめる道具。
//! 使い方: `cargo run -p bundle -- [--release]`(出力先は リポジトリ直下の bundle/)

use std::path::{Path, PathBuf};

/// まとめる対象のパッケージ名(= cargo が作る実行ファイル・DLLの名前)。cargo の名前は小文字にする
const PACKAGE: &str = "nocta";
/// 人に見せる名前(Windowsの Nocta.exe、Macの Nocta.app とメニュー・Dock の名前)
const APP_NAME: &str = "Nocta";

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
    let built = cef::build_util::win::build_bundle(output, PACKAGE, release)?;
    // cef-rs は nocta.exe として置くので、Nocta.exe に名前を変える。
    // bootstrap.exe は、自分と同じ名前の DLL(Nocta.dll)を読む。Windowsは大文字と小文字を区別しないので nocta.dll が読まれる
    let exe = rename_case(&built, &format!("{APP_NAME}.exe"))?;
    // アイコンは tools/icon で作る(cargo run -p icon)
    let ico = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../app/resources/icon/nocta.ico");
    win_icon::replace(&exe, &std::fs::read(&ico)?)?;
    Ok(exe)
}

/// Nocta.exe のアイコンを差し替える。
/// Nocta.exe は CEF の bootstrap.exe を写したもので、CEF のアイコンが
/// グループ 32512・アイコン 1〜8・言語 0x409(英語)で入っている。同じ番号と言語で上書きする。
#[cfg(target_os = "windows")]
mod win_icon {
    use anyhow::{Context, bail};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW};

    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const GROUP_ID: u16 = 32512;
    /// もとからあるアイコンの数。これより少ないときは、余った番号を消す
    const ORIGINAL_ICONS: u16 = 8;
    const LANGUAGE: u16 = 0x409;

    /// 番号で指すリソースの名前(MAKEINTRESOURCE と同じ)
    fn id(value: u16) -> *const u16 {
        value as usize as *const u16
    }

    pub fn replace(exe: &Path, ico: &[u8]) -> anyhow::Result<()> {
        // .ico の見出し: 予約(2)・種類(2)・数(2)、続いて1つ16バイトの項目
        let count = u16::from_le_bytes([ico[4], ico[5]]);
        if ico.len() < 6 + 16 * count as usize || count > ORIGINAL_ICONS {
            bail!(".ico の形が想定と違います");
        }
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let update = unsafe { BeginUpdateResourceW(path.as_ptr(), 0) };
        if update.is_null() {
            bail!("{} を書き換える準備ができませんでした", exe.display());
        }

        let mut group = Vec::new();
        group.extend_from_slice(&[0, 0, 1, 0]);
        group.extend_from_slice(&count.to_le_bytes());
        let mut ok = true;
        for index in 0..count as usize {
            let entry = &ico[6 + 16 * index..6 + 16 * (index + 1)];
            let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            let image = ico.get(offset..offset + size).context(".ico の中身が足りません")?;
            let icon_id = index as u16 + 1;
            ok &= unsafe {
                UpdateResourceW(update, id(RT_ICON), id(icon_id), LANGUAGE, image.as_ptr().cast(), size as u32)
            } != 0;
            // グループの項目は、.ico の項目の先頭12バイトに、場所の代わりに番号(2バイト)を付けたもの
            group.extend_from_slice(&entry[..12]);
            group.extend_from_slice(&icon_id.to_le_bytes());
        }
        for icon_id in count + 1..=ORIGINAL_ICONS {
            ok &= unsafe { UpdateResourceW(update, id(RT_ICON), id(icon_id), LANGUAGE, std::ptr::null(), 0) } != 0;
        }
        ok &= unsafe {
            UpdateResourceW(update, id(RT_GROUP_ICON), id(GROUP_ID), LANGUAGE, group.as_ptr().cast(), group.len() as u32)
        } != 0;

        // 1つでも失敗したら、書き換えを捨てる
        let ended = unsafe { EndUpdateResourceW(update, if ok { 0 } else { 1 }) } != 0;
        if !ok || !ended {
            bail!("{} のアイコンを差し替えられませんでした", exe.display());
        }
        println!("アイコンを差し替えた: {}", exe.display());
        Ok(())
    }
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
        identifier: format!("com.hurarunium.{PACKAGE}"),
        display_name: APP_NAME.to_string(),
        development_region: "English".to_string(),
        version: semver::Version::new(0, 1, 0),
    };
    // 前回の .app を消してから作る。cef-rs は前回の実行ファイルの上へ書き込むが、
    // Macは同じファイルの前の署名を覚えていて、書き換えた実行ファイルを起動直後に止める(SIGKILL、終了コード137)
    let previous = output.join(format!("{APP_NAME}.app"));
    if previous.exists() {
        std::fs::remove_dir_all(&previous)?;
    }
    // 中の実行ファイルは nocta のまま(補助のプロセス「nocta Helper」を、この名前から探すため)。
    // 外から見える .app の名前だけを Nocta.app にする
    let built = build_bundle(output, PACKAGE, info)?;
    rename_case(&built, &format!("{APP_NAME}.app"))
}

/// まとめたもの(ファイルか .app)を、同じフォルダの中で `name` に名前を変える。
/// WindowsとMacは大文字と小文字を区別しないので、前回の Nocta.exe・Nocta.app があれば、
/// cef-rs はそこへ上書きしている。名前の違いが大文字と小文字だけでも変えられる
fn rename_case(built: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let target = built.with_file_name(name);
    std::fs::rename(built, &target)?;
    Ok(target)
}
