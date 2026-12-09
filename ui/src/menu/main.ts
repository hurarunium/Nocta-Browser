// メニュー(親の窓の子の、小さな別の窓に出す画面)のスクリプト。
// 裏側から状態を受け取り、開いている部品を1つだけ描いて、その大きさを測って裏側へ送る。
// 裏側は、その大きさでメニューの窓を見せ、焦点を移す。外を押すと焦点が外れるので閉じる(関門3)。
// 部品は2つ: ロゴのメニュー(menu)と、タブの右クリックのメニュー(tabMenu)。

import "../common/base.css";
import "./menu.css";
import { icon, type IconName } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState } from "../common/types";

const rootEl = document.getElementById("root")!;

/** 部品を開いているか(閉じる依頼を二重に送らないため) */
let open = false;

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function item(name: IconName, command: string, label: string, disabled = false): string {
  return `<button type="button" class="menu-item" role="menuitem" data-command="${command}" ${disabled ? "disabled" : ""}>${icon(name)}<span>${label}</span></button>`;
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
    ${item("settings", "settings", "設定")}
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
  return `<div class="popover app-menu tab-menu" role="menu" aria-label="タブのメニュー" data-tab="${tabId}">
    ${split}
    <div class="menu-sep"></div>
    ${item("reload", "tab-reload", "再読み込み")}
    ${item("tab", "tab-duplicate", "タブを複製")}
    <div class="menu-sep"></div>
    ${item("close", "tab-close", "タブを閉じる")}
  </div>`;
}

function render(state: AppState): void {
  applyTheme(state.theme);
  const popover = state.popover;
  const html =
    popover?.kind === "menu"
      ? renderMenu(state)
      : popover?.kind === "tabMenu" && state.tabs.some((t) => t.id === popover.tabId)
        ? renderTabMenu(state, popover.tabId)
        : "";
  if (!html) {
    rootEl.innerHTML = "";
    open = false;
    return;
  }
  rootEl.innerHTML = html;
  open = true;
  // 窓が隠れている間も、大きさは測れる(レイアウトは描かなくても計算される)
  const box = rootEl.firstElementChild!.getBoundingClientRect();
  send("popover/size", { w: Math.ceil(box.width), h: Math.ceil(box.height) }).catch((e) => console.error(e));
}

onState(render);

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

/** 項目を押したときの依頼 */
function commandFor(command: string, tabId: number): Promise<Response> | undefined {
  switch (command) {
    case "workspaces":
      return send("screen", { name: "workspaces" });
    case "new-tab":
      return send("tab/new");
    case "settings":
      return send("view", { name: "settings" });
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
  const tabId = Number(el.closest<HTMLElement>("[data-tab]")?.dataset.tab ?? 0);
  // 閉じてから動かす(閉じる依頼と動きの依頼が、前後しないように待つ)
  report(close().then(() => commandFor(command, tabId)));
});

// メニューでは、右クリックのメニューを出さない
document.addEventListener("contextmenu", (e) => e.preventDefault());
