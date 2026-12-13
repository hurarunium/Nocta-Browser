//! Nocta を、起動できる形(CEFの本体を並べたフォルダ、Macでは .app)にまとめる道具。
//! 使い方: `cargo run -p bundle -- [--release]`
//! 出力先は リポジトリ直下の bundle/。リリース版は bundle/release/ に分ける
//! (普段使いの版を、デバッグ版のビルドで消さないため)

use std::path::{Path, PathBuf};

/// まとめる対象のパッケージ名(= cargo が作る実行ファイル・DLLの名前)。cargo の名前は小文字にする
const PACKAGE: &str = "nocta";
/// 人に見せる名前(Windowsの Nocta.exe、Macの Nocta.app とメニュー・Dock の名前)
const APP_NAME: &str = "Nocta";

fn main() -> anyhow::Result<()> {
    let release = std::env::args().any(|arg| arg == "--release");

    // リポジトリ直下の bundle/ に出す。リリース版は、その中の release/ に出す
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../bundle")
        .canonicalize()
        .or_else(|_| {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bundle");
            std::fs::create_dir_all(&path)?;
            path.canonicalize()
        })?;
    let output = if release { output.join("release") } else { output };
    std::fs::create_dir_all(&output)?;

    if release {
        publish::hide_local_paths();
    }
    let path = build(&output, release)?;
    println!("起動するもの: {}", path.display());
    Ok(())
}

/// リポジトリの直下
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// リリース版を、人に配れる形に整える
mod publish {
    use anyhow::{Context, bail};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// 配るときに添える、Rust の依存のライセンスの一覧のファイル名
    pub const THIRD_PARTY: &str = "THIRD-PARTY-LICENSES.html";

    /// 実行ファイルに、ビルドした人の場所(ユーザー名を含むパス)を残さない。
    /// Rust はエラー表示のためにソースのパスを埋め込むので、依存のパス(Cargo のレジストリ)を `/cargo` に、
    /// 標準ライブラリのパス(rustup。rust-src が入っていると、仮のパスが手元の実物のパスに置き換わる)を `/rustup` に置き換えさせる。
    /// 環境変数は、この道具から起動する cargo のビルドへ引き継がれる
    pub fn hide_local_paths() {
        // 環境変数が無ければ、ホームの下の既定の場所
        let home_dir = |var: &str, default: &str| {
            std::env::var_os(var).map(PathBuf::from).or_else(|| {
                let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
                std::env::var_os(home).map(|path| PathBuf::from(path).join(default))
            })
        };
        // CARGO_ENCODED_RUSTFLAGS は区切りが 0x1f なので、パスに空白があっても割れない。
        // これがあると RUSTFLAGS は読まれないので、RUSTFLAGS の分も写して足す
        let mut flags: Vec<String> = match std::env::var("CARGO_ENCODED_RUSTFLAGS") {
            Ok(encoded) if !encoded.is_empty() => encoded.split('\x1f').map(String::from).collect(),
            _ => std::env::var("RUSTFLAGS").unwrap_or_default().split_whitespace().map(String::from).collect(),
        };
        if let Some(cargo_home) = home_dir("CARGO_HOME", ".cargo") {
            flags.push(format!("--remap-path-prefix={}=/cargo", cargo_home.display()));
        }
        if let Some(rustup_home) = home_dir("RUSTUP_HOME", ".rustup") {
            flags.push(format!("--remap-path-prefix={}=/rustup", rustup_home.display()));
        }
        // SAFETY: 起動してすぐの、ほかのスレッドがまだ無いときに呼ぶ
        unsafe { std::env::set_var("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f")) };
    }

    /// 配るときに添えるライセンスを `dir` に置く: Nocta 自身の LICENSE と、Rust の依存の一覧。
    /// 依存の一覧は cargo-about で作る(about.toml・about.hbs)。Chromium などの分は CEF の CREDITS.html にある
    pub fn write_licenses(dir: &Path) -> anyhow::Result<()> {
        let root = super::root();
        std::fs::copy(root.join("LICENSE"), dir.join("LICENSE.txt"))?;
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = Command::new(cargo);
        command
            .current_dir(&root)
            .args(["about", "generate", "--fail", "--manifest-path", "app/Cargo.toml", "--config", "about.toml"])
            .arg("--output-file")
            .arg(dir.join(THIRD_PARTY))
            .arg("about.hbs");
        let status = command
            .status()
            .context("cargo-about を起動できませんでした(cargo install cargo-about --locked --features cli で入れてください)")?;
        if !status.success() {
            bail!("依存のライセンスの一覧を作れませんでした(cargo-about が失敗しました)");
        }
        println!("ライセンスを置いた: {}", dir.display());
        Ok(())
    }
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
    if release {
        publish::write_licenses(output)?;
    }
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
    use cef::build_util::mac::*;
    let info = BundleInfo {
        name: APP_NAME.to_string(),
        identifier: format!("com.hurarunium.{PACKAGE}"),
        display_name: APP_NAME.to_string(),
        development_region: "English".to_string(),
        version: mac_release::app_version()?,
    };
    // リリース版は、ビルドが通ってから前回の .app を消す(失敗しても、使っている版が残るようにする)
    if release {
        mac_release::cargo_build()?;
    }
    // 前回の .app を消してから作る。cef-rs は前回の実行ファイルの上へ書き込むが、
    // Macは同じファイルの前の署名を覚えていて、書き換えた実行ファイルを起動直後に止める(SIGKILL、終了コード137)
    let previous = output.join(format!("{APP_NAME}.app"));
    if previous.exists() {
        std::fs::remove_dir_all(&previous)?;
    }
    // 中の実行ファイルは nocta のまま(補助のプロセス「nocta Helper」を、この名前から探すため)。
    // 外から見える .app の名前だけを Nocta.app にする
    let built = if release {
        // cef-rs の build_bundle は target/debug だけをまとめるので、ビルドは自分で行い、まとめる所だけを使う
        bundle(
            output,
            &mac_release::target_dir().join("release"),
            PACKAGE,
            mac_release::HELPER,
            Some(root().join("app/resources")),
            info,
        )?
    } else {
        build_bundle(output, PACKAGE, info)?
    };
    let app = rename_case(&built, &format!("{APP_NAME}.app"))?;
    if release {
        // 署名は中身を封じ込めるので、ライセンスは署名の前に置く
        publish::write_licenses(&app.join("Contents/Resources"))?;
        mac_release::sign(&app)?;
    }
    Ok(app)
}

/// Macのリリース版のビルドと署名
#[cfg(target_os = "macos")]
mod mac_release {
    use super::{PACKAGE, root};
    use anyhow::{Context, bail};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// 補助のプロセスの実行ファイルの名前(app/Cargo.toml の helper_name と同じ)
    pub const HELPER: &str = "nocta_helper";

    /// cargo のビルドの出力先
    pub fn target_dir() -> PathBuf {
        std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| root().join("target"))
    }

    /// Nocta の版(app/Cargo.toml の version)。Info.plist に書く
    pub fn app_version() -> anyhow::Result<semver::Version> {
        let manifest = std::fs::read_to_string(root().join("app/Cargo.toml"))?;
        let version = manifest
            .lines()
            .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
            .context("app/Cargo.toml に版がありません")?;
        Ok(semver::Version::parse(version)?)
    }

    /// 本体と補助を、リリース版でビルドする
    pub fn cargo_build() -> anyhow::Result<()> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        run(Command::new(cargo).current_dir(root()).args([
            "build", "--release", "-p", PACKAGE, "--bin", PACKAGE, "--bin", HELPER,
        ]))
    }

    /// 中身から順に署名する(外側の署名は、中身の署名を封じ込めるため)。
    /// 環境変数 NOCTA_SIGN_IDENTITY に証明書の名前があればそれで、無ければ仮の署名(-)にする
    pub fn sign(app: &Path) -> anyhow::Result<()> {
        let identity = std::env::var("NOCTA_SIGN_IDENTITY").unwrap_or_else(|_| "-".to_string());
        let frameworks = app.join("Contents/Frameworks");
        let framework = frameworks.join("Chromium Embedded Framework.framework");

        // フレームワークの中のライブラリ → フレームワーク → 補助 → 本体
        let mut targets = files_with_extension(&framework.join("Libraries"), "dylib")?;
        targets.push(framework);
        targets.extend(files_with_extension(&frameworks, "app")?);
        targets.push(app.to_path_buf());
        for target in &targets {
            run(Command::new("codesign").args(["--force", "--sign", &identity]).arg(target))?;
        }
        run(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(app))
    }

    fn files_with_extension(dir: &Path, extension: &str) -> anyhow::Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == extension) {
                found.push(path);
            }
        }
        Ok(found)
    }

    fn run(command: &mut Command) -> anyhow::Result<()> {
        let status = command.status().with_context(|| format!("{command:?} を起動できませんでした"))?;
        if !status.success() {
            bail!("{command:?} が失敗しました");
        }
        Ok(())
    }
}

/// まとめたもの(ファイルか .app)を、同じフォルダの中で `name` に名前を変える。
/// WindowsとMacは大文字と小文字を区別しないので、前回の Nocta.exe・Nocta.app があれば、
/// cef-rs はそこへ上書きしている。名前の違いが大文字と小文字だけでも変えられる
fn rename_case(built: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let target = built.with_file_name(name);
    std::fs::rename(built, &target)?;
    Ok(target)
}
