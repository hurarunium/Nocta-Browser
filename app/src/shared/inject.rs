//! ページのプロセス(レンダラー)で、ページに小さなスクリプトを差し込む(設計書「差し込むスクリプト」)。
//! 2026-12-06 の試作(Phase 1 の試作4)。いまはマウスのジェスチャーだけを裏側へ送る。
//!
//! - ページのスクリプトより先に動く on_context_created で、送るための関数を一時的に置き、
//!   差し込んだスクリプトが手元に取り込んだら、すぐに消す(ページのスクリプトからは呼べない)
//! - 裏側へは send_process_message で送る。裏側は、Chromium が知っているフレームのURLを信じ、
//!   ページが名乗るものは信じない

use cef::*;

/// 裏側へ送るメッセージの名前(ジェスチャー)
pub const GESTURE_MESSAGE: &str = "nocta.gesture";

/// 一時的に置く関数の名前
const SEND_NAME: &str = "__noctaSend";

/// 右ボタンで引いた向きを「L」「R」「U」「D」の並びにして送る。
/// 引いたあとだけ右クリックのメニューを止め、引かなかったときは、いつもどおりメニューを出す。
///
/// Mac では、⌃(control)を押したまま左ボタンでなぞる(設計書の補足 browser-design-phase5-20261209 の案C)。
/// ⌃+クリックは Mac では右クリックの代わりで、押した瞬間にメニューが出てなぞれないので、
/// ⌃+左ボタンのメニューは止め、文字の選択も止める。
/// Mac の右ボタンは、押した瞬間に右クリックのメニューが出る(contextmenu が押したときに届く。12/09 確かめた)ので、
/// なぞりには使わず、いつもどおりメニューを出す。
/// `__MAC__` は、差し込む前に true・false に置き換える
const GESTURE_SCRIPT: &str = r#"
(function (send, mac) {
  if (typeof send !== "function") return;
  const STEP = 24;
  // button: なぞっている押しボタン(2=右、0=⌃+左)。-1 ならなぞっていない
  let button = -1, lx = 0, ly = 0, dirs = "", suppress = false;
  const ctrlLeft = (e) => mac && e.button === 0 && e.ctrlKey && !e.metaKey && !e.altKey;
  // 押す・動かす・離すは、ポインターの出来事で読む。Mac の ⌃+左ボタンでは、離したときの mouseup が
  // ページに届かず、pointerup だけが届く(12/09 確かめた)
  addEventListener("pointerdown", (e) => {
    if (e.pointerType !== "mouse") return;
    if (e.button === 2 && !mac) {
      button = 2;
    } else if (ctrlLeft(e)) {
      button = 0;
    } else {
      return;
    }
    dirs = ""; lx = e.screenX; ly = e.screenY;
  }, true);
  // ⌃+左ボタンで押したときは、文字の選択・リンクのドラッグを始めない
  addEventListener("mousedown", (e) => {
    if (ctrlLeft(e)) e.preventDefault();
  }, true);
  addEventListener("pointermove", (e) => {
    if (button < 0) return;
    if ((e.buttons & (button === 2 ? 2 : 1)) === 0) { button = -1; return; }
    const dx = e.screenX - lx, dy = e.screenY - ly;
    if (Math.abs(dx) < STEP && Math.abs(dy) < STEP) return;
    const d = Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "R" : "L") : (dy > 0 ? "D" : "U");
    if (dirs[dirs.length - 1] !== d) dirs += d;
    lx = e.screenX; ly = e.screenY;
  }, true);
  addEventListener("pointerup", (e) => {
    if (button < 0 || e.button !== button) return;
    const left = button === 0;
    button = -1;
    if (dirs) {
      if (!left) suppress = true;
      send(dirs);
    }
  }, true);
  addEventListener("click", (e) => {
    if (ctrlLeft(e) && dirs) { e.preventDefault(); e.stopImmediatePropagation(); dirs = ""; }
  }, true);
  addEventListener("contextmenu", (e) => {
    // Mac の ⌃+クリックのメニューは、なぞるために出さない(2本指のクリックのメニューは出す)
    if (mac && e.ctrlKey && e.button === 0) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    if (!suppress) return;
    suppress = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  }, true);
})(globalThis.__noctaSend, __MAC__);
delete globalThis.__noctaSend;
"#;

wrap_render_process_handler! {
    pub struct InjectHandler;

    impl RenderProcessHandler {
        fn on_context_created(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let (Some(frame), Some(context)) = (frame, context) else { return };
            // 画面(app://)と開発者ツールには差し込まない
            let url = CefString::from(&frame.url()).to_string();
            if url.starts_with("app://") || url.starts_with("devtools://") {
                return;
            }
            let Some(global) = context.global() else { return };
            let name = CefString::from(SEND_NAME);
            let mut handler = SendHandler::new();
            let Some(mut function) = v8_value_create_function(Some(&name), Some(&mut handler)) else {
                return;
            };
            global.set_value_bykey(Some(&name), Some(&mut function), V8Propertyattribute::default());

            let script = GESTURE_SCRIPT.replace("__MAC__", if cfg!(target_os = "macos") { "true" } else { "false" });
            let code = CefString::from(script.as_str());
            let mut retval = None;
            let mut exception = None;
            context.eval(Some(&code), None, 0, Some(&mut retval), Some(&mut exception));
        }
    }
}

wrap_v8_handler! {
    struct SendHandler;

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            _retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> ::std::os::raw::c_int {
            let Some(Some(arg)) = arguments.and_then(|args| args.first()) else { return 1 };
            if arg.is_string() == 0 {
                return 1;
            }
            // 送るのは向きの並び(L・R・U・D)だけ。長すぎるものは捨てる
            let dirs = CefString::from(&arg.string_value()).to_string();
            if dirs.is_empty()
                || dirs.len() > 16
                || !dirs.chars().all(|c| matches!(c, 'L' | 'R' | 'U' | 'D'))
            {
                return 1;
            }
            let Some(frame) = v8_context_get_current_context().and_then(|context| context.frame()) else {
                return 1;
            };
            let Some(mut message) = process_message_create(Some(&CefString::from(GESTURE_MESSAGE))) else {
                return 1;
            };
            if let Some(args) = message.argument_list() {
                args.set_string(0, Some(&CefString::from(dirs.as_str())));
            }
            frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
            1
        }
    }
}
