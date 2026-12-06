// 浮き(開いた部品の四角だけ、ページの上に重ねる画面)のスクリプト。
// 裏側から状態を受け取り、開いている部品を1つだけ描いて、その大きさを測って裏側へ送る。
// 裏側は、その大きさで浮きを見せ、焦点を移す。外(殻・ページ)を押すと焦点が外れるので閉じる(Phase 1)。

import "../common/base.css";
import "./overlay.css";
import { icon } from "../common/icons";
import { onState, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState } from "../common/types";

const rootEl = document.getElementById("root")!;

/** 部品を開いているか(閉じる依頼を二重に送らないため) */
let open = false;

/** ロゴのメニュー。Phase 2 は設定と終了だけ。ほかの項目は、それぞれの Phase で足す */
function renderMenu(): string {
  return `<div class="popover app-menu" role="menu" aria-label="Nocta のメニュー">
    <button type="button" class="menu-item" role="menuitem" data-command="settings">${icon("settings")}<span>設定</span></button>
    <div class="menu-sep"></div>
    <button type="button" class="menu-item" role="menuitem" data-command="quit">${icon("power")}<span>終了</span></button>
  </div>`;
}

function render(state: AppState): void {
  applyTheme(state.theme);
  if (!state.popover) {
    rootEl.innerHTML = "";
    open = false;
    return;
  }
  rootEl.innerHTML = renderMenu();
  open = true;
  // 隠れている間も、大きさは測れる(レイアウトは描かなくても計算される)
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

function report(promise: Promise<unknown>): void {
  promise.catch((e) => console.error(e));
}

// 外(殻・ページ)を押すと、このブラウザから焦点が外れる
window.addEventListener("blur", () => report(close()));
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") report(close());
});

document.addEventListener("click", (e) => {
  const item = (e.target as HTMLElement).closest<HTMLElement>("[data-command]");
  if (!item) return;
  // 閉じてから動かす(閉じる依頼と動きの依頼が、前後しないように待つ)
  const command = item.dataset.command;
  report(
    close().then(() => {
      if (command === "settings") return send("view", { name: "settings" });
      if (command === "quit") return send("window", { op: "close" });
      return undefined;
    }),
  );
});

// 浮きでは、右クリックのメニューを出さない
document.addEventListener("contextmenu", (e) => e.preventDefault());
