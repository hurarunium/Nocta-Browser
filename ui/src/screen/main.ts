// 画面(ページの場所に、ページの代わりに出す画面用のブラウザ)のスクリプト。完成図の設定を、本物に移したもの。
// いまのタブが settings のとき、裏側がページを隠して、この画面を見せる。ホーム・ワークスペースの画面は Phase 3・4。

import "../common/base.css";
import "./screen.css";
import { onState, report, send } from "../common/ipc";
import { applyTheme } from "../common/theme";
import type { AppState, Theme } from "../common/types";

const screenEl = document.getElementById("screen")!;

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

// ---- 設定 ----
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

/** 描き直すのは、中身が変わったときだけ(ラジオボタンの焦点を保つため) */
let renderedKey = "";

function render(state: AppState): void {
  applyTheme(state.theme);
  const tab = state.tabs.find((t) => t.id === state.activeTabId);
  const settings = tab?.view === "settings";
  const key = settings ? `settings:${state.theme}` : "";
  if (key === renderedKey) return;
  renderedKey = key;
  screenEl.innerHTML = settings ? renderSettings(state) : "";
}

onState(render);

document.addEventListener("change", (e) => {
  const el = e.target as HTMLInputElement;
  if (el.dataset.setting === "theme") {
    report(send("settings", { key: "theme", value: el.value as Theme }));
  }
});

// 画面では、入力欄のほかは右クリックのメニューを出さない(裏側でも止めている)
document.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement;
  if (!target.closest("input, textarea")) e.preventDefault();
});
