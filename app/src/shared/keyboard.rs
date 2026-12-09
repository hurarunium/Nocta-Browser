//! キーの操作を、ページより先に受け取る(設計書「キーボードの近道」)。
//! 最小の形(Alloy)には、Chromeのようなショートカットが付いていないので、自分で受け取って動かす。
//! どのブラウザ(上の帯・左の帯・画面・メニュー・ページ)に焦点があっても、同じように効く。
//!
//! Ctrl(Macは ⌘)と: T 新しいタブ・W タブを閉じる・L URL欄へ・R 再読み込み・Shift+T 閉じたタブを開き直す・
//! +/-/0 拡大・縮小。Ctrl+Tab / Ctrl+Shift+Tab 次・前のタブ(Macも Ctrl)。F12 開発者ツール。
//! 全画面: Mac は ⌃⌘F、Windows は F11

use super::navigation;
use super::state;
use super::tabs;
use super::tools::{self, ZoomKind};
use super::window;
use cef::*;

/// 修飾キーの印(`cef_event_flags_t` の値)
const SHIFT: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
/// Macの ⌘
const COMMAND: u32 = 1 << 7;

/// Windowsの仮想キーの番号(CEFは、Macでも同じ番号に直して渡す)
const VK_F11: i32 = 0x7A;
const VK_F12: i32 = 0x7B;
const VK_F: i32 = 0x46;
const VK_TAB: i32 = 0x09;
const VK_I: i32 = 0x49;
const VK_L: i32 = 0x4C;
const VK_R: i32 = 0x52;
const VK_T: i32 = 0x54;
const VK_W: i32 = 0x57;
const VK_0: i32 = 0x30;
const VK_NUMPAD0: i32 = 0x60;
const VK_ADD: i32 = 0x6B;
const VK_SUBTRACT: i32 = 0x6D;
/// `;`(日本語の配列で「+」が乗るキー)
const VK_OEM_1: i32 = 0xBA;
/// `=`(英語の配列で「+」が乗るキー)
const VK_OEM_PLUS: i32 = 0xBB;
const VK_OEM_MINUS: i32 = 0xBD;

/// キーの組み合わせで、することの一覧
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    ToggleDevTools,
    Zoom(ZoomKind),
    NewTab,
    CloseTab,
    ReopenTab,
    FocusAddress,
    Reload,
    /// 次(+1)・前(-1)のタブ
    CycleTab(i32),
    ToggleFullscreen,
}


/// 押されたキーから、することを決める。当てはまらなければ None(ページへそのまま渡す)
fn command_for(event: &KeyEvent) -> Option<Command> {
    if event.type_ != KeyEventType::RAWKEYDOWN {
        return None;
    }
    let modifiers = event.modifiers;
    let code = event.windows_key_code;

    // 開発者ツール: F12、または Ctrl+Shift+I(Macは ⌘⌥I)
    if code == VK_F12 {
        return Some(Command::ToggleDevTools);
    }
    let devtools_mods = if cfg!(target_os = "macos") { COMMAND | ALT } else { CONTROL | SHIFT };
    if code == VK_I && modifiers & devtools_mods == devtools_mods {
        return Some(Command::ToggleDevTools);
    }

    // 全画面: Mac は ⌃⌘F、Windows は F11(OS の決まりに合わせる)
    if cfg!(target_os = "macos") {
        if code == VK_F && modifiers & (CONTROL | COMMAND) == (CONTROL | COMMAND) {
            return Some(Command::ToggleFullscreen);
        }
    } else if code == VK_F11 {
        return Some(Command::ToggleFullscreen);
    }

    // 次・前のタブ: Ctrl+Tab・Ctrl+Shift+Tab(Macも Ctrl。Chrome と同じ)
    if code == VK_TAB && modifiers & CONTROL != 0 {
        return Some(Command::CycleTab(if modifiers & SHIFT != 0 { -1 } else { 1 }));
    }

    // ここからは Ctrl(Macは ⌘)との組み合わせ
    let main_mod = if cfg!(target_os = "macos") { COMMAND } else { CONTROL };
    if modifiers & main_mod == 0 {
        return None;
    }
    let shift = modifiers & SHIFT != 0;
    match code {
        VK_T if shift => return Some(Command::ReopenTab),
        VK_T => return Some(Command::NewTab),
        VK_W if !shift => return Some(Command::CloseTab),
        VK_L if !shift => return Some(Command::FocusAddress),
        VK_R if !shift => return Some(Command::Reload),
        _ => {}
    }

    // 拡大・縮小: +・-・0
    match code {
        VK_OEM_PLUS | VK_OEM_1 | VK_ADD => Some(Command::Zoom(ZoomKind::In)),
        VK_OEM_MINUS | VK_SUBTRACT => Some(Command::Zoom(ZoomKind::Out)),
        VK_0 | VK_NUMPAD0 => Some(Command::Zoom(ZoomKind::Reset)),
        _ => None,
    }
}

/// 押されたキーを扱う。扱ったら true(ページへは渡さない)
fn handle(browser: Option<&mut Browser>, event: Option<&KeyEvent>) -> bool {
    let (Some(browser), Some(event)) = (browser, event) else {
        return false;
    };
    match command_for(event) {
        Some(Command::ToggleDevTools) => {
            tools::toggle_dev_tools(browser);
            true
        }
        Some(Command::Zoom(kind)) => {
            tools::zoom_page(kind, true);
            true
        }
        Some(command) => {
            // タブを変える手順は、キーの受け口の外(UIのスレッドのあと)で動かす
            super::ui_thread::post(move || run(command));
            true
        }
        None => false,
    }
}

/// タブとURL欄のキーを動かす
fn run(command: Command) {
    match command {
        Command::NewTab => tabs::open_new(),
        Command::CloseTab => {
            if let Some(tab) = state::active_tab() {
                tabs::close(tab.id);
            }
        }
        Command::ReopenTab => tabs::reopen(),
        Command::FocusAddress => window::focus_address(),
        Command::Reload => navigation::reload(),
        Command::CycleTab(delta) => tabs::cycle(delta),
        Command::ToggleFullscreen => window::toggle_fullscreen(),
        Command::ToggleDevTools | Command::Zoom(_) => {}
    }
}

wrap_keyboard_handler! {
    pub struct AppKeyboardHandler;

    impl KeyboardHandler {
        // 引数の os_event の型は、OSで違う(Windowsは MSG、Macは生のポインタ)。中身は使わない
        #[cfg(target_os = "windows")]
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut sys::MSG>,
            _is_keyboard_shortcut: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            handle(browser, event) as _
        }

        #[cfg(target_os = "macos")]
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: *mut u8,
            _is_keyboard_shortcut: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            handle(browser, event) as _
        }
    }
}
