// メニュー(親の窓の子の、小さな別の窓に出す画面)のスクリプト。
// 裏側から状態を受け取り、開いている部品を1つだけ描いて、その大きさを測って裏側へ送る。
// 裏側は、その大きさでメニューの窓を見せ、焦点を移す。外を押すと焦点が外れるので閉じる(関門3)。
// 部品: ロゴのメニュー(menu)、タブの右クリックのメニュー(tabMenu)、ブックマークと履歴の一覧(bookmarks・history)、
// 倍率(zoom。上の帯の虫眼鏡から)、ページからの許可を尋ねる部品(permission。裏側が開く)、
// ダウンロードの一覧(downloads)、更新の知らせ(update。左の帯の「更新があります」から)、
// 止めた広告・追跡(shield。URL欄の盾から)。

import "../common/base.css";
import "./menu.css";
import { icon, type IconName } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { esc, faviconImg, hostOf, installFaviconFallback } from "../common/site";
import { applyTheme } from "../common/theme";
import type { AppState, DownloadState, HistoryEntry, TabState } from "../common/types";

const rootEl = document.getElementById("root")!;

/** 部品を開いているか(閉じる依頼を二重に送らないため) */
let open = false;

function item(name: IconName, command: string, label: string, disabled = false): string {
  return `<button type="button" class="menu-item" role="menuitem" data-command="${command}" ${disabled ? "disabled" : ""}>${icon(name)}<span>${label}</span></button>`;
}

/** いまのタブ(Webのページのときだけ。倍率の行・開発者ツールに使う) */
function webTab(state: AppState): TabState | undefined {
  const tab = state.tabs.find((t) => t.id === state.activeTabId);
  return !state.screen && tab?.view === "web" ? tab : undefined;
}

/** 倍率の − 倍率 + の並び。押してもメニューを閉じない(Chrome と同じ) */
function zoomButtons(zoom: number, disabled: boolean): string {
  const off = disabled ? "disabled" : "";
  return `<button type="button" class="zoom-btn" data-command="zoom-out" title="縮小" aria-label="縮小" ${off}>−</button>
    <button type="button" class="zoom-value" data-command="zoom-reset" title="100% に戻す" ${off}>${zoom}%</button>
    <button type="button" class="zoom-btn" data-command="zoom-in" title="拡大" aria-label="拡大" ${off}>+</button>`;
}

/** ロゴのメニュー。ワークスペースは目立たせないため、先頭に今の色の点と名前を1行だけ置く(完成図と同じ) */
function renderMenu(state: AppState): string {
  const ws = state.workspaces.find((w) => w.id === state.activeWorkspaceId);
  const workspace = ws
    ? `<button type="button" class="menu-item" role="menuitem" data-command="workspaces" style="--ws:${esc(ws.color)}">
        <span class="menu-ws-dot"><span class="ws-dot"></span></span><span>ワークスペース: ${esc(ws.name)}</span></button>
      <div class="menu-sep"></div>`
    : "";
  return `<div class="popover app-menu" role="menu" aria-label="Nocta のメニュー">
    ${workspace}
    ${item("tab", "new-tab", "新しいタブ")}
    ${item("home", "home", "ホーム")}
    ${item("bookmark", "bookmarks", "ブックマーク")}
    ${item("clock", "history", "履歴")}
    ${item("download", "downloads", "ダウンロード")}
    ${item("settings", "settings", "設定")}
    <div class="menu-sep"></div>
    <div class="menu-zoom"><span>拡大・縮小</span>${zoomButtons(webTab(state)?.zoom ?? 100, !webTab(state))}</div>
    <button type="button" class="menu-item" role="menuitem" data-command="devtools" ${webTab(state) ? "" : "disabled"}>${icon("code")}<span>開発者ツール</span><kbd>F12</kbd></button>
    <div class="menu-sep"></div>
    ${item("power", "quit", "終了")}
  </div>`;
}

/** タブの右クリックのメニュー。並べて表示は「いまのタブ」と「右クリックしたタブ」を2列にする(完成図と同じ) */
function renderTabMenu(state: AppState, tabId: number): string {
  const inSplit = state.split?.includes(tabId) ?? false;
  const split = inSplit
    ? item("split", "unsplit", "並べて表示をやめる")
    : item("split", "split", "いまのタブと並べて表示", tabId === state.activeTabId);
  const tab = state.tabs.find((t) => t.id === tabId);
  const isWeb = !!tab && tab.view === "web" && /^(https?|file):/i.test(tab.url);
  const bookmarked = !!tab && state.bookmarks.some((b) => b.url === tab.url);
  return `<div class="popover app-menu tab-menu" role="menu" aria-label="タブのメニュー" data-tab="${tabId}">
    ${split}
    <div class="menu-sep"></div>
    ${item("reload", "tab-reload", "再読み込み")}
    ${item("tab", "tab-duplicate", "タブを複製")}
    ${item("star", "tab-bookmark", bookmarked ? "ブックマークから外す" : "ブックマークに入れる", !isWeb)}
    <div class="menu-sep"></div>
    ${item("close", "tab-close", "タブを閉じる")}
  </div>`;
}

// ---- ダウンロードの一覧 ----

/** バイト数を、読める大きさにする */
function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

function downloadRow(d: DownloadState): string {
  let detail: string;
  let actions: string;
  let bar = "";
  if (d.status === "progress") {
    const ratio = d.total > 0 ? Math.min(1, d.received / d.total) : 0;
    detail = d.total > 0 ? `${Math.round(ratio * 100)}% · ${sizeText(d.received)} / ${sizeText(d.total)}` : sizeText(d.received);
    bar = `<span class="bar ${d.total > 0 ? "" : "unknown"}"><span style="width:${ratio * 100}%"></span></span>`;
    actions = `<button type="button" class="dl-btn" data-command="download-cancel" data-id="${d.id}">止める</button>`;
  } else if (d.status === "done") {
    detail = `${sizeText(d.total > 0 ? d.total : d.received)} · 完了`;
    actions = `<button type="button" class="dl-btn" data-command="download-open" data-id="${d.id}">開く</button>
      <button type="button" class="dl-btn" data-command="download-reveal" data-id="${d.id}">フォルダで表示</button>`;
  } else {
    detail = d.status === "canceled" ? "止めました" : "失敗しました";
    actions = "";
  }
  return `<div class="download-row ${d.status}">
    <span class="list-main"><span>${esc(d.name)}</span><small>${esc(detail)}</small>${bar}</span>
    <span class="dl-actions">${actions}</span>
  </div>`;
}

function renderDownloads(state: AppState): string {
  const body = state.downloads.map(downloadRow).join("");
  const finished = state.downloads.some((d) => d.status !== "progress");
  const footer = finished
    ? `<footer class="panel-footer"><button type="button" class="panel-clear" data-command="download-clear">終わったものを一覧から消す</button></footer>`
    : "";
  return panel("ダウンロード", "downloads", body, "まだありません。保存先は「ダウンロード」フォルダです。", footer);
}

// ---- 更新の知らせ ----

function renderUpdate(state: AppState): string {
  const u = state.update;
  if (!u) return "";
  const script = state.os === "mac" ? "./scripts/update.sh" : ".\\scripts\\update.ps1";
  return `<div class="popover update-pop" role="dialog" aria-label="更新の知らせ">
    <h3>新しい版が出ています</h3>
    <p>CEF ${esc(u.cef)}(いまは ${esc(state.version.cef)})。安全のための修正が入っていることがあります。</p>
    <p class="update-steps">リポジトリで <code>${script}</code> を実行すると、cef クレートを ${esc(u.crate)} に上げてビルドし直します。</p>
    <div class="permission-actions">
      <button type="button" class="pop-btn" data-command="update-dismiss">あとで</button>
    </div>
  </div>`;
}

// ---- 盾の部品(URL欄の盾から。止めた広告・追跡と、サイトの例外。完成図と同じ) ----

function renderShield(state: AppState): string {
  const s = state.shield;
  if (!s) return "";
  const note = s.disabled
    ? `<p class="note">設定で、広告と追跡を止めていません</p>`
    : s.off
    ? `<p class="note">このサイトでは止めていません</p>`
    : !s.ready
      ? `<p class="note">規則を読み込んでいます</p>`
      : s.hosts.length
        ? `<ul>${s.hosts.map((h) => `<li>${esc(h)}</li>`).join("")}</ul>`
        : `<p class="note">まだ何も止めていません</p>`;
  return `<div class="popover shield-pop" role="dialog" aria-label="止めた広告・追跡">
    <h3>${esc(s.host)} で止めたもの</h3>
    <div class="counts">
      <div><b>${s.off ? 0 : s.ads}</b>広告</div>
      <div><b>${s.off ? 0 : s.trackers}</b>追跡</div>
    </div>
    ${note}
    ${s.disabled ? "" : `<button type="button" class="pop-btn" data-command="shield-toggle">${s.off ? "このサイトでも止める" : "このサイトでは止めない"}</button>`}
  </div>`;
}

// ---- 倍率の部品(上の帯の虫眼鏡から) ----

function renderZoom(state: AppState): string {
  const tab = webTab(state);
  if (!tab) return "";
  return `<div class="popover zoom-pop" role="dialog" aria-label="拡大・縮小">
    <p class="zoom-where">${esc(hostOf(tab.url))}</p>
    <div class="zoom-row">${zoomButtons(tab.zoom, false)}</div>
  </div>`;
}

// ---- ページからの許可を尋ねる部品 ----

function renderPermission(state: AppState): string {
  const p = state.permission;
  if (!p) return "";
  return `<div class="popover permission-pop" role="alertdialog" aria-label="許可のお願い">
    <p class="permission-site">${esc(hostOf(p.origin) || p.origin)}</p>
    <p class="permission-ask">${esc(p.kinds.join("・"))}を使おうとしています。</p>
    <div class="permission-actions">
      <button type="button" class="pop-btn" data-command="permission-deny">許可しない</button>
      <button type="button" class="pop-btn primary" data-command="permission-allow">許可する</button>
    </div>
  </div>`;
}

// ---- パスワード(保存するか尋ねる・ユーザー名を選ぶ) ----

function renderPassword(state: AppState): string {
  const p = state.password;
  if (!p) return "";
  const site = esc(hostOf(p.origin) || p.origin);
  if (p.kind === "save") {
    const user = p.usernames[0] ?? "";
    return `<div class="popover permission-pop" role="alertdialog" aria-label="パスワードの保存">
      <p class="permission-site">${site}</p>
      <p class="permission-ask">${user ? `${esc(user)} の` : ""}パスワードを保存しますか?</p>
      <div class="permission-actions">
        <button type="button" class="pop-btn" data-command="password-never">このサイトでは保存しない</button>
        <button type="button" class="pop-btn" data-command="password-skip" data-first-focus>今回はしない</button>
        <button type="button" class="pop-btn primary" data-command="password-save">保存する</button>
      </div>
    </div>`;
  }
  return `<div class="popover permission-pop" role="dialog" aria-label="入れるユーザー名">
    <p class="permission-site">${site}</p>
    <p class="permission-ask">どのユーザー名で入りますか?</p>
    <div class="password-users">${p.usernames
      .map((u) => `<button type="button" class="menu-item" data-command="password-pick" data-user="${esc(u)}"><span>${esc(u || "(ユーザー名なし)")}</span></button>`)
      .join("")}</div>
  </div>`;
}

// ---- ブックマークと履歴の一覧(完成図のパネル。ページの場所の左上に出す) ----

/** 履歴の「すべて消す」を一度押したか(もう一度押すと消す) */
let confirmClear = false;

/** 一覧の1行。押すとそのURLを開き、× で消す */
function listRow(url: string, title: string, deleteCommand: string, id: number, lead: string): string {
  return `<div class="list-row">
    <button type="button" class="list-item" data-command="open" data-url="${esc(url)}" title="${esc(url)}">
      ${lead}<span class="list-main"><span>${esc(title || url)}</span><small>${esc(url)}</small></span></button>
    <button type="button" class="list-delete" data-command="${deleteCommand}" data-id="${id}"
      title="消す" aria-label="${esc(title || url)} を消す">${icon("close")}</button>
  </div>`;
}

function panel(title: string, kind: string, body: string, empty: string, footer = ""): string {
  return `<div class="popover panel panel-${kind}" role="dialog" aria-label="${title}">
    <header class="panel-header"><h2>${title}</h2>
      <button type="button" class="panel-close" data-command="close" title="閉じる" aria-label="閉じる">${icon("close")}</button></header>
    <div class="panel-body">${body || `<p class="panel-empty">${empty}</p>`}</div>
    ${footer}
  </div>`;
}

function renderBookmarks(state: AppState): string {
  const body = state.bookmarks.map((b) => listRow(b.url, b.title, "bookmark-delete", b.id, faviconImg(b.url))).join("");
  return panel("ブックマーク", "bookmarks", body, "まだありません。URL欄の星で入れられます。");
}

/** 見た時刻。今日なら時:分、ほかは月/日 */
function timeOf(entry: HistoryEntry, now: Date): string {
  const t = new Date(entry.time);
  if (t.toDateString() === now.toDateString()) return `${t.getHours()}:${String(t.getMinutes()).padStart(2, "0")}`;
  return `${t.getMonth() + 1}/${t.getDate()}`;
}

function renderHistory(state: AppState): string {
  const now = new Date();
  const body = state.history
    .map((h) => listRow(h.url, h.title, "history-delete", h.id, `<span class="list-time">${timeOf(h, now)}</span>`))
    .join("");
  const footer = state.history.length
    ? `<footer class="panel-footer">
        <button type="button" class="panel-clear ${confirmClear ? "confirm" : ""}" data-command="history-clear">
          ${confirmClear ? "もう一度押すと、履歴をすべて消します" : "履歴をすべて消す"}</button></footer>`
    : "";
  return panel("履歴", "history", body, "まだありません。", footer);
}

/** いま描いているもの(同じなら描き直さない。一覧のスクロールの位置を保つため) */
let renderedHtml = "";
let latest: AppState | null = null;

function render(state: AppState): void {
  latest = state;
  applyTheme(state.theme);
  const popover = state.popover;
  if (popover?.kind !== "history") confirmClear = false;
  const html =
    popover?.kind === "menu"
      ? renderMenu(state)
      : popover?.kind === "tabMenu" && state.tabs.some((t) => t.id === popover.tabId)
        ? renderTabMenu(state, popover.tabId)
        : popover?.kind === "bookmarks"
          ? renderBookmarks(state)
          : popover?.kind === "history"
            ? renderHistory(state)
            : popover?.kind === "zoom"
              ? renderZoom(state)
              : popover?.kind === "permission"
                ? renderPermission(state)
                : popover?.kind === "downloads"
                  ? renderDownloads(state)
                  : popover?.kind === "update"
                    ? renderUpdate(state)
                    : popover?.kind === "shield"
                      ? renderShield(state)
                      : popover?.kind === "passwordSave" || popover?.kind === "passwordPick"
                        ? renderPassword(state)
                        : "";
  if (!html) {
    rootEl.innerHTML = "";
    renderedHtml = "";
    open = false;
    return;
  }
  open = true;
  if (html === renderedHtml) return;
  // 一覧を描き直しても、スクロールの位置は保つ(× で消したとき)
  const scroll = rootEl.querySelector(".panel-body")?.scrollTop ?? 0;
  rootEl.innerHTML = html;
  renderedHtml = html;
  const body = rootEl.querySelector(".panel-body");
  if (body) body.scrollTop = scroll;
  disarm();
  focusFirst();
  // 窓が隠れている間も、大きさは測れる(レイアウトは描かなくても計算される)
  const box = rootEl.firstElementChild!.getBoundingClientRect();
  send("popover/size", { w: Math.ceil(box.width), h: Math.ceil(box.height) }).catch((e) => console.error(e));
}

/** 尋ねる部品(許可・パスワード)のボタンを、出てから押せるようにするまでの時間(ミリ秒) */
const ARM_DELAY = 500;
let armedAt = 0;

/** 尋ねる部品のボタンを、しばらく押せなくする(連打させるページで、急に出た部品を誤って押さないように) */
function disarm(): void {
  armedAt = performance.now() + ARM_DELAY;
}

/**
 * はじめに選んでおくボタン(data-first-focus)へ焦点を移す。
 * 窓が焦点を得ると、Chromium が先頭のボタンを選ぶ。「保存しますか」の先頭は「このサイトでは保存しない」なので、
 * ログインの直後に Enter を続けて押しても選ばれないよう、害のない「今回はしない」に移す
 */
function focusFirst(): void {
  rootEl.querySelector<HTMLElement>("[data-first-focus]")?.focus();
}

// Chromium が先頭のボタンを選んだあとに移す
window.addEventListener("focus", () => {
  disarm();
  setTimeout(focusFirst, 0);
});

onState(render);
installFaviconFallback(rootEl);

/** 閉じる依頼を送る */
async function close(): Promise<void> {
  if (!open) return;
  open = false;
  await send("popover/close");
}

// 外(上の帯・左の帯・ページ・ほかのアプリ)を押すと、メニューの窓から焦点が外れる
window.addEventListener("blur", () => report(close()));
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") report(close());
});

/** 項目を押したときの依頼(押したあと、メニューを閉じるもの) */
function commandFor(command: string, tabId: number, el: HTMLElement): Promise<Response> | undefined {
  switch (command) {
    case "home":
      return send("view", { name: "home" });
    case "bookmarks":
      return send("popover/open", { kind: "bookmarks" });
    case "history":
      return send("popover/open", { kind: "history" });
    case "downloads":
      return send("popover/open", { kind: "downloads" });
    case "open":
      return send("navigate", { input: el.dataset.url! });
    case "tab-bookmark":
      return send("bookmark/toggle", { tab: tabId });
    case "workspaces":
      return send("screen", { name: "workspaces" });
    case "new-tab":
      return send("tab/new");
    case "settings":
      return send("view", { name: "settings" });
    case "devtools":
      return send("devtools");
    case "quit":
      return send("window", { op: "close" });
    case "split":
      return send("split", { id: tabId });
    case "unsplit":
      return send("unsplit");
    case "tab-reload":
      return send("tab/reload", { id: tabId });
    case "tab-duplicate":
      return send("tab/duplicate", { id: tabId });
    case "tab-close":
      return send("tab/close", { id: tabId });
    default:
      return undefined;
  }
}

document.addEventListener("click", (e) => {
  const el = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-command]");
  if (!el || el.disabled) return;
  const command = el.dataset.command!;
  // 尋ねる部品は、出た直後には押せない。押せないうちに押されたら、さらに待つ(連打が続くあいだは押せない)
  if (/^(permission|password)-/.test(command) && performance.now() < armedAt) {
    disarm();
    return;
  }
  // 一覧の中の操作(消す)は、一覧を閉じずに続けて押せるようにする
  switch (command) {
    case "bookmark-delete":
      report(send("bookmark/delete", { id: Number(el.dataset.id) }));
      return;
    case "history-delete":
      report(send("history/delete", { id: Number(el.dataset.id) }));
      return;
    case "download-open":
    case "download-reveal":
    case "download-cancel":
      report(send(command.replace("-", "/"), { id: Number(el.dataset.id) }));
      return;
    case "download-clear":
      report(send("download/clear"));
      return;
    case "update-dismiss":
      open = false;
      report(send("update/dismiss"));
      return;
    case "zoom-in":
    case "zoom-out":
    case "zoom-reset":
      report(send("zoom", { op: command.slice(5) }));
      return;
    // 止める・止めないを切り替える。部品は開いたまま、新しい状態を出す(裏側がページを読み込み直す)
    case "shield-toggle":
      report(send("shield/toggle"));
      return;
    // 許可の答えは、裏側が部品を閉じる
    case "permission-allow":
    case "permission-deny":
      open = false;
      report(send("permission", { allow: command === "permission-allow" ? 1 : 0 }));
      return;
    // パスワードの答えは、裏側が部品を閉じる
    case "password-save":
    case "password-skip":
    case "password-never":
      open = false;
      report(send("password/save", { choice: command.slice(9) }));
      return;
    case "password-pick":
      open = false;
      report(send("password/pick", { user: el.dataset.user ?? "" }));
      return;
    case "history-clear":
      if (confirmClear) {
        confirmClear = false;
        report(send("history/clear"));
      } else {
        confirmClear = true;
        if (latest) render(latest);
      }
      return;
  }
  const tabId = Number(el.closest<HTMLElement>("[data-tab]")?.dataset.tab ?? 0);
  // 閉じてから動かす(閉じる依頼と動きの依頼が、前後しないように待つ)
  report(close().then(() => commandFor(command, tabId, el)));
});

// メニューでは、右クリックのメニューを出さない
document.addEventListener("contextmenu", (e) => e.preventDefault());
