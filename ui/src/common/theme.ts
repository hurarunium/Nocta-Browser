// 配色(P-06)。設定の配色を <html> の data-theme(dark / light)に映す。CSS はこの属性で変数を切り替える。
// 「システムに合わせる」は、OS の明るさの設定を読み、変わったら追いかける。

import type { Theme } from "./types";

const prefersLight = window.matchMedia("(prefers-color-scheme: light)");
let current: Theme = "system";

function apply(): void {
  const resolved = current === "system" ? (prefersLight.matches ? "light" : "dark") : current;
  document.documentElement.dataset.theme = resolved;
}

export function applyTheme(theme: Theme): void {
  current = theme;
  apply();
}

prefersLight.addEventListener("change", apply);
apply();
