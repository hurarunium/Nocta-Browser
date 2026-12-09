// 上の帯(窓の幅いっぱいの画面用のブラウザ)のスクリプト。完成図(src/mockup/main.ts)の上の帯を、本物に移したもの。
// 状態は裏側から受け取り(onState)、操作は依頼として裏側へ送る(send)。
// いまのタブ(分割中は焦点のある側)について、移動・検索・戻る・進む・再読み込み・ブックマーク(星)・メニューを扱う。

import "../common/base.css";
import "./top.css";
import { icon } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState, TabState } from "../common/types";
import logoUrl from "../assets/nocta.svg";

// 窓のボタンの置き方は OS で変える。Windows は上の帯の右端に描き、Mac は OS の信号機を左端に残す
const IS_MAC = /Mac/i.test(navigator.userAgent);

const toolbarEl = document.getElementById("toolbar")!;

let state: AppState | null = null;
/** URL欄に出しているタブ(タブが変わったら、打ちかけでも書き換える) */
let shownTabId: number | null = null;

function activeTab(): TabState | undefined {
  return state?.tabs.find((t) => t.id === state!.activeTabId);
}

// 一度だけ組み立て、状態が届いたら中身だけを変える(URL欄に打っている文字を消さないため)

const MAXIMIZE_ICON = `<svg viewBox="0 0 10 10" aria-hidden="true"><rect x="0.5" y="0.5" width="9" height="9"/></svg>`;
const RESTORE_ICON = `<svg viewBox="0 0 10 10" aria-hidden="true"><rect x="0.5" y="2.5" width="7" height="7"/><path d="M2.5 2.5V0.5h7v7h-2"/></svg>`;

toolbarEl.innerHTML = `
  ${IS_MAC ? `<div class="traffic-space"></div>` : ""}
  <button type="button" class="app-logo" data-action="menu" title="メニュー" aria-label="Nocta のメニュー">
    <img class="logo-mark" src="${logoUrl}" alt="" /></button>
  <div class="nav">
    <button type="button" class="nav-btn" data-action="back" title="戻る" aria-label="戻る" disabled>${icon("back")}</button>
    <button type="button" class="nav-btn" data-action="forward" title="進む" aria-label="進む" disabled>${icon("forward")}</button>
    <button type="button" class="nav-btn" data-action="reload" title="再読み込み" aria-label="再読み込み">${icon("reload")}</button>
  </div>
  <form class="address" autocomplete="off">
    <button type="button" class="addr-btn shield" data-action="shield" title="止めた広告・追跡"
      aria-label="止めた広告・追跡" hidden>${icon("shield")}<span class="count">0</span></button>
    <input name="q" placeholder="検索するか、URLを入力" spellcheck="false" aria-label="アドレスバー" />
    <button type="button" class="addr-btn zoom-chip" data-action="zoom" hidden></button>
    <button type="button" class="addr-btn star" data-action="bookmark" title="ブックマークに入れる"
      aria-label="ブックマークに入れる" aria-pressed="false" hidden>${icon("star")}</button>
    <span class="gesture-bubble" aria-live="polite"></span>
  </form>
  <button type="button" class="tool-btn downloads-btn" data-action="downloads" title="ダウンロード" aria-label="ダウンロード">
    ${icon("download")}<span class="badge" hidden></span></button>
  ${
    IS_MAC
      ? `<div class="grip"></div>`
      : `<div class="win-controls">
    <button type="button" class="win-btn" data-action="window" data-op="minimize" title="最小化" aria-label="最小化">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10"/></svg></button>
    <button type="button" class="win-btn maximize" data-action="window" data-op="maximize" title="最大化" aria-label="最大化">${MAXIMIZE_ICON}</button>
    <button type="button" class="win-btn close" data-action="window" data-op="close" title="閉じる" aria-label="閉じる">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 0l10 10M10 0L0 10"/></svg></button>
  </div>`
  }
  <div class="progress"></div>`;

const logoEl = toolbarEl.querySelector<HTMLButtonElement>(".app-logo")!;
const backEl = toolbarEl.querySelector<HTMLButtonElement>('[data-action="back"]')!;
const forwardEl = toolbarEl.querySelector<HTMLButtonElement>('[data-action="forward"]')!;
const reloadEl = toolbarEl.querySelector<HTMLButtonElement>('[data-action="reload"]')!;
const formEl = toolbarEl.querySelector<HTMLFormElement>(".address")!;
const inputEl = formEl.querySelector<HTMLInputElement>("input")!;
const bubbleEl = formEl.querySelector<HTMLElement>(".gesture-bubble")!;
const starEl = formEl.querySelector<HTMLButtonElement>(".star")!;
const zoomEl = formEl.querySelector<HTMLButtonElement>(".zoom-chip")!;
const shieldEl = formEl.querySelector<HTMLButtonElement>(".shield")!;
const shieldCountEl = shieldEl.querySelector<HTMLElement>(".count")!;
const downloadsEl = toolbarEl.querySelector<HTMLButtonElement>(".downloads-btn")!;
const progressEl = toolbarEl.querySelector<HTMLElement>(".progress")!;
const maximizeEl = toolbarEl.querySelector<HTMLButtonElement>(".win-btn.maximize");

/** URL欄に出す文字。Webのページでないとき(設定・ワークスペースの画面・空白のページ)は空にする */
function addressOf(tab: TabState | undefined): string {
  if (!tab || state?.screen || tab.view !== "web" || tab.url === "about:blank") return "";
  // 日本語などの %E3%83… は、読める文字に戻して出す(壊れた並びのときは、そのまま)
  try {
    return decodeURI(tab.url);
  } catch {
    return tab.url;
  }
}

function render(): void {
  if (!state) return;
  applyTheme(state.theme);
  // 読み込み中の線を、ページの場所の上だけに出すため、左の帯の幅を知っておく
  document.documentElement.style.setProperty("--strip-width", `${state.sideWidth}px`);
  // ワークスペースの画面を出している間は、ページの操作はしない
  const tab = state.screen ? undefined : activeTab();
  backEl.disabled = !tab?.canGoBack;
  forwardEl.disabled = !tab?.canGoForward;
  reloadEl.disabled = tab?.view !== "web";
  logoEl.classList.toggle("on", state.popover?.kind === "menu");
  // 全画面では信号機が隠れるので、その空きも消す
  document.body.classList.toggle("fullscreen", state.fullscreen);
  progressEl.classList.toggle("loading", !!tab?.loading);
  // 星は、Webのページを出しているときだけ(空白のページ・ホーム・設定には出さない)
  const markable = !!tab && tab.view === "web" && /^(https?|file):/i.test(tab.url);
  const bookmarked = markable && state.bookmarks.some((b) => b.url === tab!.url);
  starEl.hidden = !markable;
  // 盾は、http(s) のページを出しているときだけ。止めないサイトでは色を落とし、数は0にする(完成図と同じ)
  const shieldable = !!tab && tab.view === "web" && /^https?:/i.test(tab.url);
  shieldEl.hidden = !shieldable;
  if (shieldable) {
    const b = tab!.blocked;
    const count = b.off ? 0 : b.ads + b.trackers;
    shieldCountEl.textContent = String(count);
    shieldEl.classList.toggle("off", b.off);
    shieldEl.title = b.off ? "このサイトでは止めていません" : `止めた広告 ${b.ads}・追跡 ${b.trackers}`;
    shieldEl.setAttribute("aria-label", shieldEl.title);
  }
  shieldEl.classList.toggle("on", state.popover?.kind === "shield");
  starEl.classList.toggle("on", bookmarked);
  starEl.title = bookmarked ? "ブックマークから外す" : "ブックマークに入れる";
  starEl.setAttribute("aria-label", starEl.title);
  starEl.setAttribute("aria-pressed", String(bookmarked));
  // 倍率が100%でないときだけ、虫眼鏡と倍率を出す(押すと倍率の部品。P-19)
  const zoomed = !!tab && tab.view === "web" && tab.zoom !== 100;
  zoomEl.hidden = !zoomed;
  if (zoomed) {
    const label = `${tab!.zoom}%`;
    const html = `${icon(tab!.zoom > 100 ? "zoomIn" : "zoomOut")}<span>${label}</span>`;
    if (zoomEl.innerHTML !== html) zoomEl.innerHTML = html;
    zoomEl.title = `拡大・縮小 ${label}`;
    zoomEl.setAttribute("aria-label", zoomEl.title);
  }
  zoomEl.classList.toggle("on", state.popover?.kind === "zoom");
  // ダウンロードの途中は、ボタンに点を付ける
  downloadsEl.querySelector<HTMLElement>(".badge")!.hidden = !state.downloads.some((d) => d.status === "progress");
  downloadsEl.classList.toggle("on", state.popover?.kind === "downloads");
  // 打っている途中(この帯に焦点があり、同じタブのまま)でなければ、いまのURLを出す。
  // 焦点がページや左の帯へ移っても、この帯の中では URL欄が選ばれたまま残るので、hasFocus も見る
  const tabId = tab?.id ?? null;
  const typing = document.hasFocus() && document.activeElement === inputEl && tabId === shownTabId;
  if (!typing) {
    inputEl.value = addressOf(tab);
    if (document.activeElement === inputEl && !document.hasFocus()) inputEl.blur();
  }
  shownTabId = tabId;
  if (maximizeEl) {
    maximizeEl.innerHTML = state.maximized ? RESTORE_ICON : MAXIMIZE_ICON;
    maximizeEl.title = state.maximized ? "元に戻す" : "最大化";
    maximizeEl.setAttribute("aria-label", maximizeEl.title);
  }
}

onState((next) => {
  state = next;
  render();
});

// ---- 入力を受ける ----

document.addEventListener("click", (e) => {
  const target = (e.target as HTMLElement).closest<HTMLElement>("[data-action]");
  if (!target || (target as HTMLButtonElement).disabled) return;
  switch (target.dataset.action) {
    case "menu": {
      // メニューの窓を、ロゴの真下に開く(上の帯は窓の左上にあるので、上の帯の座標 = 窓の座標)
      const r = target.getBoundingClientRect();
      report(send("popover/open", { kind: "menu", x: Math.round(r.left), y: Math.round(r.bottom + 4) }));
      break;
    }
    case "back":
    case "forward":
    case "reload":
      report(send(target.dataset.action));
      break;
    case "window":
      report(send("window", { op: target.dataset.op! }));
      break;
    case "bookmark":
      report(send("bookmark/toggle"));
      break;
    case "downloads": {
      // 一覧(幅340)を、ボタンの真下に、右端をそろえて開く
      const r = target.getBoundingClientRect();
      report(send("popover/open", { kind: "downloads", x: Math.max(8, Math.round(r.right - 340)), y: Math.round(r.bottom + 6) }));
      break;
    }
    case "shield": {
      // 盾の部品を、盾の真下に、左端をそろえて開く
      const r = target.getBoundingClientRect();
      report(send("popover/open", { kind: "shield", x: Math.round(r.left), y: Math.round(r.bottom + 6) }));
      break;
    }
    case "zoom": {
      // 倍率の部品を、虫眼鏡の真下に開く(右端を虫眼鏡にそろえる幅は、メニューの画面が測る)
      const r = target.getBoundingClientRect();
      report(send("popover/open", { kind: "zoom", x: Math.round(r.right - 220), y: Math.round(r.bottom + 6) }));
      break;
    }
  }
});

formEl.addEventListener("submit", (e) => {
  e.preventDefault();
  const input = inputEl.value.trim();
  if (!input) return;
  inputEl.blur();
  report(send("navigate", { input }));
});

// ほかの場所(ページ・左の帯)へ焦点が移ったら、打ちかけの文字を捨てて、いまのURLに戻す
window.addEventListener("blur", () => {
  inputEl.blur();
  render();
});

// URL欄を押したら、全体を選ぶ(打ち直しやすくする)
inputEl.addEventListener("focus", () => window.setTimeout(() => inputEl.select(), 0));

inputEl.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  // 打ちかけの文字を捨てて、いまのURLに戻す
  inputEl.value = addressOf(activeTab());
  inputEl.blur();
});

// 上の帯では、入力欄のほかは右クリックのメニューを出さない(裏側でも止めている)
document.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement;
  if (!target.closest("input, textarea")) e.preventDefault();
});

// ---- ジェスチャーの吹き出し ----
// なぞった線は描かず、なぞり終えたら何をしたかを、URL欄の上に短く出す(設計書「ジェスチャー」)

let bubbleTimer = 0;

window.__noctaEvent = (event) => {
  if (event.kind === "focusAddress") {
    // 新しいタブ・Ctrl+L: URL欄へ移り、全体を選ぶ(裏側が、先にこの帯へ焦点を移している)
    inputEl.focus();
    inputEl.select();
    return;
  }
  bubbleEl.textContent = event.text;
  bubbleEl.classList.add("show");
  clearTimeout(bubbleTimer);
  bubbleTimer = window.setTimeout(() => bubbleEl.classList.remove("show"), 1200);
};
