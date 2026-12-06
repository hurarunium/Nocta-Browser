// クリックできる完成図(仮のデータ)。窓全体(左の帯 + 右のページの仮の絵)を、普通のブラウザで見る。
// 左の帯は、本物の画面の土台にする。右のページは、本物ではページ用のブラウザ(CEF)が受け持つ。

import "./mockup.css";
import {
  ACTION_LABELS,
  BLOCKED_HOSTS,
  DEFAULT_SETTINGS,
  INITIAL_BOOKMARKS,
  INITIAL_DOWNLOADS,
  INITIAL_HISTORY,
  SAMPLE_HOME_PACK,
  VERSIONS,
  blankPage,
  blockedCounts,
  homePage,
  hostOf,
  initialWorkspaces,
  newTabId,
  pageFromInput,
  settingsPage,
  webPage,
  type Bookmark,
  type Download,
  type GestureAction,
  type HistoryEntry,
  type Page,
  type Settings,
  type Tab,
  type Workspace,
} from "./data";
import { arrowsOf, attachGestures } from "./gesture";
import { icon } from "../common/icons";
import logoUrl from "../assets/nocta.svg";

type Panel = "bookmarks" | "history" | "downloads";
type Popover = "shield" | "update" | "workspaces" | "menu" | "zoom" | "tabMenu";

// 窓のボタン(最小化・最大化・閉じる)の置き方は、OSで変える。Windowsは上の帯の右端、Macは左端。
// 完成図では、開いた環境から決め、URLの ?os=mac / ?os=windows で切り替えて試せる。
type Os = "windows" | "mac";
const OS: Os = (() => {
  const param = new URLSearchParams(location.search).get("os");
  if (param === "mac" || param === "windows") return param;
  return /Mac/i.test(navigator.userAgent) ? "mac" : "windows";
})();

interface State {
  workspaces: Workspace[];
  wsIndex: number;
  panel: Panel | null;
  popover: Popover | null;
  /** パスワードを保存するかを尋ねているサイト */
  passwordPrompt: string | null;
  savedPasswords: Set<string>;
  /** 広告・追跡を止めないサイト */
  allowedSites: Set<string>;
  bookmarks: Bookmark[];
  history: HistoryEntry[];
  downloads: Download[];
  settings: Settings;
  updateDismissed: boolean;
  loadingTabId: number | null;
  /** サイトごとの倍率(%)。100% のサイトは入れない */
  zoom: Map<string, number>;
  /** 開発者ツールを開いているか */
  devtools: boolean;
  /** 右クリックのメニューを開いているタブと、開いた位置 */
  tabMenu: { id: number; x: number; y: number } | null;
}

const state: State = {
  workspaces: initialWorkspaces(),
  wsIndex: 0,
  panel: null,
  popover: null,
  passwordPrompt: null,
  savedPasswords: new Set(),
  allowedSites: new Set(),
  bookmarks: [...INITIAL_BOOKMARKS],
  history: [...INITIAL_HISTORY],
  downloads: INITIAL_DOWNLOADS.map((d) => ({ ...d })),
  settings: structuredClone(DEFAULT_SETTINGS),
  updateDismissed: false,
  loadingTabId: null,
  zoom: new Map(),
  devtools: false,
  tabMenu: null,
};

const stripEl = document.getElementById("strip")!;
const toolbarEl = document.getElementById("toolbar")!;
const pagesEl = document.getElementById("pages")!;
const overlayEl = document.getElementById("overlay")!;
const toastEl = document.getElementById("toast")!;
const hintEl = document.getElementById("gesture-hint")!;
const pageAreaEl = document.getElementById("page-area")!;
const devtoolsEl = document.getElementById("devtools")!;
const trailEl = document.getElementById("trail-line") as unknown as SVGPolylineElement;

// ---- 状態を読む小さな道具 ----

const ws = (): Workspace => state.workspaces[state.wsIndex];
const tabById = (id: number | null): Tab | undefined => ws().tabs.find((t) => t.id === id);
const activeTab = (): Tab | undefined => tabById(ws().activeTabId);
const current = (tab: Tab): Page => tab.history[tab.index];

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** サイトの頭文字と色(ファビコンの代わり) */
function favicon(page: Page): string {
  if (page.kind === "home") return `<span class="fav fav-icon">${icon("home")}</span>`;
  if (page.kind === "settings") return `<span class="fav fav-icon">${icon("settings")}</span>`;
  const host = page.kind === "search" ? "google" : hostOf(page.url);
  const hue = [...host].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const letter = page.kind === "blank" ? "·" : host.replace(/^www\./, "").charAt(0).toUpperCase();
  return `<span class="fav" style="--hue:${hue}">${esc(letter)}</span>`;
}

// ---- 操作 ----

let toastTimer = 0;
function toast(message: string): void {
  toastEl.textContent = message;
  toastEl.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => toastEl.classList.remove("show"), 1800);
}

/** 読み込み中の見た目を、少しだけ出す */
function showLoading(tab: Tab): void {
  state.loadingTabId = tab.id;
  window.setTimeout(() => {
    if (state.loadingTabId === tab.id) {
      state.loadingTabId = null;
      render();
    }
  }, 450);
}

function navigate(tab: Tab, page: Page): void {
  tab.history = tab.history.slice(0, tab.index + 1);
  tab.history.push(page);
  tab.index = tab.history.length - 1;
  if (page.kind === "web" || page.kind === "search" || page.kind === "login") {
    const now = new Date();
    const time = `${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}`;
    state.history.unshift({ title: page.title, url: page.url, time });
  }
  state.passwordPrompt = null;
  showLoading(tab);
}

function activate(id: number): void {
  const w = ws();
  w.activeTabId = id;
  w.recent = [...w.recent.filter((r) => r !== id), id];
  state.passwordPrompt = null;
}

function openNewTab(page?: Page, background = false): void {
  const w = ws();
  const tab: Tab = {
    id: newTabId(),
    history: [page ?? (state.settings.newTab === "home" ? homePage() : blankPage())],
    index: 0,
  };
  const at = w.tabs.findIndex((t) => t.id === w.activeTabId);
  w.tabs.splice(at + 1, 0, tab);
  if (background) {
    toast("新しいタブで開きました");
  } else {
    activate(tab.id);
  }
}

function closeTab(id: number): void {
  const w = ws();
  const at = w.tabs.findIndex((t) => t.id === id);
  if (at < 0) return;
  w.tabs.splice(at, 1);
  w.recent = w.recent.filter((r) => r !== id);
  if (w.split?.includes(id)) w.split = null;
  if (w.activeTabId !== id) return;

  if (w.tabs.length === 0) {
    // 最後のタブを閉じたら、ホームだけのタブを残す
    openNewTab(homePage());
    return;
  }
  // 閉じたあとに移る先は、設定で選ぶ
  let next: Tab | undefined;
  if (state.settings.afterClose === "recent") next = tabById(w.recent[w.recent.length - 1] ?? null);
  if (!next && state.settings.afterClose === "left") next = w.tabs[Math.max(0, at - 1)];
  next ??= w.tabs[Math.min(at, w.tabs.length - 1)];
  activate(next.id);
}

function goBack(tab: Tab): void {
  if (tab.index > 0) {
    tab.index--;
    showLoading(tab);
  }
}

function goForward(tab: Tab): void {
  if (tab.index < tab.history.length - 1) {
    tab.index++;
    showLoading(tab);
  }
}

function switchWorkspace(index: number): void {
  state.wsIndex = (index + state.workspaces.length) % state.workspaces.length;
  state.panel = null;
  state.popover = null;
  state.passwordPrompt = null;
}

/** 選んだタブを、いまのタブの右に並べる */
function splitWith(id: number): void {
  const w = ws();
  const active = w.activeTabId;
  if (active === null || active === id) {
    toast("いま見ているタブとは別のタブを選んでください");
    return;
  }
  // 並べる2つが、タブの一覧でも隣り合うように動かす
  const moving = w.tabs.splice(
    w.tabs.findIndex((t) => t.id === id),
    1,
  )[0];
  w.tabs.splice(w.tabs.findIndex((t) => t.id === active) + 1, 0, moving);
  w.split = [active, id];
}

function runAction(action: GestureAction): void {
  const tab = activeTab();
  switch (action) {
    case "closeTab":
      if (tab) closeTab(tab.id);
      break;
    case "back":
      if (tab) goBack(tab);
      break;
    case "forward":
      if (tab) goForward(tab);
      break;
    case "newTab":
      openNewTab();
      break;
    case "reload":
      if (tab) showLoading(tab);
      break;
    case "home":
      if (tab) navigate(tab, homePage());
      break;
    case "nextWorkspace":
      switchWorkspace(state.wsIndex + 1);
      break;
    case "none":
      break;
  }
}

function toggleBookmark(page: Page): void {
  const at = state.bookmarks.findIndex((b) => b.url === page.url);
  if (at >= 0) {
    state.bookmarks.splice(at, 1);
    toast("ブックマークから外しました");
  } else {
    state.bookmarks.unshift({ title: page.title, url: page.url });
    toast("ブックマークに入れました");
  }
}

// ---- ページの拡大・縮小 ----
// 本物では、Ctrl(Macは ⌘)と +・-・0 を裏側で受け取り、Ctrl+ホイールは CEF のままで効く(2026-12-05の試作で確認)。
// 倍率はサイト(ホスト)ごとに Chromium が覚え、起動し直しても続く。完成図では、仮のページに CSS の zoom をかける。

/** Chrome と同じ倍率の段 */
const ZOOM_STEPS = [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500];

/** 倍率を覚える単位。Web のページはホスト、内側のページ(ホーム・設定)はまとめて1つ */
function zoomKey(page: Page): string {
  return page.kind === "web" || page.kind === "search" || page.kind === "login" ? hostOf(page.url) : "app://ui";
}

function zoomOf(page: Page): number {
  return state.zoom.get(zoomKey(page)) ?? 100;
}

let zoomBubbleTimer = 0;

/** いまのタブのページの倍率を変える。step は +1・-1、0 で 100% に戻す */
function changeZoom(step: number, showBubble: boolean): void {
  const tab = activeTab();
  if (!tab) return;
  const page = current(tab);
  const now = zoomOf(page);
  let next = 100;
  if (step > 0) next = ZOOM_STEPS.find((z) => z > now) ?? now;
  if (step < 0) next = [...ZOOM_STEPS].reverse().find((z) => z < now) ?? now;
  if (next === 100) state.zoom.delete(zoomKey(page));
  else state.zoom.set(zoomKey(page), next);
  // キーやホイールで変えたときは、アドレスバーの虫眼鏡から吹き出しを少しだけ出す(Chrome と同じ)
  if (showBubble) {
    state.popover = "zoom";
    state.panel = null;
    clearTimeout(zoomBubbleTimer);
    zoomBubbleTimer = window.setTimeout(() => {
      if (state.popover === "zoom") {
        state.popover = null;
        render();
      }
    }, 1800);
  }
}

// ---- 描画: 左の帯 ----

// 窓の上の帯(窓の幅いっぱい): 左から ロゴ(メニュー)・戻る・進む・再読み込み・アドレスバー・ダウンロード。
// 窓のボタンは、Windowsは右端、Macは左端に置く。本物では、ボタンのない所をつかんで窓を動かせるようにする
function renderWindowButtons(): string {
  if (OS === "mac") {
    return `<div class="traffic">
      <button type="button" class="traffic-btn close" data-action="window-control" title="閉じる"></button>
      <button type="button" class="traffic-btn min" data-action="window-control" title="しまう"></button>
      <button type="button" class="traffic-btn max" data-action="window-control" title="フルスクリーン"></button>
    </div>`;
  }
  return `<div class="win-controls">
    <button type="button" class="win-btn" data-action="window-control" title="最小化"><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10"/></svg></button>
    <button type="button" class="win-btn" data-action="window-control" title="最大化"><svg viewBox="0 0 10 10" aria-hidden="true"><rect x="0.5" y="0.5" width="9" height="9"/></svg></button>
    <button type="button" class="win-btn close" data-action="window-control" title="閉じる"><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 0l10 10M10 0L0 10"/></svg></button>
  </div>`;
}

function renderToolbar(): string {
  const tab = activeTab();
  const page = tab ? current(tab) : undefined;
  const isInternal = !page || page.kind === "home" || page.kind === "settings" || page.kind === "blank";
  const counts = page ? blockedCounts(page) : { ads: 0, trackers: 0 };
  const allowed = page ? state.allowedSites.has(hostOf(page.url)) : false;
  const blocked = allowed ? 0 : counts.ads + counts.trackers;
  const bookmarked = page ? state.bookmarks.some((b) => b.url === page.url) : false;

  const shield = isInternal
    ? ""
    : `<button type="button" class="addr-btn shield ${allowed ? "off" : ""}" data-action="toggle-shield" title="止めた広告・追跡">
        ${icon("shield")}<span class="count">${blocked}</span></button>`;
  const star = isInternal
    ? ""
    : `<button type="button" class="addr-btn star ${bookmarked ? "on" : ""}" data-action="toggle-bookmark" title="ブックマーク">${icon("star")}</button>`;
  const address = page && !isInternal ? page.url : "";
  // 倍率が 100% でないときだけ、アドレスバーの右に虫眼鏡を出す
  const zoom = page ? zoomOf(page) : 100;
  const zoomButton =
    zoom === 100 && state.popover !== "zoom"
      ? ""
      : `<button type="button" class="addr-btn zoom-btn ${state.popover === "zoom" ? "on" : ""}" data-action="toggle-zoom" title="拡大・縮小: ${zoom}%">
          ${icon(zoom >= 100 ? "zoomIn" : "zoomOut")}</button>`;

  const downloading = state.downloads.some((d) => d.progress < 1);

  return `
    ${OS === "mac" ? renderWindowButtons() : ""}
    <button type="button" class="app-logo ${state.popover === "menu" ? "on" : ""}" data-action="toggle-menu"
      title="メニュー" aria-label="Nocta のメニュー"><img class="logo-mark" src="${logoUrl}" alt="" /></button>
    <div class="nav">
      <button type="button" class="nav-btn" data-action="back" ${tab && tab.index > 0 ? "" : "disabled"} title="戻る">${icon("back")}</button>
      <button type="button" class="nav-btn" data-action="forward" ${tab && tab.index < tab.history.length - 1 ? "" : "disabled"} title="進む">${icon("forward")}</button>
      <button type="button" class="nav-btn" data-action="reload" title="再読み込み">${icon("reload")}</button>
    </div>
    <form class="address" data-form="address" autocomplete="off">
      ${shield}
      <input name="q" value="${esc(address)}" placeholder="検索するか、URLを入力" spellcheck="false" />
      ${zoomButton}
      ${star}
    </form>
    <button type="button" class="tool-btn ${state.panel === "downloads" ? "on" : ""}" data-action="panel-downloads" title="ダウンロード">
      ${icon("download")}${downloading ? `<span class="badge"></span>` : ""}</button>
    ${OS === "windows" ? renderWindowButtons() : ""}`;
}

// 左の帯: ワークスペース・タブ・下のボタン
function renderStrip(): string {
  const w = ws();
  const tabs = w.tabs
    .map((t) => {
      const p = current(t);
      const classes = ["tab"];
      if (t.id === w.activeTabId) classes.push("active");
      if (w.split?.includes(t.id)) classes.push("in-split");
      if (w.split?.[0] === t.id) classes.push("split-top");
      if (w.split?.[1] === t.id) classes.push("split-bottom");
      if (state.loadingTabId === t.id) classes.push("loading");
      return `<div class="${classes.join(" ")}" data-action="activate-tab" data-id="${t.id}" title="${esc(p.title)}">
          <span class="tab-lead">${favicon(p)}<button type="button" class="tab-close" data-action="close-tab" data-id="${t.id}" title="閉じる">${icon("close")}</button></span>
          <span class="tab-title">${esc(p.title)}</span>
        </div>`;
    })
    .join("");

  const update = state.updateDismissed
    ? ""
    : `<button type="button" class="update" data-action="toggle-update"><span class="update-dot"></span>更新があります</button>`;

  return `
    <div class="tabs">${tabs}</div>
    <button type="button" class="new-tab" data-action="new-tab">${icon("plus")}新しいタブ</button>
    <div class="spacer"></div>
    ${update}`;
}

// ---- 描画: 右のページ(仮の絵) ----

function siteHeader(page: Page): string {
  return `<header class="site-header">${favicon(page)}<span>${esc(hostOf(page.url))}</span></header>`;
}

/** 本文の代わりの、灰色の行 */
function lines(widths: number[]): string {
  return widths.map((w) => `<div class="line" style="width:${w}%"></div>`).join("");
}

function adSlot(page: Page): string {
  if (blockedCounts(page).ads === 0) return "";
  if (state.allowedSites.has(hostOf(page.url))) return `<div class="ad">広告</div>`;
  return `<div class="ad-blocked">${icon("shield")}広告を止めました</div>`;
}

function renderWeb(page: Page): string {
  return `<div class="site">
    ${siteHeader(page)}
    <article class="site-body">
      <h1>${esc(page.title)}</h1>
      <p class="meta">${esc(page.url)}</p>
      ${lines([96, 92, 88, 64])}
      ${adSlot(page)}
      ${lines([94, 90, 97, 72, 85])}
      <p class="links">
        <a data-action="navigate" data-url="https://example.org/article/vertical-tabs">関連: 縦のタブは便利か</a>
        <a data-action="open-background" data-url="https://example.net/guide">新しいタブで開くリンク</a>
        <a data-action="navigate" data-url="https://example.com/login">ログインのページへ</a>
      </p>
      ${lines([90, 86, 60])}
    </article>
  </div>`;
}

function renderSearch(page: Page): string {
  const results = [
    ["縦のタブは便利か — 記事", "https://example.org/article/vertical-tabs"],
    ["CEF の使い方 — ドキュメント", "https://example.org/docs/cef"],
    ["Vite ガイド", "https://example.net/guide"],
    ["Example Domain", "https://example.com/"],
  ];
  return `<div class="site search">
    <header class="search-header"><span class="search-logo">Google</span><div class="search-box">${esc(page.query ?? "")}</div></header>
    <div class="site-body">
      ${results
        .map(
          ([title, url]) => `<div class="result">
            <p class="result-url">${esc(url)}</p>
            <a data-action="navigate" data-url="${url}">${esc(title)}</a>
            ${lines([80, 55])}
          </div>`,
        )
        .join("")}
    </div>
  </div>`;
}

function renderLogin(page: Page): string {
  const host = hostOf(page.url);
  const saved = state.savedPasswords.has(host);
  const filled = saved || state.passwordPrompt === host;
  return `<div class="site">
    ${siteHeader(page)}
    <div class="site-body login">
      <h1>ログイン</h1>
      ${saved ? `<p class="autofill">${icon("key")}保存したパスワードで入力しました</p>` : ""}
      <label>ユーザー名<div class="field ${filled ? "" : "empty"}">user@example.com</div></label>
      <label>パスワード<div class="field ${filled ? "" : "empty"}">${filled ? "••••••••••" : "パスワード"}</div></label>
      <button type="button" class="site-btn" data-action="login" data-host="${esc(host)}">ログイン</button>
    </div>
  </div>`;
}

// ---- ホームの世界観 ----
// 情景は、時刻から4つの時間帯に分け、背景の光の色と星を変える(動きは入れない)。
// 完成図では、時計を押すと時間帯を順に試せる(本物には入れない)。

type Phase = "dawn" | "day" | "dusk" | "night";
const PHASES: Phase[] = ["dawn", "day", "dusk", "night"];
const PHASE_LABELS: Record<Phase, string> = { dawn: "明け方", day: "昼", dusk: "夕方", night: "夜" };
let phaseOverride: Phase | null = null;

function phaseOf(hour: number): Phase {
  if (hour >= 5 && hour < 9) return "dawn";
  if (hour >= 9 && hour < 16) return "day";
  if (hour >= 16 && hour < 19) return "dusk";
  return "night";
}

/** 日替わりの一言。同じ日なら、何度開いても同じ言葉 */
function wordOfToday(now: Date): string {
  const words = SAMPLE_HOME_PACK.words;
  if (words.length === 0) return "";
  const day = Math.floor(new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 86_400_000);
  return words[day % words.length];
}

function renderHome(): string {
  const now = new Date();
  const time = `${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}`;
  const date = now.toLocaleDateString("ja-JP", { month: "long", day: "numeric", weekday: "long" });
  const phase = phaseOverride ?? phaseOf(now.getHours());
  const usePicture = state.settings.homeBackground === "picture" && homePicture !== null;
  const cards = state.workspaces
    .map(
      (x, i) => `<button type="button" class="ws-card ${i === state.wsIndex ? "active" : ""}" style="--ws:${x.color}"
        data-action="switch-workspace" data-index="${i}">
        <span class="ws-card-name"><span class="ws-dot"></span>${esc(x.name)}</span>
        <span class="ws-card-count">${x.tabs.length} タブ</span>
        <ul>${x.tabs
          .slice(0, 3)
          .map((t) => `<li>${esc(current(t).title)}</li>`)
          .join("")}</ul>
      </button>`,
    )
    .join("");
  const tiles = state.bookmarks
    .slice(0, 6)
    .map(
      (b) => `<button type="button" class="tile" data-action="navigate" data-url="${b.url}">
        ${favicon(webPage(b.url))}<span>${esc(b.title)}</span></button>`,
    )
    .join("");
  return `<div class="home phase-${phase} ${usePicture ? "has-picture" : ""}">
    <div class="home-scene" aria-hidden="true"></div>
    <div class="home-inner">
      <p class="home-time" data-action="cycle-phase" title="完成図だけ: 押すと時間帯を順に試せる(今: ${PHASE_LABELS[phase]})">${time}</p>
      <p class="home-date">${esc(date)}<span class="home-era">${esc(SAMPLE_HOME_PACK.era)}</span></p>
      <p class="home-words">${esc(wordOfToday(now))}</p>
      <form class="home-search" data-form="home-search" autocomplete="off">
        <input name="q" placeholder="検索するか、URLを入力" spellcheck="false" />
      </form>
      <h2>ワークスペース</h2>
      <div class="ws-cards">${cards}</div>
      <h2>よく見るページ</h2>
      <div class="tiles">${tiles}</div>
      <div class="shiori-slot">詩織の入口(何をするかは、次の企画で決める)</div>
      <p class="home-pack-note">世界: ${esc(SAMPLE_HOME_PACK.name)} — 中身は、プロフィールのフォルダの home/ から読み込む(完成図では仮の中身)</p>
    </div>
  </div>`;
}

function radio<K extends "afterClose" | "newTab" | "startup" | "permissions" | "theme" | "homeBackground">(
  key: K,
  options: [Settings[K], string][],
): string {
  return `<div class="choices">${options
    .map(
      ([value, label]) => `<label class="choice">
        <input type="radio" name="${key}" value="${value}" data-setting="${key}" ${state.settings[key] === value ? "checked" : ""} />
        <span>${label}</span></label>`,
    )
    .join("")}</div>`;
}

function renderSettings(): string {
  const actions = Object.keys(ACTION_LABELS) as GestureAction[];
  const gestures = Object.entries(state.settings.gestures)
    .map(
      ([dirs, action]) => `<div class="gesture-row">
        <span class="gesture-arrows">${arrowsOf(dirs)}</span>
        <select data-gesture="${dirs}">${actions
          .map((a) => `<option value="${a}" ${a === action ? "selected" : ""}>${ACTION_LABELS[a]}</option>`)
          .join("")}</select>
      </div>`,
    )
    .join("");
  return `<div class="settings">
    <h1>設定</h1>
    <p class="lead">もとからある動きを、どうするかだけを選びます。</p>
    <section>
      <h2>見た目</h2>
      <div class="setting"><p>配色</p>${radio("theme", [
        ["system", "システムに合わせる"],
        ["dark", "暗い"],
        ["light", "明るい"],
      ])}</div>
      <div class="setting"><p>ホームの背景</p>${radio("homeBackground", [
        ["scene", "時間で変わる情景"],
        ["picture", "自分の絵"],
      ])}
        <label class="picture-pick">
          <input type="file" accept="image/*" data-home-picture />
          <span>${homePicture ? "絵を選び直す" : "絵を選ぶ"}</span>
        </label>
        ${homePicture ? `<button type="button" class="link-button" data-action="clear-home-picture">絵を外す</button>` : ""}
      </div>
    </section>
    <section>
      <h2>タブ</h2>
      <div class="setting"><p>タブを閉じたあとに移る先</p>${radio("afterClose", [
        ["recent", "直前に見ていたタブ"],
        ["left", "左のタブ(上)"],
        ["right", "右のタブ(下)"],
      ])}</div>
      <div class="setting"><p>新しいタブで開くもの</p>${radio("newTab", [
        ["home", "ホーム"],
        ["blank", "空白のページ"],
      ])}</div>
      <div class="setting"><p>起動したとき</p>${radio("startup", [
        ["restore", "前回のタブを開く"],
        ["home", "ホームを開く"],
      ])}</div>
    </section>
    <section>
      <h2>ジェスチャー</h2>
      <p class="note">右ボタンを押したまま、ページの上をなぞります。</p>
      <div class="gestures">${gestures}</div>
    </section>
    <section>
      <h2>ページからの許可</h2>
      <div class="setting"><p>カメラ・マイク・通知・位置情報</p>${radio("permissions", [
        ["ask", "毎回たずねる"],
        ["deny", "すべて断る"],
      ])}</div>
    </section>
    <section class="info">
      <h2>情報</h2>
      <dl>
        <dt>検索</dt><dd>Google</dd>
        <dt>ダウンロードの保存先</dt><dd>「ダウンロード」フォルダ</dd>
        <dt>版</dt><dd>browser ${VERSIONS.app} · CEF ${VERSIONS.cef}</dd>
      </dl>
    </section>
  </div>`;
}

function renderPage(page: Page): string {
  switch (page.kind) {
    case "home":
      return renderHome();
    case "settings":
      return renderSettings();
    case "blank":
      return `<div class="blank"></div>`;
    case "search":
      return renderSearch(page);
    case "login":
      return renderLogin(page);
    case "web":
      return renderWeb(page);
  }
}

function renderPane(tab: Tab, inSplit: boolean): string {
  const page = current(tab);
  const active = tab.id === ws().activeTabId;
  const loading = state.loadingTabId === tab.id ? "loading" : "";
  const bar = inSplit
    ? `<div class="pane-bar">${favicon(page)}<span>${esc(page.title)}</span>
        <button type="button" class="pane-btn" data-action="unsplit" title="分割をやめる">${icon("close")}</button></div>`
    : "";
  return `<section class="pane ${active ? "active" : ""} ${loading}" data-action="focus-pane" data-id="${tab.id}">
    ${bar}<div class="progress"></div><div class="pane-content"><div class="zoomed" style="zoom:${zoomOf(page) / 100}">${renderPage(page)}</div></div>
  </section>`;
}

function renderPages(): string {
  const w = ws();
  if (w.split) {
    const [a, b] = w.split.map((id) => tabById(id));
    if (a && b) return `<div class="split">${renderPane(a, true)}${renderPane(b, true)}</div>`;
  }
  const tab = activeTab();
  return tab ? renderPane(tab, false) : "";
}

// ---- 描画: 重ねて出すもの(パネル・吹き出し・確認) ----

function renderPanel(panel: Panel): string {
  let title = "";
  let body = "";
  if (panel === "bookmarks") {
    title = "ブックマーク";
    body = state.bookmarks
      .map(
        (b) => `<button type="button" class="list-item" data-action="navigate" data-url="${b.url}">
          ${favicon(webPage(b.url))}<span class="list-main"><span>${esc(b.title)}</span><small>${esc(b.url)}</small></span></button>`,
      )
      .join("");
  } else if (panel === "history") {
    title = "履歴";
    body = state.history
      .map(
        (h) => `<button type="button" class="list-item" data-action="navigate" data-url="${h.url}">
          <span class="list-time">${esc(h.time)}</span><span class="list-main"><span>${esc(h.title)}</span><small>${esc(h.url)}</small></span></button>`,
      )
      .join("");
  } else {
    title = "ダウンロード";
    body = state.downloads
      .map((d) => {
        const done = d.progress >= 1;
        return `<div class="list-item download">
          <span class="list-main"><span>${esc(d.name)}</span>
          <small>${done ? `${d.size} · 完了` : `${Math.round(d.progress * 100)}% · ${d.size}`}</small>
          ${done ? "" : `<span class="bar"><span style="width:${d.progress * 100}%"></span></span>`}</span>
        </div>`;
      })
      .join("");
  }
  return `<aside class="panel panel-${panel}">
    <header class="panel-header"><h2>${title}</h2>
      <button type="button" class="pane-btn" data-action="close-overlay" title="閉じる">${icon("close")}</button></header>
    <div class="panel-body">${body}</div>
  </aside>`;
}

/**
 * 上の帯のボタンの真下に出すための style。ボタンが見つからなければ、CSS の位置のまま。
 * 窓が狭いときに右へはみ出さないよう、吹き出しの幅(width)の分だけ左へ寄せる
 */
function anchorBelow(selector: string, width: number): string {
  const r = toolbarEl.querySelector(selector)?.getBoundingClientRect();
  if (!r) return "";
  const left = Math.max(8, Math.min(Math.round(r.left), window.innerWidth - width - 8));
  return `style="top:${Math.round(r.bottom + 4)}px;left:${left}px"`;
}

function renderAppMenu(): string {
  // ワークスペースは目立たせないため、メニューの先頭に今の色の点と名前を1行だけ置く。押すとモーダルで選ぶ
  const w = ws();
  const workspace = `<button type="button" class="menu-item" data-action="toggle-workspaces" style="--ws:${w.color}">
      <span class="menu-ws-dot"><span class="ws-dot"></span></span><span>ワークスペース: ${esc(w.name)}</span></button>`;
  const items = (
    [
      ["tab", "new-tab", "新しいタブ"],
      ["home", "go-home", "ホーム"],
      ["bookmark", "panel-bookmarks", "ブックマーク"],
      ["clock", "panel-history", "履歴"],
      ["download", "panel-downloads", "ダウンロード"],
      ["settings", "open-settings", "設定"],
    ] as const
  )
    .map(
      ([name, action, label]) =>
        `<button type="button" class="menu-item" data-action="${action}">${icon(name)}<span>${label}</span></button>`,
    )
    .join("");
  const tab = activeTab();
  const zoom = tab ? zoomOf(current(tab)) : 100;
  // 拡大・縮小は、メニューを閉じずに何度も押せるよう、1行に − 倍率 + を並べる(Chrome と同じ)
  const zoomRow = `<div class="menu-zoom">
      <span>拡大・縮小</span>
      <button type="button" class="menu-zoom-btn" data-action="zoom-out" title="縮小(Ctrl+-)">−</button>
      <button type="button" class="menu-zoom-value" data-action="zoom-reset" title="100% に戻す(Ctrl+0)">${zoom}%</button>
      <button type="button" class="menu-zoom-btn" data-action="zoom-in" title="拡大(Ctrl++)">+</button>
    </div>`;
  const devtools = `<button type="button" class="menu-item" data-action="toggle-devtools">${icon("code")}<span>開発者ツール</span><kbd>F12</kbd></button>`;
  return `<div class="popover app-menu" ${anchorBelow(".app-logo", 220)}>
    ${workspace}
    <div class="menu-sep"></div>
    ${items}
    <div class="menu-sep"></div>
    ${zoomRow}
    ${devtools}
    <div class="menu-sep"></div>
    <button type="button" class="menu-item" data-action="window-control">${icon("power")}<span>終了</span></button>
  </div>`;
}

/** タブの右クリックのメニュー。並べて表示は、ここから「いまのタブ」と「右クリックしたタブ」を2列にする */
function renderTabMenu(): string {
  const menu = state.tabMenu;
  const w = ws();
  const tab = menu ? tabById(menu.id) : undefined;
  if (!menu || !tab) return "";
  const page = current(tab);
  const item = (name: Parameters<typeof icon>[0], action: string, label: string, disabled = false) =>
    `<button type="button" class="menu-item" data-action="${action}" data-id="${tab.id}" ${disabled ? "disabled" : ""}>${icon(name)}<span>${label}</span></button>`;

  // 並べる: すでにこのタブが並んでいれば「やめる」、いまのタブ自身なら選べない
  const split = w.split?.includes(tab.id)
    ? item("split", "unsplit", "並べて表示をやめる")
    : item("split", "split-tab", "いまのタブと並べて表示", tab.id === w.activeTabId);
  const bookmarked = state.bookmarks.some((b) => b.url === page.url);
  const width = 230;
  const left = Math.min(menu.x, window.innerWidth - width - 8);
  const top = Math.min(menu.y, window.innerHeight - 260);
  return `<div class="popover app-menu tab-menu" style="top:${top}px;left:${left}px;width:${width}px">
    ${split}
    <div class="menu-sep"></div>
    ${item("reload", "tab-reload", "再読み込み")}
    ${item("tab", "tab-duplicate", "タブを複製")}
    ${item("star", "tab-bookmark", bookmarked ? "ブックマークから外す" : "ブックマークに入れる", page.kind !== "web")}
    <div class="menu-sep"></div>
    ${item("close", "close-tab", "タブを閉じる")}
  </div>`;
}

function renderZoomPopover(): string {
  const tab = activeTab();
  if (!tab) return "";
  const page = current(tab);
  const zoom = zoomOf(page);
  const where = zoomKey(page) === "app://ui" ? "このブラウザの画面" : hostOf(page.url);
  return `<div class="popover zoom-pop" ${anchorBelow(".zoom-btn", 250)}>
    <p class="zoom-where">${esc(where)}</p>
    <div class="zoom-row">
      <b>${zoom}%</b>
      <button type="button" class="pop-btn" data-action="zoom-out" title="縮小">−</button>
      <button type="button" class="pop-btn" data-action="zoom-in" title="拡大">+</button>
      <button type="button" class="pop-btn" data-action="zoom-reset">リセット</button>
    </div>
  </div>`;
}

function renderShieldPopover(): string {
  const tab = activeTab();
  if (!tab) return "";
  const page = current(tab);
  const host = hostOf(page.url);
  const allowed = state.allowedSites.has(host);
  const counts = blockedCounts(page);
  const hosts = BLOCKED_HOSTS.slice(0, Math.min(BLOCKED_HOSTS.length, counts.ads + counts.trackers));
  return `<div class="popover shield-pop" ${anchorBelow(".shield", 260)}>
    <h3>${esc(host)} で止めたもの</h3>
    <div class="counts">
      <div><b>${allowed ? 0 : counts.ads}</b>広告</div>
      <div><b>${allowed ? 0 : counts.trackers}</b>追跡</div>
    </div>
    ${allowed ? `<p class="note">このサイトでは止めていません</p>` : `<ul>${hosts.map((h) => `<li>${h}</li>`).join("")}</ul>`}
    <button type="button" class="pop-btn" data-action="toggle-site-block">${allowed ? "このサイトでも止める" : "このサイトでは止めない"}</button>
  </div>`;
}

function renderUpdatePopover(): string {
  return `<div class="popover update-pop">
    <h3>新しい版が出ています</h3>
    <p>CEF ${VERSIONS.latestCef}(いまは ${VERSIONS.cef})。安全のための修正が入っていることがあります。</p>
    <div class="pop-actions">
      <button type="button" class="pop-btn primary" data-action="show-update-steps">更新の手順</button>
      <button type="button" class="pop-btn" data-action="dismiss-update">あとで</button>
    </div>
  </div>`;
}

function renderPasswordPrompt(host: string): string {
  return `<div class="prompt">
    <p class="prompt-title">${icon("key")}<span><b>${esc(host)}</b> のパスワードを保存しますか?</span></p>
    <p class="note">OSの鍵の保管場所に入れます。平文では保存しません。</p>
    <div class="pop-actions">
      <button type="button" class="pop-btn primary" data-action="save-password" data-host="${esc(host)}">保存する</button>
      <button type="button" class="pop-btn" data-action="dismiss-password">今回はしない</button>
      <button type="button" class="pop-btn" data-action="never-password">このサイトでは保存しない</button>
    </div>
  </div>`;
}

// ワークスペースを選ぶモーダル。数字のキー(1〜)でも選べ、Esc で閉じる
function renderWorkspaceModal(): string {
  const rows = state.workspaces
    .map((x, i) => {
      const titles = x.tabs
        .slice(0, 3)
        .map((t) => esc(current(t).title))
        .join(" ・ ");
      const more = x.tabs.length > 3 ? ` ほか${x.tabs.length - 3}` : "";
      return `<button type="button" class="ws-row ${i === state.wsIndex ? "active" : ""}" style="--ws:${x.color}"
          data-action="switch-workspace" data-index="${i}">
          <span class="ws-dot"></span>
          <span class="ws-row-main">
            <span class="ws-row-name">${esc(x.name)}<span class="ws-row-count">${x.tabs.length} タブ</span></span>
            <span class="ws-row-tabs">${titles || "タブなし"}${more}</span>
          </span>
          <kbd>${i + 1}</kbd>
        </button>`;
    })
    .join("");
  return `<div class="modal ws-modal" role="dialog" aria-modal="true" aria-label="ワークスペースを選ぶ">
    <h2>ワークスペース</h2>
    <div class="ws-rows">${rows}</div>
  </div>`;
}

function renderOverlay(): string {
  const parts: string[] = [];
  if (state.popover === "workspaces") {
    // モーダルのときは、後ろを暗くする
    parts.push(`<div class="backdrop dim" data-action="close-overlay"></div>`);
    parts.push(renderWorkspaceModal());
  } else if (state.panel || state.popover) {
    parts.push(`<div class="backdrop" data-action="close-overlay"></div>`);
  }
  if (state.panel) parts.push(renderPanel(state.panel));
  if (state.popover === "shield") parts.push(renderShieldPopover());
  if (state.popover === "menu") parts.push(renderAppMenu());
  if (state.popover === "zoom") parts.push(renderZoomPopover());
  if (state.popover === "tabMenu") parts.push(renderTabMenu());
  if (state.popover === "update") parts.push(renderUpdatePopover());
  if (state.passwordPrompt) parts.push(renderPasswordPrompt(state.passwordPrompt));
  return parts.join("");
}

// ---- 開発者ツール(完成図の仮の絵) ----
// 本物では、F12 と Ctrl+Shift+I(Macは ⌘⌥I)を裏側で受け取り、別の窓で開くところまで試作で確かめた(2026-12-05)。
// 出し方は「別の窓」に決めた(2026-12-05。右・下に並べる形と完成図で比べたうえで)。
// 完成図では、ページの右下に浮かぶ窓として描く。

function renderDevtools(): string {
  if (!state.devtools) return "";
  const tab = activeTab();
  const page = tab ? current(tab) : undefined;
  const title = page ? (page.kind === "web" || page.kind === "search" || page.kind === "login" ? page.url : `app://ui/${page.kind}`) : "";
  const tabs = ["Elements", "Console", "Sources", "Network", "Performance", "Application"]
    .map((name, i) => `<span class="dt-tab ${i === 0 ? "on" : ""}">${name}</span>`)
    .join("");
  // 要素の木と、スタイルの欄の仮の行
  const tree = [
    [0, "<!DOCTYPE html>"],
    [0, '<html lang="ja">'],
    [1, "▸ <head>…</head>"],
    [1, "▾ <body>"],
    [2, '▸ <header class="site-header">…</header>'],
    [2, '▾ <main class="article">'],
    [3, "<h1>…</h1>"],
    [3, '▸ <div class="lines">…</div>'],
    [2, "</main>"],
    [1, "</body>"],
    [0, "</html>"],
  ]
    .map(([depth, text], i) => `<div class="dt-line ${i === 6 ? "on" : ""}" style="padding-left:${8 + Number(depth) * 14}px">${esc(String(text))}</div>`)
    .join("");
  return `<div class="devtools">
    <div class="dt-titlebar"><span>開発者ツール — ${esc(title)}</span>
      <button type="button" class="dt-btn" data-action="toggle-devtools" title="閉じる(F12)">${icon("close")}</button></div>
    <div class="dt-toolbar">
      <div class="dt-tabs">${tabs}</div>
    </div>
    <div class="dt-body">
      <div class="dt-tree">${tree}</div>
      <div class="dt-styles">
        <p class="dt-head">Styles</p>
        <div class="dt-rule"><span class="dt-sel">h1</span> {<br>&nbsp;&nbsp;font-size: <i>22px</i>;<br>&nbsp;&nbsp;margin: <i>0 0 4px</i>;<br>}</div>
        <div class="dt-rule"><span class="dt-sel">.article</span> {<br>&nbsp;&nbsp;padding: <i>24px 32px</i>;<br>}</div>
      </div>
    </div>
  </div>`;
}

function render(): void {
  stripEl.innerHTML = renderStrip();
  toolbarEl.innerHTML = renderToolbar();
  pagesEl.innerHTML = renderPages();
  overlayEl.innerHTML = renderOverlay();
  devtoolsEl.innerHTML = renderDevtools();
  const tab = activeTab();
  document.title = tab ? `${current(tab).title} — browser(完成図)` : "browser(完成図)";
}

// ---- 入力を受ける ----

document.addEventListener("click", (e) => {
  const target = (e.target as HTMLElement).closest<HTMLElement>("[data-action]");
  if (!target) return;
  const action = target.dataset.action!;
  const id = Number(target.dataset.id);
  const tab = activeTab();
  if (target.closest(".app-menu") && !target.closest(".menu-zoom")) state.popover = null;
  if ((target as HTMLButtonElement).disabled) return;

  switch (action) {
    case "toggle-menu":
      state.popover = state.popover === "menu" ? null : "menu";
      state.panel = null;
      break;
    case "toggle-zoom":
      state.popover = state.popover === "zoom" ? null : "zoom";
      state.panel = null;
      clearTimeout(zoomBubbleTimer);
      break;
    case "zoom-in":
    case "zoom-out":
    case "zoom-reset": {
      // メニューや吹き出しの中で押したときは、閉じずに続けて押せるようにする
      changeZoom(action === "zoom-in" ? 1 : action === "zoom-out" ? -1 : 0, false);
      if (target.closest(".menu-zoom")) state.popover = "menu";
      else if (target.closest(".zoom-pop")) state.popover = "zoom";
      clearTimeout(zoomBubbleTimer);
      break;
    }
    case "toggle-devtools":
      state.devtools = !state.devtools;
      break;
    case "window-control":
      toast("完成図では、窓のボタンは動きません");
      break;
    case "back":
      if (tab) goBack(tab);
      break;
    case "forward":
      if (tab) goForward(tab);
      break;
    case "reload":
      if (tab) showLoading(tab);
      break;
    case "activate-tab":
      activate(id);
      // 分割の外のタブを選んだら、分割をやめて、そのタブだけを表示する
      if (ws().split && !ws().split!.includes(id)) ws().split = null;
      break;
    case "close-tab":
      closeTab(id);
      break;
    case "split-tab":
      splitWith(id);
      break;
    case "unsplit":
      ws().split = null;
      break;
    case "tab-reload": {
      const t = tabById(id);
      if (t) showLoading(t);
      break;
    }
    case "tab-duplicate": {
      const w = ws();
      const t = tabById(id);
      if (!t) break;
      const copy: Tab = { id: newTabId(), history: t.history.map((p) => ({ ...p })), index: t.index };
      w.tabs.splice(w.tabs.indexOf(t) + 1, 0, copy);
      activate(copy.id);
      if (w.split && !w.split.includes(copy.id)) w.split = null;
      break;
    }
    case "tab-bookmark": {
      const t = tabById(id);
      if (t) toggleBookmark(current(t));
      break;
    }

    case "focus-pane":
      if (ws().activeTabId === id) return;
      activate(id);
      break;
    case "new-tab":
      openNewTab();
      break;
    case "switch-workspace":
      switchWorkspace(Number(target.dataset.index));
      break;
    case "navigate":
      if (tab) navigate(tab, webPage(target.dataset.url!));
      state.panel = null;
      break;
    case "open-background":
      openNewTab(webPage(target.dataset.url!), true);
      break;
    case "cycle-phase": {
      const now = phaseOverride ?? phaseOf(new Date().getHours());
      phaseOverride = PHASES[(PHASES.indexOf(now) + 1) % PHASES.length];
      toast(`情景: ${PHASE_LABELS[phaseOverride]}(完成図だけの試し)`);
      break;
    }
    case "clear-home-picture":
      setHomePicture(null);
      if (state.settings.homeBackground === "picture") state.settings.homeBackground = "scene";
      rememberHomeBackground();
      toast("ホームの絵を外しました");
      break;
    case "go-home":
      if (tab) navigate(tab, homePage());
      state.panel = null;
      break;
    case "open-settings": {
      // 設定は1つのタブで開く。もう開いていれば、そこへ移る
      const opened = ws().tabs.find((t) => current(t).kind === "settings");
      if (opened) activate(opened.id);
      else openNewTab(settingsPage());
      state.panel = null;
      break;
    }
    case "panel-bookmarks":
    case "panel-history":
    case "panel-downloads": {
      const panel = action.replace("panel-", "") as Panel;
      state.panel = state.panel === panel ? null : panel;
      state.popover = null;
      break;
    }
    case "toggle-shield":
      state.popover = state.popover === "shield" ? null : "shield";
      state.panel = null;
      break;
    case "toggle-workspaces":
      state.popover = state.popover === "workspaces" ? null : "workspaces";
      state.panel = null;
      break;
    case "toggle-update":
      state.popover = state.popover === "update" ? null : "update";
      state.panel = null;
      break;
    case "toggle-site-block": {
      if (!tab) break;
      const host = hostOf(current(tab).url);
      if (state.allowedSites.has(host)) state.allowedSites.delete(host);
      else state.allowedSites.add(host);
      break;
    }
    case "toggle-bookmark":
      if (tab) toggleBookmark(current(tab));
      break;
    case "dismiss-update":
      state.updateDismissed = true;
      state.popover = null;
      break;
    case "show-update-steps":
      state.popover = null;
      toast("更新の手順: cef-rs の版を上げて、ビルドし直す(完成図では動きません)");
      break;
    case "close-overlay":
      state.panel = null;
      state.popover = null;
      break;
    case "login": {
      const host = target.dataset.host!;
      if (state.savedPasswords.has(host)) toast("ログインしました");
      else state.passwordPrompt = host;
      break;
    }
    case "save-password":
      state.savedPasswords.add(target.dataset.host!);
      state.passwordPrompt = null;
      toast("パスワードを保存しました");
      break;
    case "dismiss-password":
    case "never-password":
      state.passwordPrompt = null;
      break;
    default:
      return;
  }
  e.preventDefault();
  render();
});

// タブの右クリック: メニューを開く(ブラウザのいつものメニューは出さない)
stripEl.addEventListener("contextmenu", (e) => {
  const tab = (e.target as HTMLElement).closest<HTMLElement>(".tab");
  if (!tab) return;
  e.preventDefault();
  state.tabMenu = { id: Number(tab.dataset.id), x: e.clientX, y: e.clientY };
  state.popover = "tabMenu";
  state.panel = null;
  render();
});

// メニューを開いている間の Esc で閉じる
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || (state.popover !== "tabMenu" && state.popover !== "menu")) return;
  state.popover = null;
  e.preventDefault();
  render();
});

// ワークスペースのモーダルを開いている間のキー: 数字で選び、Esc で閉じる
// 拡大・縮小と開発者ツールのキー。本物では裏側(Rust)で受け取る(app/src/shared/keyboard.rs)
document.addEventListener("keydown", (e) => {
  const mac = /Mac/i.test(navigator.userAgent);
  const mod = mac ? e.metaKey : e.ctrlKey;
  let handled = true;
  if (e.key === "F12" || (e.code === "KeyI" && (mac ? e.metaKey && e.altKey : e.ctrlKey && e.shiftKey))) {
    state.devtools = !state.devtools;
  } else if (mod && (e.key === "+" || e.key === "=" || e.key === ";")) {
    changeZoom(1, true);
  } else if (mod && (e.key === "-" || e.key === "_")) {
    changeZoom(-1, true);
  } else if (mod && e.key === "0") {
    changeZoom(0, true);
  } else {
    handled = false;
  }
  if (!handled) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  render();
});

// Ctrl+ホイール(Macは ⌘+ホイール)。本物では CEF のままで効く
pageAreaEl.addEventListener(
  "wheel",
  (e) => {
    if (!(e.ctrlKey || e.metaKey) || (e.target as Element).closest(".devtools")) return;
    e.preventDefault();
    changeZoom(e.deltaY < 0 ? 1 : -1, true);
    render();
  },
  { passive: false },
);

document.addEventListener("keydown", (e) => {
  if (state.popover !== "workspaces") return;
  if (e.key === "Escape") {
    state.popover = null;
  } else if (/^[1-9]$/.test(e.key) && Number(e.key) <= state.workspaces.length) {
    switchWorkspace(Number(e.key) - 1);
  } else {
    return;
  }
  e.preventDefault();
  render();
});

document.addEventListener("submit", (e) => {
  const form = e.target as HTMLFormElement;
  if (!form.dataset.form) return;
  e.preventDefault();
  const input = form.elements.namedItem("q") as HTMLInputElement;
  const page = pageFromInput(input.value);
  const tab = activeTab();
  if (page && tab) {
    navigate(tab, page);
    render();
  }
});

document.addEventListener("change", (e) => {
  const el = e.target as HTMLInputElement | HTMLSelectElement;
  if (el.dataset.setting) {
    // ラジオボタンの値を、そのまま設定に入れる(値の候補は radio() で決めたものだけ)
    (state.settings as unknown as Record<string, string>)[el.dataset.setting] = el.value;
    if (el.dataset.setting === "theme") saveTheme();
    if (el.dataset.setting === "homeBackground") rememberHomeBackground();
    toast("設定を変えました");
  } else if (el.dataset.homePicture !== undefined) {
    const file = (el as HTMLInputElement).files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      setHomePicture(String(reader.result));
      state.settings.homeBackground = "picture";
      rememberHomeBackground();
      toast("ホームの背景に絵を置きました");
      render();
    };
    reader.readAsDataURL(file);
  } else if (el.dataset.gesture) {
    state.settings.gestures[el.dataset.gesture] = el.value as GestureAction;
    toast(`${arrowsOf(el.dataset.gesture)} を「${ACTION_LABELS[el.value as GestureAction]}」にしました`);
  }
});

attachGestures(pageAreaEl, trailEl, {
  onTrack(dirs) {
    const action = state.settings.gestures[dirs];
    hintEl.textContent = dirs ? `${arrowsOf(dirs)}  ${action ? ACTION_LABELS[action] : "—"}` : "";
    hintEl.classList.toggle("show", dirs !== "");
  },
  onEnd(dirs) {
    hintEl.classList.remove("show");
    if (!dirs) return;
    const action = state.settings.gestures[dirs];
    if (!action || action === "none") {
      toast(`${arrowsOf(dirs)} には何も割り当てていません`);
      return;
    }
    runAction(action);
    toast(`${arrowsOf(dirs)}  ${ACTION_LABELS[action]}`);
    render();
  },
});

// ---- 配色 ----
// 設定の配色を、<html> の data-theme(dark / light)に映す。CSS はこの属性で変数を切り替える。
// 「システムに合わせる」は、OS の明るさの設定を読み、変わったら追いかける。
// 完成図では、帯の幅と同じく localStorage に覚えておく。

const THEME_KEY = "browser-mockup.theme";
const prefersLight = window.matchMedia("(prefers-color-scheme: light)");

function applyTheme(): void {
  const theme = state.settings.theme;
  const resolved = theme === "system" ? (prefersLight.matches ? "light" : "dark") : theme;
  document.documentElement.dataset.theme = resolved;
}

function saveTheme(): void {
  applyTheme();
  try {
    localStorage.setItem(THEME_KEY, state.settings.theme);
  } catch {
    // 覚えられなくても、今の配色はそのまま使える
  }
}

try {
  const saved = localStorage.getItem(THEME_KEY);
  if (saved === "system" || saved === "dark" || saved === "light") state.settings.theme = saved;
} catch {
  // 読めなければ、既定(システムに合わせる)のまま
}
applyTheme();
prefersLight.addEventListener("change", applyTheme);

// ---- ホームの絵 ----
// 本物では、選んだ絵をプロフィールのフォルダの home/ に写して使う。
// 完成図では、data: URL にして localStorage に覚える(大きすぎて覚えられないときは、開いている間だけ使う)。
// 絵は CSS の変数 --home-picture に入れ、ホームを描き直すたびに長い文字列を書き直さないようにする。

const HOME_PICTURE_KEY = "browser-mockup.home-picture";
let homePicture: string | null = null;

function setHomePicture(dataUrl: string | null): void {
  homePicture = dataUrl;
  const root = document.documentElement.style;
  if (dataUrl) root.setProperty("--home-picture", `url("${dataUrl}")`);
  else root.removeProperty("--home-picture");
  try {
    if (dataUrl) localStorage.setItem(HOME_PICTURE_KEY, dataUrl);
    else localStorage.removeItem(HOME_PICTURE_KEY);
  } catch {
    toast("絵が大きいので、次に開いたときは元に戻ります");
  }
}

const HOME_BACKGROUND_KEY = "browser-mockup.home-background";

function rememberHomeBackground(): void {
  try {
    localStorage.setItem(HOME_BACKGROUND_KEY, state.settings.homeBackground);
  } catch {
    // 覚えられなくても、今の選択はそのまま使える
  }
}

try {
  const bg = localStorage.getItem(HOME_BACKGROUND_KEY);
  if (bg === "scene" || bg === "picture") state.settings.homeBackground = bg;
  const saved = localStorage.getItem(HOME_PICTURE_KEY);
  if (saved) {
    homePicture = saved;
    document.documentElement.style.setProperty("--home-picture", `url("${saved}")`);
  }
} catch {
  // 読めなければ、絵なし
}

// ---- 帯の幅を変える ----
// 帯の右の縁をドラッグして幅を変え、ダブルクリックで元の幅に戻す。
// 幅は CSS の変数 --strip-width に入れるので、帯・ページ・パネルの位置がまとめて追いつく。
// 完成図では、次に開いたときのために localStorage に覚えておく(使えない環境では覚えないだけ)。

const STRIP_WIDTH_DEFAULT = 252;
const STRIP_WIDTH_MIN = 200;
const STRIP_WIDTH_MAX = 480;
const STRIP_WIDTH_KEY = "browser-mockup.strip-width";

const resizerEl = document.getElementById("strip-resizer")!;

function setStripWidth(width: number, remember: boolean): void {
  const clamped = Math.round(Math.min(STRIP_WIDTH_MAX, Math.max(STRIP_WIDTH_MIN, width)));
  document.documentElement.style.setProperty("--strip-width", `${clamped}px`);
  if (!remember) return;
  try {
    localStorage.setItem(STRIP_WIDTH_KEY, String(clamped));
  } catch {
    // 覚えられなくても、今の幅はそのまま使える
  }
}

try {
  const saved = Number(localStorage.getItem(STRIP_WIDTH_KEY));
  if (saved) setStripWidth(saved, false);
} catch {
  // 読めなければ、CSS の既定の幅のまま
}

resizerEl.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  e.preventDefault();
  resizerEl.setPointerCapture(e.pointerId);
  resizerEl.classList.add("dragging");
  document.body.classList.add("resizing-strip");
});

resizerEl.addEventListener("pointermove", (e) => {
  if (!resizerEl.hasPointerCapture(e.pointerId)) return;
  // 帯は窓の左端から始まるので、ポインタの x がそのまま帯の幅になる
  setStripWidth(e.clientX, false);
});

function endResize(e: PointerEvent): void {
  if (!resizerEl.hasPointerCapture(e.pointerId)) return;
  resizerEl.releasePointerCapture(e.pointerId);
  resizerEl.classList.remove("dragging");
  document.body.classList.remove("resizing-strip");
  // 取り消し(pointercancel)の x は当てにならないので、最後に動かした幅をそのまま覚える
  setStripWidth(parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--strip-width")), true);
}
resizerEl.addEventListener("pointerup", endResize);
resizerEl.addEventListener("pointercancel", endResize);

resizerEl.addEventListener("dblclick", () => {
  setStripWidth(STRIP_WIDTH_DEFAULT, true);
  toast("帯の幅を元に戻しました");
});

// ---- タブの並びをドラッグで入れ替える ----
// タブを押したまま上下に動かすと、離した所へ移る。分割で並べている2つは、まとめて動かす
// (分割の線が、隣り合う2つのタブをつなぐ作りのため)。
// ドラッグの間は描き直すとタブの要素が入れ替わってしまうので、描き直しを止める。

interface TabDrag {
  pointerId: number;
  startY: number;
  /** 動かすタブ(分割中なら2つ) */
  moving: number[];
  /** 4px 以上動いて、ドラッグが始まったか */
  started: boolean;
  /** 動かさないタブの並びの中で、入れる位置 */
  insertAt: number;
}

let tabDrag: TabDrag | null = null;
/** ドラッグのあとに来るクリックで、タブを選び直さないようにする */
let suppressClick = false;

const tabEl = (id: number): HTMLElement | null => stripEl.querySelector<HTMLElement>(`.tab[data-id="${id}"]`);

/** ポインタの高さから、動かさないタブの並びの中の入れる位置を決める */
function dropIndex(rest: number[], y: number): number {
  let index = 0;
  for (const id of rest) {
    const rect = tabEl(id)?.getBoundingClientRect();
    if (rect && y > rect.top + rect.height / 2) index++;
  }
  // 分割の2つの間には入れない(入れようとしたら、2つのあとにずらす)
  const split = ws().split;
  if (split && !tabDrag?.moving.includes(split[0])) {
    const top = rest.indexOf(split[0]);
    if (top >= 0 && rest[top + 1] === split[1] && index === top + 1) index = top + 2;
  }
  return index;
}

/** 入れる位置に、緑の線を出す */
function showDropLine(rest: number[], index: number): void {
  stripEl.querySelectorAll(".drop-before, .drop-after").forEach((el) => el.classList.remove("drop-before", "drop-after"));
  if (index < rest.length) tabEl(rest[index])?.classList.add("drop-before");
  else if (rest.length > 0) tabEl(rest[rest.length - 1])?.classList.add("drop-after");
}

stripEl.addEventListener("pointerdown", (e) => {
  const target = e.target as HTMLElement;
  const tab = target.closest<HTMLElement>(".tab");
  if (!tab || e.button !== 0 || target.closest("button")) return;
  const id = Number(tab.dataset.id);
  const split = ws().split;
  tabDrag = {
    pointerId: e.pointerId,
    startY: e.clientY,
    moving: split?.includes(id) ? [...split] : [id],
    started: false,
    insertAt: -1,
  };
});

window.addEventListener("pointermove", (e) => {
  if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
  if (!tabDrag.started) {
    if (Math.abs(e.clientY - tabDrag.startY) < 4) return;
    tabDrag.started = true;
    document.body.classList.add("dragging-tab");
    tabDrag.moving.forEach((id) => tabEl(id)?.classList.add("dragging"));
  }
  const rest = ws()
    .tabs.map((t) => t.id)
    .filter((id) => !tabDrag!.moving.includes(id));
  tabDrag.insertAt = dropIndex(rest, e.clientY);
  showDropLine(rest, tabDrag.insertAt);
});

function endTabDrag(e: PointerEvent, drop: boolean): void {
  if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
  const drag = tabDrag;
  tabDrag = null;
  document.body.classList.remove("dragging-tab");
  if (!drag.started) return;
  // 離した直後のクリックだけを捨てる。押した所と離した所が別の要素だとクリックが来ないので、
  // 次の処理の順番で解除し、あとの普通のクリックまで捨てないようにする
  suppressClick = true;
  window.setTimeout(() => (suppressClick = false), 0);
  if (drop && drag.insertAt >= 0) {
    const w = ws();
    const moving = drag.moving.map((id) => w.tabs.find((t) => t.id === id)!);
    const rest = w.tabs.filter((t) => !drag.moving.includes(t.id));
    rest.splice(drag.insertAt, 0, ...moving);
    w.tabs = rest;
  }
  render();
}
window.addEventListener("pointerup", (e) => endTabDrag(e, true));
window.addEventListener("pointercancel", (e) => endTabDrag(e, false));

// ドラッグを終えた直後のクリックは捨てる(ほかのクリックの処理より先に受け取る)
document.addEventListener(
  "click",
  (e) => {
    if (!suppressClick) return;
    suppressClick = false;
    e.stopPropagation();
    e.preventDefault();
  },
  true,
);

// ダウンロードの進み具合(仮)
window.setInterval(() => {
  let changed = false;
  for (const d of state.downloads) {
    if (d.progress >= 1) continue;
    d.progress = Math.min(1, d.progress + 0.03);
    changed = true;
    if (d.progress >= 1) toast(`ダウンロードが終わりました: ${d.name}`);
  }
  if (!changed) return;
  // パネルを開いていないときは、帯のしるしだけを描き直せば足りるが、完成図なので全体を描き直す
  // (入力欄を書き換えないよう、アドレスバーに文字を打っている間は描き直さない)
  if (document.activeElement?.tagName === "INPUT") return;
  // タブをドラッグしている間も描き直さない
  if (tabDrag) return;
  render();
}, 600);

render();
