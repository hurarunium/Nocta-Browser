//! Windowsでサンドボックスを使うときの入口。
//! CEFの bootstrap.exe(browser.exe に名前を変えて置く)が、このDLLの `RunWinMain` を呼ぶ。

#[cfg(all(target_os = "windows", feature = "sandbox"))]
pub mod shared;
#[cfg(all(target_os = "windows", feature = "sandbox"))]
mod win;
