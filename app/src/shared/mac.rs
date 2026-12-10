//! Macだけで要る、NSApplicationの準備。
//! CEFは、NSApplicationが CefAppProtocol を持つことを求める。
//! 作りは cef-rs の作例 cefsimple の `src/mac/mod.rs` を下敷きにしている。
//! 作例と違い、メニューは .xib を使わずにコードで作る(リソースを持たないため)。

use super::window;
use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, extern_methods,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSApp, NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSEvent, NSMenu,
    NSMenuItem,
};
use objc2_foundation::{NSString, ns_string};
use std::cell::Cell;

/// `BrowserApplication` の持つ値
#[derive(Default)]
pub struct BrowserApplicationIvars {
    handling_send_event: Cell<Bool>,
}

define_class!(
    /// CEFの求める CefAppProtocol を持たせた、NSApplicationの子のクラス
    #[unsafe(super(NSApplication))]
    #[ivars = BrowserApplicationIvars]
    pub struct BrowserApplication;

    impl BrowserApplication {
        #[unsafe(method(sendEvent:))]
        unsafe fn send_event(&self, event: &NSEvent) {
            let was_sending_event = self.is_handling_send_event();
            if !was_sending_event {
                self.set_handling_send_event(true);
            }

            let _: () = msg_send![super(self), sendEvent: event];

            if !was_sending_event {
                self.set_handling_send_event(false);
            }
        }

        /// 「終了」(⌘Q、Dockのメニュー、ログアウトなど)の入口。
        /// 既定の処理は exit() でプロセスを止めてしまい、Chromiumの後片付けが走らない。
        /// そのため、窓を閉じるよう頼むだけにする。ブラウザがすべて閉じると、
        /// `client.rs` の on_before_close がメッセージループを抜け、main() に戻って終わる
        #[unsafe(method(terminate:))]
        unsafe fn terminate(&self, _sender: Option<&AnyObject>) {
            window::close();
        }

        /// ページの「離れますか」を取り消したとき、Chromium が NSApp に呼ぶ。無いと、その場で落ちる。
        /// 終了の途中なら、終了を取りやめる(quit.rs)
        #[unsafe(method(cancelTerminate:))]
        unsafe fn cancel_terminate(&self, _sender: Option<&AnyObject>) {
            super::quit::cancel();
        }
    }

    unsafe impl CrAppControlProtocol for BrowserApplication {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn _set_handling_send_event(&self, handling_send_event: Bool) {
            self.ivars().handling_send_event.set(handling_send_event);
        }
    }

    unsafe impl CrAppProtocol for BrowserApplication {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn _is_handling_send_event(&self) -> Bool {
            self.ivars().handling_send_event.get()
        }
    }

    unsafe impl CefAppProtocol for BrowserApplication {}
);

impl BrowserApplication {
    extern_methods! {
        #[unsafe(method(sharedApplication))]
        fn shared_application() -> Retained<Self>;

        #[unsafe(method(setHandlingSendEvent:))]
        fn set_handling_send_event(&self, handling_send_event: bool);

        #[unsafe(method(isHandlingSendEvent))]
        fn is_handling_send_event(&self) -> bool;
    }
}

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct BrowserAppDelegate;

    unsafe impl NSObjectProtocol for BrowserAppDelegate {}

    unsafe impl NSApplicationDelegate for BrowserAppDelegate {
        #[unsafe(method(applicationShouldTerminate:))]
        unsafe fn application_should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            NSApplicationTerminateReply::TerminateNow
        }

        /// 状態の復元の記録を、安全な形式で作る(macOS 12以降。作例と同じ)
        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        unsafe fn application_supports_secure_restorable_state(&self, _sender: &NSApplication) -> Bool {
            Bool::YES
        }
    }
}

impl BrowserAppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = BrowserAppDelegate::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// NSApplicationを、BrowserApplicationとして作る。
/// CEFを初期化する前、ほかのどこかが NSApp に触る前に呼ぶ
pub fn setup_application() {
    let _ = BrowserApplication::shared_application();

    // ここより前に NSApp が作られていると、BrowserApplicationにならない
    let mtm = MainThreadMarker::new().expect("メインスレッドで呼んでください");
    assert!(NSApp(mtm).isKindOfClass(BrowserApplication::class()));
}

/// アプリのデリゲートとメニューを付ける。CEFを初期化した後に呼ぶ。
/// 返り値は、メッセージループを抜けるまで持っておく
pub fn setup_app_delegate() -> Retained<BrowserAppDelegate> {
    let mtm = MainThreadMarker::new().expect("メインスレッドで呼んでください");
    let app = NSApp(mtm);

    let delegate = BrowserAppDelegate::new(mtm);
    let delegate_proto =
        ProtocolObject::<dyn NSApplicationDelegate>::from_retained(delegate.clone());
    app.setDelegate(Some(&delegate_proto));

    app.setMainMenu(Some(&main_menu(mtm)));
    delegate
}

/// 最小のメニュー(アプリのメニューの「終了 ⌘Q」と、編集のメニュー)。
/// 編集のメニューが無いと、Macでは ⌘C・⌘V などが入力欄に届かない
fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu_bar = NSMenu::new(mtm);

    // アプリのメニュー(1つ目の項目の題名は、Macが .app の名前に置き換える)
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&menu_item(mtm, ns_string!("終了"), sel!(terminate:), "q"));
    add_submenu(mtm, &menu_bar, ns_string!(""), app_menu);

    // 編集のメニュー。動作は、そのときの入力先(ファーストレスポンダ)に任せる
    let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("編集"));
    for (title, action, key) in [
        (ns_string!("取り消す"), sel!(undo:), "z"),
        (ns_string!("やり直す"), sel!(redo:), "Z"),
        (ns_string!("切り取り"), sel!(cut:), "x"),
        (ns_string!("コピー"), sel!(copy:), "c"),
        (ns_string!("ペースト"), sel!(paste:), "v"),
        (ns_string!("すべてを選択"), sel!(selectAll:), "a"),
    ] {
        edit_menu.addItem(&menu_item(mtm, title, action, key));
    }
    add_submenu(mtm, &menu_bar, ns_string!("編集"), edit_menu);

    menu_bar
}

fn menu_item(
    mtm: MainThreadMarker,
    title: &NSString,
    action: objc2::runtime::Sel,
    key: &str,
) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            title,
            Some(action),
            &NSString::from_str(key),
        )
    }
}

fn add_submenu(mtm: MainThreadMarker, menu_bar: &NSMenu, title: &NSString, submenu: Retained<NSMenu>) {
    let item = NSMenuItem::new(mtm);
    item.setTitle(title);
    item.setSubmenu(Some(&submenu));
    menu_bar.addItem(&item);
}
