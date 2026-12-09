// 左の帯(画面用のブラウザ)のスクリプト。完成図(src/mockup/main.ts)の縦のタブを、本物に移したもの。
// 状態は裏側から受け取り、操作は依頼として送るだけ(タブの並び・選んだタブ・分割の正本は裏側)。
// - タブを押すと選ぶ。× と中ボタンで閉じる。押したまま上下に動かすと並べ替える(分割中の2つはまとめて)
// - タブの右クリックで、メニューの窓にタブのメニューを出す
// - 右端のつまみで、帯の幅を変える

import "../common/base.css";
import "./side.css";
import { icon } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState, TabState } from "../common/types";

const stripEl = document.getElementById("strip")!;
const resizeEl = document.getElementById("resize")!;

let state: AppState | null = null;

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

/** タブの名前に出す文字。タイトルが無ければURL、空白のページは「新しいタブ」 */
function titleOf(tab: TabState): string {
  if (tab.view === "settings") return "設定";
  if (tab.url === "about:blank" || tab.url === "") return "新しいタブ";
  return tab.title || tab.url;
}

/** サイトの頭文字と色(ファビコンが無いとき・読めないときの代わり) */
function letterIcon(tab: TabState): string {
  const host = hostOf(tab.url).replace(/^www\./, "");
  const hue = [...host].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const letter = host ? host.charAt(0).toUpperCase() : "·";
  return `<span class="fav" style="--hue:${hue}">${esc(letter)}</span>`;
}

function favicon(tab: TabState): string {
  if (tab.view === "settings") return `<span class="fav fav-icon">${icon("settings")}</span>`;
  // 新しいタブ(サイトが無い)は、タブのアイコン
  if (!hostOf(tab.url)) return `<span class="fav fav-icon fav-blank">${icon("tab")}</span>`;
  if (!tab.favicon) return letterIcon(tab);
  // 読めなかったら、頭文字に差し替える(下の error の受け口)
  return `<img class="fav fav-img" src="${esc(tab.favicon)}" alt="" data-fallback="${esc(letterIcon(tab))}" />`;
}

function render(): void {
  if (!state) return;
  applyTheme(state.theme);
  const split = state.split;
  const tabs = state.tabs
    .map((t) => {
      const classes = ["tab"];
      if (t.id === state!.activeTabId && !state!.screen) classes.push("active");
      if (t.loading) classes.push("loading");
      if (t.asleep) classes.push("asleep");
      if (split?.includes(t.id)) classes.push("in-split");
      if (split?.[0] === t.id) classes.push("split-top");
      if (split?.[1] === t.id) classes.push("split-bottom");
      const title = titleOf(t);
      return `<div class="${classes.join(" ")}" data-id="${t.id}" title="${esc(title)}">
          <span class="tab-lead">${favicon(t)}<button type="button" class="tab-close" data-action="close" data-id="${t.id}"
            title="閉じる" aria-label="タブを閉じる">${icon("close")}</button></span>
          <span class="tab-title">${esc(title)}</span>
        </div>`;
    })
    .join("");
  stripEl.innerHTML = `<div class="tabs" role="list">${tabs}</div>
    <button type="button" class="new-tab" data-action="new">${icon("plus")}新しいタブ</button>
    <div class="spacer"></div>`;
}

onState((next) => {
  state = next;
  // ドラッグの間は描き直さない(タブの要素が入れ替わってしまうため)。終えたら描き直す
  if (!tabDrag) render();
});

// ファビコンが読めなかったら、頭文字に差し替える
stripEl.addEventListener(
  "error",
  (e) => {
    const img = e.target as HTMLElement;
    if (img instanceof HTMLImageElement && img.dataset.fallback) img.outerHTML = img.dataset.fallback;
  },
  true,
);

// ---- 押す ----

stripEl.addEventListener("click", (e) => {
  const target = e.target as HTMLElement;
  const action = target.closest<HTMLElement>("[data-action]");
  if (action?.dataset.action === "close") {
    report(send("tab/close", { id: Number(action.dataset.id) }));
    return;
  }
  if (action?.dataset.action === "new") {
    report(send("tab/new"));
    return;
  }
  const tab = target.closest<HTMLElement>(".tab");
  if (tab) report(send("tab/activate", { id: Number(tab.dataset.id) }));
});

// 中ボタンで閉じる(Chrome と同じ)
stripEl.addEventListener("auxclick", (e) => {
  if (e.button !== 1) return;
  const tab = (e.target as HTMLElement).closest<HTMLElement>(".tab");
  if (!tab) return;
  e.preventDefault();
  report(send("tab/close", { id: Number(tab.dataset.id) }));
});

// 中ボタンを押したときの、自動スクロールを出さない
stripEl.addEventListener("mousedown", (e) => {
  if (e.button === 1) e.preventDefault();
});

// タブの右クリック: メニューの窓に、タブのメニューを出す(座標は左の帯の中。裏側が窓の中の座標に直す)
document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  const tab = (e.target as HTMLElement).closest<HTMLElement>(".tab");
  if (!tab) return;
  report(
    send("popover/open", {
      kind: "tabMenu",
      tab: Number(tab.dataset.id),
      x: Math.round(e.clientX),
      y: Math.round(e.clientY),
      from: "side",
    }),
  );
});

// ---- タブの並びをドラッグで入れ替える(完成図と同じ) ----
// 押したまま上下に4px以上動かすと始まり、離した所へ移す。分割で並べている2つは、まとめて動かす。

interface TabDrag {
  pointerId: number;
  startY: number;
  /** 動かすタブ(分割中なら2つ) */
  moving: number[];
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
  const split = state?.split;
  if (split && !tabDrag?.moving.includes(split[0])) {
    const top = rest.indexOf(split[0]);
    if (top >= 0 && rest[top + 1] === split[1] && index === top + 1) index = top + 2;
  }
  return index;
}

/** 入れる位置に、線を出す */
function showDropLine(rest: number[], index: number): void {
  stripEl.querySelectorAll(".drop-before, .drop-after").forEach((el) => el.classList.remove("drop-before", "drop-after"));
  if (index < rest.length) tabEl(rest[index])?.classList.add("drop-before");
  else if (rest.length > 0) tabEl(rest[rest.length - 1])?.classList.add("drop-after");
}

stripEl.addEventListener("pointerdown", (e) => {
  const target = e.target as HTMLElement;
  const tab = target.closest<HTMLElement>(".tab");
  if (!tab || e.button !== 0 || target.closest("button") || !state) return;
  const id = Number(tab.dataset.id);
  const split = state.split;
  tabDrag = {
    pointerId: e.pointerId,
    startY: e.clientY,
    moving: split?.includes(id) ? [...split] : [id],
    started: false,
    insertAt: -1,
  };
});

window.addEventListener("pointermove", (e) => {
  if (!tabDrag || e.pointerId !== tabDrag.pointerId || !state) return;
  if (!tabDrag.started) {
    if (Math.abs(e.clientY - tabDrag.startY) < 4) return;
    tabDrag.started = true;
    document.body.classList.add("dragging-tab");
    tabDrag.moving.forEach((id) => tabEl(id)?.classList.add("dragging"));
  }
  const rest = state.tabs.map((t) => t.id).filter((id) => !tabDrag!.moving.includes(id));
  tabDrag.insertAt = dropIndex(rest, e.clientY);
  showDropLine(rest, tabDrag.insertAt);
});

function endTabDrag(e: PointerEvent, drop: boolean): void {
  if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
  const drag = tabDrag;
  tabDrag = null;
  document.body.classList.remove("dragging-tab");
  if (!drag.started) return;
  // 離した直後のクリックだけを捨てる
  suppressClick = true;
  window.setTimeout(() => (suppressClick = false), 0);
  if (drop && drag.insertAt >= 0) {
    report(send("tab/move", { ids: drag.moving.join(","), index: drag.insertAt }));
  }
  render();
}
window.addEventListener("pointerup", (e) => endTabDrag(e, true));
window.addEventListener("pointercancel", (e) => endTabDrag(e, false));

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

// ---- 帯の幅のつまみ ----
// 帯の外(ページの上)へ出ても動きを受けられるよう、ポインタを捕まえる。幅は裏側が範囲に収めて並べ直し、保存する

let resize: { x: number; width: number } | null = null;

resizeEl.addEventListener("pointerdown", (e) => {
  resize = { x: e.screenX, width: window.innerWidth };
  resizeEl.setPointerCapture(e.pointerId);
  resizeEl.classList.add("dragging");
});

resizeEl.addEventListener("pointermove", (e) => {
  if (!resize) return;
  report(send("side", { w: resize.width + (e.screenX - resize.x) }));
});

function endResize(): void {
  resize = null;
  resizeEl.classList.remove("dragging");
}

resizeEl.addEventListener("pointerup", endResize);
resizeEl.addEventListener("pointercancel", endResize);
