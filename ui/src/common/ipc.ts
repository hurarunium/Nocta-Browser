// 画面から裏側への依頼(行き)。app://ui/ipc/<命令>?<値> への fetch で送る。
// この入口は、画面用のブラウザの通信の文脈にだけあり、ページからは届かない。

import type { AppState } from "./types";

/** 裏側に依頼を送る。値は文字か数(数は文字にして送る) */
export async function send(command: string, params: Record<string, string | number> = {}): Promise<Response> {
  const query = new URLSearchParams(Object.entries(params).map(([k, v]) => [k, String(v)])).toString();
  const res = await fetch(`app://ui/ipc/${command}${query ? `?${query}` : ""}`);
  if (!res.ok) {
    throw new Error(`${command}: ${res.status} ${await res.text()}`);
  }
  return res;
}

/** 裏側から状態を受け取る。読み込みより前に送られた状態を取りこぼさないよう、はじめに一度取り直す */
export function onState(handler: (state: AppState) => void): void {
  window.__noctaState = handler;
  send("state")
    .then((res) => res.json())
    .then((state: AppState) => handler(state))
    .catch((e) => console.error(e));
}

/** 送った依頼の失敗を、記録だけする(画面は止めない) */
export function report(promise: Promise<unknown>): void {
  promise.catch((e) => console.error(e));
}
