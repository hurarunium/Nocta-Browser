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
/// 引いたあとだけ右クリックのメニューを止め、引かなかったときは、いつもどおりメニューを出す
const GESTURE_SCRIPT: &str = r#"
(function (send) {
  if (typeof send !== "function") return;
  const STEP = 24;
  let down = false, lx = 0, ly = 0, dirs = "", suppress = false;
  addEventListener("mousedown", (e) => {
    if (e.button !== 2) return;
    down = true; dirs = ""; lx = e.screenX; ly = e.screenY;
  }, true);
  addEventListener("mousemove", (e) => {
    if (!down) return;
    if ((e.buttons & 2) === 0) { down = false; return; }
    const dx = e.screenX - lx, dy = e.screenY - ly;
    if (Math.abs(dx) < STEP && Math.abs(dy) < STEP) return;
    const d = Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "R" : "L") : (dy > 0 ? "D" : "U");
    if (dirs[dirs.length - 1] !== d) dirs += d;
    lx = e.screenX; ly = e.screenY;
  }, true);
  addEventListener("mouseup", (e) => {
    if (e.button !== 2 || !down) return;
    down = false;
    if (dirs) { suppress = true; send(dirs); }
  }, true);
  addEventListener("contextmenu", (e) => {
    if (!suppress) return;
    suppress = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  }, true);
})(globalThis.__noctaSend);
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

            let code = CefString::from(GESTURE_SCRIPT);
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
