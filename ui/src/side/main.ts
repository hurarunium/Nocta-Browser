// 左の帯(画面用のブラウザ)のスクリプト。完成図(src/mockup/main.ts)の縦のタブを、本物に移したもの。
// Phase 2 はタブが1つで、並べて見せるだけ。タブの操作は Phase 3。右端のつまみで、帯の幅を変える。

import "../common/base.css";
import "./side.css";
import { icon } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState, TabState } from "../common/types";

const stripEl = document.getElementById("strip")!;
const resizeEl = document.getElementById("resize")!;

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

/** タブの名前に出す文字。Webのページでないとき(空白のページ)は空にする */
function addressOf(tab: TabState): string {
  if (tab.view !== "web" || tab.url === "about:blank") return "";
  return tab.url;
}

/** サイトの頭文字と色(ファビコンの代わり。本物のファビコンは Phase 3) */
function favicon(tab: TabState): string {
  if (tab.view === "settings") return `<span class="fav fav-icon">${icon("settings")}</span>`;
  const host = hostOf(tab.url).replace(/^www\./, "");
  const hue = [...host].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const letter = host ? host.charAt(0).toUpperCase() : "·";
  return `<span class="fav" style="--hue:${hue}">${esc(letter)}</span>`;
}

function render(state: AppState): void {
  applyTheme(state.theme);
  const tabs = state.tabs
    .map((t) => {
      const classes = ["tab"];
      if (t.id === state.activeTabId) classes.push("active");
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

onState(render);

// ---- 帯の幅のつまみ ----
// 帯の外(ページの上)へ出ても動きを受けられるよう、ポインタを捕まえる。幅は裏側が範囲に収めて並べ直す

let drag: { x: number; width: number } | null = null;

resizeEl.addEventListener("pointerdown", (e) => {
  drag = { x: e.screenX, width: window.innerWidth };
  resizeEl.setPointerCapture(e.pointerId);
  resizeEl.classList.add("dragging");
});

resizeEl.addEventListener("pointermove", (e) => {
  if (!drag) return;
  report(send("side", { w: drag.width + (e.screenX - drag.x) }));
});

function endDrag(): void {
  drag = null;
  resizeEl.classList.remove("dragging");
}

resizeEl.addEventListener("pointerup", endDrag);
resizeEl.addEventListener("pointercancel", endDrag);

// 左の帯では、右クリックのメニューを出さない(タブの右クリックのメニューは Phase 3)
document.addEventListener("contextmenu", (e) => e.preventDefault());
