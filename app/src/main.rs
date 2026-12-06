#![cfg_attr(
    all(not(debug_assertions), not(feature = "sandbox"), target_os = "windows"),
    windows_subsystem = "windows"
)]

pub mod shared;

// サンドボックスなし(または Windows以外)の入口
#[cfg(not(all(feature = "sandbox", target_os = "windows")))]
fn main() -> Result<(), &'static str> {
    let _library = shared::load_cef();

    let args = cef::args::Args::new();
    let Some(cmd_line) = args.as_cmd_line() else {
        return Err("コマンドラインを読めませんでした");
    };

    shared::run_main(args.as_main_args(), &cmd_line, std::ptr::null_mut());
    Ok(())
}

// Windowsでサンドボックスを使うときは、bootstrap.exe(Nocta.exe)から nocta.dll を起動する
#[cfg(all(feature = "sandbox", target_os = "windows"))]
fn main() -> Result<(), &'static str> {
    Err("サンドボックスありのWindowsでは、`cargo run -p bundle` でまとめた bundle/Nocta.exe から起動してください")
}
