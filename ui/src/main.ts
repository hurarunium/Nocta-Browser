// 画面用のブラウザで動くスクリプト。
// 行き: 画面 → 裏側は、app://ui/ipc/... への fetch で送る(画面用のブラウザだけが、この入口を持つ)
// 帰り: 裏側 → 画面は、裏側が window.__browserEvent(...) を呼ぶ

/** 裏側から届く、ページの状態 */
interface PageState {
  title: string;
  url: string;
}

declare global {
  interface Window {
    __browserEvent?: (state: PageState) => void;
  }
}

const titleEl = document.getElementById("title")!;
const urlEl = document.getElementById("url")!;
const statusEl = document.getElementById("status")!;

/** ページの状態を画面に出す */
function showState(state: PageState): void {
  titleEl.textContent = state.title || "-";
  urlEl.textContent = state.url || "-";
}

/** 裏側に依頼を送る */
async function send(path: string, params: Record<string, string> = {}): Promise<Response> {
  const query = new URLSearchParams(params).toString();
  const res = await fetch(`app://ui/ipc/${path}${query ? `?${query}` : ""}`);
  if (!res.ok) {
    throw new Error(`${path}: ${res.status}`);
  }
  return res;
}

window.__browserEvent = showState;

for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-url]")) {
  button.addEventListener("click", async () => {
    statusEl.textContent = "";
    try {
      await send("navigate", { url: button.dataset.url! });
    } catch (e) {
      statusEl.textContent = String(e);
    }
  });
}

// 画面の読み込みより前に届いた状態を、取り直す
send("state")
  .then((res) => res.json())
  .then((state: PageState) => showState(state))
  .catch((e) => {
    statusEl.textContent = String(e);
  });

export {};
