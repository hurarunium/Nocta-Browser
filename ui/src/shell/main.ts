// 殻(窓いっぱいの画面)のスクリプト。完成図(src/mockup/main.ts)の上の帯・左の帯・設定を、本物に移したもの。
// 状態は裏側から受け取り(onState)、操作は依頼として裏側へ送る(send)。
// Phase 2 は1つのタブで、移動・検索・戻る・進む・再読み込み・配色まで。タブを増やすのは Phase 3。

import "../common/base.css";
import "./shell.css";
import { icon } from "../common/icons";
import { onState, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState, TabState, Theme } from "../common/types";
import logoUrl from "../assets/nocta.svg";

// 窓のボタンの置き方は OS で変える。Windows は上の帯の右端に描き、Mac は OS の信号機を左端に残す
const IS_MAC = /Mac/i.test(navigator.userAgent);

const toolbarEl = document.getElementById("toolbar")!;
const stripEl = document.getElementById("strip")!;
const pageSlotEl = document.getElementById("page-slot")!;
const internalEl = document.getElementById("internal")!;

let state: AppState | null = null;

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function activeTab(): TabState | undefined {
  return state?.tabs.find((t) => t.id === state!.activeTabId);
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

/** サイトの頭文字と色(ファビコンの代わり。本物のファビコンは Phase 3) */
function favicon(tab: TabState): string {
  if (tab.view === "settings") return `<span class="fav fav-icon">${icon("settings")}</span>`;
  const host = hostOf(tab.url).replace(/^www\./, "");
  const hue = [...host].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const letter = host ? host.charAt(0).toUpperCase() : "·";
  return `<span class="fav" style="--hue:${hue}">${esc(letter)}</span>`;
}

// ---- 上の帯 ----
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
    <input name="q" placeholder="検索するか、URLを入力" spellcheck="false" aria-label="アドレスバー" />
    <span class="gesture-bubble" aria-live="polite"></span>
  </form>
  ${
    IS_MAC
      ? ""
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
const progressEl = toolbarEl.querySelector<HTMLElement>(".progress")!;
const maximizeEl = toolbarEl.querySelector<HTMLButtonElement>(".win-btn.maximize");

/** URL欄に出す文字。Webのページでないとき(設定・空白のページ)は空にする */
function addressOf(tab: TabState | undefined): string {
  if (!tab || tab.view !== "web" || tab.url === "about:blank") return "";
  return tab.url;
}

function renderToolbar(): void {
  const tab = activeTab();
  backEl.disabled = !tab?.canGoBack;
  forwardEl.disabled = !tab?.canGoForward;
  reloadEl.disabled = tab?.view !== "web";
  logoEl.classList.toggle("on", state?.popover?.kind === "menu");
  progressEl.classList.toggle("loading", !!tab?.loading);
  if (document.activeElement !== inputEl) inputEl.value = addressOf(tab);
  if (maximizeEl) {
    const maximized = !!state?.maximized;
    maximizeEl.innerHTML = maximized ? RESTORE_ICON : MAXIMIZE_ICON;
    maximizeEl.title = maximized ? "元に戻す" : "最大化";
    maximizeEl.setAttribute("aria-label", maximizeEl.title);
  }
}

// ---- 左の帯 ----

function renderStrip(): void {
  const tabs = (state?.tabs ?? [])
    .map((t) => {
      const classes = ["tab"];
      if (t.id === state!.activeTabId) classes.push("active");
      if (t.loading) classes.push("loading");
      const title = t.title || addressOf(t) || "新しいタブ";
      return `<div class="${classes.join(" ")}" data-id="${t.id}" title="${esc(title)}">
          <span class="tab-lead">${favicon(t)}</span>
          <span class="tab-title">${esc(title)}</span>
        </div>`;
    })
    .join("");
  stripEl.innerHTML = `<div class="tabs">${tabs}</div>`;
}

// ---- 設定(殻の中に描く) ----
// Phase 2 は配色と情報だけ。ほかの項目は、それぞれの Phase で足す

function radio(name: string, current: string, options: [string, string][]): string {
  return `<div class="choices">${options
    .map(
      ([value, label]) => `<label class="choice">
        <input type="radio" name="${name}" value="${value}" data-setting="${name}" ${current === value ? "checked" : ""} />
        <span>${label}</span></label>`,
    )
    .join("")}</div>`;
}

function renderSettings(s: AppState): string {
  return `<div class="settings">
    <h1>設定</h1>
    <p class="lead">もとからある動きを、どうするかだけを選びます。</p>
    <section>
      <h2>見た目</h2>
      <div class="setting"><p>配色</p>${radio("theme", s.theme, [
        ["system", "システムに合わせる"],
        ["dark", "暗い"],
        ["light", "明るい"],
      ])}</div>
    </section>
    <section class="info">
      <h2>情報</h2>
      <dl>
        <dt>検索</dt><dd>Google</dd>
        <dt>版</dt><dd>Nocta ${esc(s.version.app)} · CEF ${esc(s.version.cef)}</dd>
      </dl>
    </section>
  </div>`;
}

/** 設定を描き直すのは、中身が変わったときだけ(ラジオボタンの焦点を保つため) */
let internalKey = "";

function renderInternal(): void {
  const tab = activeTab();
  const show = !!state && tab?.view === "settings";
  internalEl.hidden = !show;
  const key = show ? `settings:${state!.theme}` : "";
  if (key === internalKey) return;
  internalKey = key;
  internalEl.innerHTML = show ? renderSettings(state!) : "";
}

function render(): void {
  if (!state) return;
  applyTheme(state.theme);
  renderToolbar();
  renderStrip();
  renderInternal();
  const tab = activeTab();
  document.title = tab?.title ? `${tab.title} - Nocta` : "Nocta";
}

onState((next) => {
  state = next;
  render();
});

// ---- ページの四角を、裏側へ知らせる ----
// 裏側は、この四角にページ用のブラウザを重ねる。CSS の px のまま渡してよい(Phase 1)

let lastLayout = "";

function sendLayout(): void {
  const r = pageSlotEl.getBoundingClientRect();
  const layout = { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
  const key = JSON.stringify(layout);
  if (key === lastLayout) return;
  lastLayout = key;
  send("layout", layout).catch((e) => {
    // 届かなかったときは、次に測ったときに送り直す
    lastLayout = "";
    console.error(e);
  });
}

new ResizeObserver(sendLayout).observe(pageSlotEl);
window.addEventListener("resize", sendLayout);

// ---- 入力を受ける ----

function report(promise: Promise<unknown>): void {
  promise.catch((e) => console.error(e));
}

document.addEventListener("click", (e) => {
  const target = (e.target as HTMLElement).closest<HTMLElement>("[data-action]");
  if (!target || (target as HTMLButtonElement).disabled) return;
  switch (target.dataset.action) {
    case "menu": {
      // 浮きにメニューを開く。位置はロゴの真下(殻の座標 = 窓の座標)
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
  }
});

formEl.addEventListener("submit", (e) => {
  e.preventDefault();
  const input = inputEl.value.trim();
  if (!input) return;
  inputEl.blur();
  report(send("navigate", { input }));
});

// URL欄を押したら、全体を選ぶ(打ち直しやすくする)
inputEl.addEventListener("focus", () => window.setTimeout(() => inputEl.select(), 0));

inputEl.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  // 打ちかけの文字を捨てて、いまのURLに戻す
  inputEl.value = addressOf(activeTab());
  inputEl.blur();
});

document.addEventListener("change", (e) => {
  const el = e.target as HTMLInputElement;
  if (el.dataset.setting === "theme") {
    report(send("settings", { key: "theme", value: el.value as Theme }));
  }
});

// 殻では、入力欄のほかは右クリックのメニューを出さない(裏側でも止めている)
document.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement;
  if (!target.closest("input, textarea")) e.preventDefault();
});

// ---- ジェスチャーの吹き出し ----
// なぞった線は描かず、なぞり終えたら何をしたかを、URL欄の上に短く出す(設計書「ジェスチャー」)

let bubbleTimer = 0;

window.__noctaEvent = (event) => {
  if (event.kind !== "gesture") return;
  bubbleEl.textContent = event.text;
  bubbleEl.classList.add("show");
  clearTimeout(bubbleTimer);
  bubbleTimer = window.setTimeout(() => bubbleEl.classList.remove("show"), 1200);
};
