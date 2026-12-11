//! ページのプロセス(レンダラー)で、ページに小さなスクリプトを差し込む(設計書「差し込むスクリプト」)。
//! 2026-12-06 の試作(Phase 1 の試作4)。マウスのジェスチャーと、要素を隠す規則のための
//! ページの class・id(Phase 7)と、ログインの送信・ログインの欄に触れたこと(Phase 8)を、裏側へ送る。
//!
//! - ページのスクリプトより先に動く on_context_created で、送るための関数を一時的に置き、
//!   差し込んだスクリプトが手元に取り込んだら、すぐに消す(ページのスクリプトからは呼べない)
//! - 裏側へは send_process_message で送る。裏側は、Chromium が知っているフレームのURLを信じ、
//!   ページが名乗るものは信じない

use cef::*;

/// 裏側へ送るメッセージの名前(ジェスチャー)
pub const GESTURE_MESSAGE: &str = "nocta.gesture";

/// 裏側へ送るメッセージの名前(要素を隠す規則のための、ページの class と id。blocker.rs)
pub const COSMETIC_MESSAGE: &str = "nocta.cosmetic";

/// 裏側へ送るメッセージの名前(ログインの送信。ユーザー名とパスワード。passwords.rs)
pub const LOGIN_MESSAGE: &str = "nocta.login";

/// 裏側へ送るメッセージの名前(利用者がログインの欄に触れた。保存済みなら入れてもらう。passwords.rs)
pub const FILL_MESSAGE: &str = "nocta.fill";

/// 裏側へ送るメッセージの名前(書きかけの入力欄がある・音を出している。裏のタブを眠らせないため。sleep.rs)
pub const BUSY_MESSAGE: &str = "nocta.busy";

/// ログインの送信で送る文字の長さの上限
const LOGIN_MAX_LEN: usize = 4096;

/// 要素を隠す規則のために送る文字の長さの上限
const COSMETIC_MAX_LEN: usize = 256 * 1024;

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
  // strict にする。ページが Array.prototype.includes などを差し替え、呼び出し元(.caller)からここの関数を
  // 取り出して呼ぶのを防ぐ
  "use strict";
  if (typeof send !== "function") return;
  // ページのスクリプトより先に、ページが差し替えられない形で取っておく
  const now = Date.now;
  // sandbox で権限を切り離された文書(起点が "null")か。URL は元のサイトのままなので、URL では見分けられない
  const opaque = globalThis.origin === "null";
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
      send("gesture", dirs);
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

  // ---- パスワード(passwords.rs) ----
  // ログインの欄: 見えているパスワードの欄と、その前にあるユーザー名らしい欄
  const shown = (el) => el.type !== "hidden" && !el.disabled && el.getClientRects().length > 0;
  const userLike = (el) => ["text", "email", "tel", ""].includes(el.type) || el.autocomplete === "username";
  const loginOf = (el) => {
    const root = el && (el.form || el.closest?.("form") || document);
    if (!root) return null;
    const inputs = [...root.querySelectorAll("input")].filter(shown);
    const pw = el instanceof HTMLInputElement && el.type === "password" ? el : inputs.find((i) => i.type === "password");
    if (!pw) return null;
    const user = inputs.slice(0, inputs.indexOf(pw)).filter(userLike).pop() || null;
    return { pw, user };
  };
  // 送信をとらえる: フォームの送信・送るボタンを押した・パスワードの欄で Enter。
  // 同じ中身は1回だけ送る(ボタンとフォームの送信が続けて来るため)。
  // 利用者の操作(押す・キー)から5秒以内のときだけ、1回の操作につき1回送る。
  // ページのスクリプトが送信を繰り返して、尋ねる部品を出し続けるのを防ぐ
  let lastSent = "", actedAt = -Infinity;
  for (const type of ["pointerdown", "click", "keydown"])
    addEventListener(type, (e) => { if (e.isTrusted) actedAt = now(); }, true);
  const capture = (el) => {
    if (opaque || now() - actedAt > 5000) return;
    const login = loginOf(el);
    if (!login || !login.pw.value) return;
    const text = JSON.stringify({ u: login.user ? login.user.value : "", p: login.pw.value });
    if (text === lastSent) return;
    lastSent = text;
    actedAt = -Infinity;
    send("login", text);
  };
  addEventListener("submit", (e) => { if (e.target instanceof HTMLFormElement) capture(e.target); }, true);
  addEventListener("click", (e) => {
    if (!e.isTrusted) return;
    const button = e.target instanceof Element && e.target.closest("button, input[type=submit], input[type=button], [role=button]");
    if (button) capture(button);
  }, true);
  addEventListener("keydown", (e) => {
    if (e.isTrusted && e.key === "Enter" && e.target instanceof HTMLInputElement && (e.target.type === "password" || userLike(e.target))) capture(e.target);
  }, true);
  // 自動入力を頼む: 利用者がログインの欄を押した・Tab で移ったとき(ページのスクリプトからの focus では頼まない)。
  // にせの出来事は isTrusted で、にせの時刻は先に取った now で見分ける
  let tabAt = 0;
  addEventListener("keydown", (e) => { if (e.isTrusted && e.key === "Tab") tabAt = now(); }, true);
  const askFill = (el) => {
    if (opaque) return;
    if (!(el instanceof HTMLInputElement) || !(el.type === "password" || userLike(el))) return;
    const login = loginOf(el);
    if (!login || login.pw.value || (el !== login.pw && el !== login.user)) return;
    send("fill", "");
  };
  addEventListener("pointerdown", (e) => { if (e.isTrusted) askFill(e.target); }, true);
  addEventListener("focusin", (e) => { if (e.isTrusted && now() - tabAt < 1000) askFill(e.target); }, true);

  // ---- 裏のタブを眠らせないための知らせ(sleep.rs) ----
  // 書きかけ: 利用者が打った欄を覚え、ページが隠れたときに、まだ中身が残っているかを見る。検索の欄は数えない
  const typed = new Set();
  addEventListener("input", (e) => {
    const el = e.composedPath()[0];
    if (e.isTrusted && el instanceof Element) typed.add(el);
  }, true);
  const unsaved = (el) => {
    if (!el.isConnected || el.closest("[role=search], [type=search]")) return false;
    if (el instanceof HTMLSelectElement) return true;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      if (el.form && el.form.hasAttribute("action") && el.form.method === "get") return false;
      if (el.type === "checkbox" || el.type === "radio") return el.checked !== el.defaultChecked;
      return el.value !== "" && el.value !== el.defaultValue;
    }
    return el.textContent.trim() !== "";
  };
  // 音: 再生している動画・音声のうち、消音でないもの
  const media = new Set();
  let sounding = false;
  const checkMedia = () => {
    for (const el of media) if (el.paused || el.ended) media.delete(el);
    const on = [...media].some((el) => !el.muted && el.volume > 0);
    if (on !== sounding) { sounding = on; send("busy", on ? "media1" : "media0"); }
  };
  for (const type of ["playing", "pause", "ended", "emptied", "volumechange"])
    addEventListener(type, (e) => {
      if (!(e.target instanceof HTMLMediaElement)) return;
      if (type === "playing") media.add(e.target);
      checkMedia();
    }, true);
  document.addEventListener("visibilitychange", () => {
    checkMedia();
    if (document.visibilityState !== "hidden" || !typed.size) return;
    for (const el of typed) if (!el.isConnected) typed.delete(el);
    send("busy", [...typed].some(unsaved) ? "typed1" : "typed0");
  }, true);

  // ---- 要素を隠す規則(広告の空いた枠を消す。blocker.rs) ----
  // ページにある class と id を集めて裏側へ送ると、裏側が当たる規則の CSS を差し込む。
  // はじめの1回は、サイトごとの規則も頼む(first)。あとから増えた要素は、0.1秒ぶんずつまとめて送る
  if (!/^https?:$/.test(location.protocol)) return;
  const seenClasses = new Set(), seenIds = new Set();
  let classes = [], ids = [], first = true, timer = 0;
  const flush = () => {
    timer = 0;
    send("cosmetic", JSON.stringify({ first, c: classes.splice(0, 1000), i: ids.splice(0, 1000) }));
    first = false;
    if (classes.length || ids.length) timer = setTimeout(flush, 100);
  };
  const note = (el) => {
    if (el.id && !seenIds.has(el.id)) { seenIds.add(el.id); ids.push(el.id); }
    if (el.classList) for (const c of el.classList) if (!seenClasses.has(c)) { seenClasses.add(c); classes.push(c); }
  };
  const scan = (root) => {
    note(root);
    for (const el of root.querySelectorAll("[class],[id]")) note(el);
    if (!timer && (classes.length || ids.length)) timer = setTimeout(flush, 100);
  };
  // サイトごとの規則は、DOM を待たずにすぐ頼む
  flush();
  const start = () => {
    scan(document.documentElement);
    new MutationObserver((records) => {
      for (const r of records) {
        if (r.type === "attributes") note(r.target);
        else for (const n of r.addedNodes) if (n.nodeType === 1) scan(n);
      }
      if (!timer && (classes.length || ids.length)) timer = setTimeout(flush, 100);
    }).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "id"] });
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
  else start();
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
            // send(種類, 文字)。決まった種類だけを、形と長さを確かめてから送る
            let string_at = |i: usize| -> Option<String> {
                let arg = arguments.and_then(|args| args.get(i)).and_then(|a| a.as_ref())?;
                (arg.is_string() != 0).then(|| CefString::from(&arg.string_value()).to_string())
            };
            let (Some(kind), Some(text)) = (string_at(0), string_at(1)) else { return 1 };
            let name = match kind.as_str() {
                // ジェスチャーは、向きの並び(L・R・U・D)だけ。長すぎるものは捨てる
                "gesture"
                    if !text.is_empty()
                        && text.len() <= 16
                        && text.chars().all(|c| matches!(c, 'L' | 'R' | 'U' | 'D')) =>
                {
                    GESTURE_MESSAGE
                }
                // ページの class と id(JSON)。中身は裏側で読み、長すぎるものは捨てる
                "cosmetic" if text.len() <= COSMETIC_MAX_LEN => COSMETIC_MESSAGE,
                // ログインの送信({"u":…,"p":…})。中身は裏側で読む
                "login" if text.len() <= LOGIN_MAX_LEN => LOGIN_MESSAGE,
                // ログインの欄に触れた(中身は無い)
                "fill" if text.is_empty() => FILL_MESSAGE,
                // 書きかけ・音(決まった4つだけ)
                "busy" if matches!(text.as_str(), "typed0" | "typed1" | "media0" | "media1") => BUSY_MESSAGE,
                _ => return 1,
            };
            let Some(frame) = v8_context_get_current_context().and_then(|context| context.frame()) else {
                return 1;
            };
            let Some(mut message) = process_message_create(Some(&CefString::from(name))) else {
                return 1;
            };
            if let Some(args) = message.argument_list() {
                args.set_string(0, Some(&CefString::from(text.as_str())));
            }
            frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
            1
        }
    }
}
