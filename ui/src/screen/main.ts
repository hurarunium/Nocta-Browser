// 画面(ページの場所に、ページの代わりに出す画面用のブラウザ)のスクリプト。
// 裏側がページを隠して、この画面を見せる。出すものは3つ:
// - 設定(いまのタブが settings のとき)。完成図の設定を移したもの
// - ホーム(いまのタブが home のとき。新しいタブはホームで開く)。描き方は home.ts
// - ワークスペースの画面(screen が workspaces のとき)。完成図のモーダルを、ページの場所いっぱいに描く。
//   選ぶ(押す・数字のキー)に加え、作る・名前と色を変える・消すも、ここに置く(12/09、ふらるの決定)

import "../common/base.css";
import "./screen.css";
import { icon } from "../common/icons";
import { onState, report, send } from "../common/ipc";
import { esc, installFaviconFallback } from "../common/site";
import { applyTheme } from "../common/theme";
import type { AppState, GestureAction, HomeInfo, WorkspaceState } from "../common/types";
import { applyHomePicture, loadHomeInfo, renderHome, updateHomeClock } from "./home";

const screenEl = document.getElementById("screen")!;

let state: AppState | null = null;

// ---- 設定 ----
// 完成図の設定を移したもの(P-18)。値は裏側の settings.rs が持ち、変えたら settings?key=&value= で送る

/** ジェスチャーに選べること(裏側の settings.rs の ACTIONS と同じ並び) */
const ACTION_LABELS: [GestureAction, string][] = [
  ["closeTab", "タブを閉じる"],
  ["back", "戻る"],
  ["forward", "進む"],
  ["newTab", "新しいタブ"],
  ["reload", "再読み込み"],
  ["home", "ホームを開く"],
  ["nextWorkspace", "次のワークスペース"],
  ["none", "何もしない"],
];

/** なぞる向きの並び(裏側の settings.rs の GESTURES と同じ) */
const GESTURE_ORDER = ["DR", "L", "R", "D", "UD"];

const ARROWS: Record<string, string> = { U: "↑", D: "↓", L: "←", R: "→" };

/** 設定画面で、絵の写しに失敗したときの知らせ(次に描くときに出す) */
let pictureError = "";

function radio(name: string, current: string, options: [string, string][]): string {
  return `<div class="choices">${options
    .map(
      ([value, label]) => `<label class="choice">
        <input type="radio" name="${name}" value="${value}" data-setting="${name}" ${current === value ? "checked" : ""} />
        <span>${label}</span></label>`,
    )
    .join("")}</div>`;
}

/** パスワードを保存したサイトの一覧と、消すボタン */
function renderLogins(s: AppState): string {
  if (!s.logins.length) return `<p class="note">保存したパスワードはありません。</p>`;
  const rows = s.logins
    .map(
      (l) => `<div class="login-row">
        <span class="login-site">${esc(l.origin.replace(/^https:\/\//, ""))}</span>
        <span class="login-user">${l.never ? "保存しない" : esc(l.username || "(ユーザー名なし)")}</span>
        <button type="button" class="link-button" data-action="delete-login" data-origin="${esc(l.origin)}"
          data-user="${esc(l.username)}" data-never="${l.never ? 1 : 0}">消す</button>
      </div>`,
    )
    .join("");
  return `<div class="logins">${rows}</div>`;
}

/** 「Nocta について」のライセンスの一覧。押すと新しいタブで開く(裏側の about.rs) */
function renderLicenses(s: AppState): string {
  const rows: [string, string, boolean][] = [
    ["license", "Nocta のライセンス(MIT License)", s.about.license],
    ["third-party", "Nocta が使っているライブラリのライセンス", s.about.thirdParty],
    ["credits", "Chromium のライセンス", true],
  ];
  const links = rows
    .map(
      ([doc, label, ok]) => `<li><button type="button" class="license-link" data-action="open-license" data-doc="${doc}"
        ${ok ? "" : "disabled"}>${label}</button></li>`,
    )
    .join("");
  const missing = !s.about.license || !s.about.thirdParty;
  return `<ul class="licenses">${links}</ul>
    ${missing ? `<p class="note">ライセンスのファイルは、リリース版にだけ入っています。</p>` : ""}`;
}

function renderSettings(s: AppState): string {
  const set = s.settings;
  const hasPicture = homeInfo?.picture != null;
  // 並びは完成図と同じ(裏側の settings.rs の GESTURES)
  const gestures = GESTURE_ORDER.filter((dirs) => dirs in set.gestures)
    .map((dirs) => [dirs, set.gestures[dirs]] as const)
    .map(
      ([dirs, action]) => `<div class="gesture-row">
        <span class="gesture-arrows">${[...dirs].map((d) => ARROWS[d] ?? d).join("")}</span>
        <select data-gesture="${esc(dirs)}" aria-label="${esc(dirs)} のジェスチャー">${ACTION_LABELS.map(
          ([a, label]) => `<option value="${a}" ${a === action ? "selected" : ""}>${label}</option>`,
        ).join("")}</select>
      </div>`,
    )
    .join("");
  const gestureNote =
    s.os === "mac"
      ? "⌃(control)を押しながら、ページの上をなぞります(トラックパッドでもマウスでも同じです)。"
      : "右ボタンを押したまま、ページの上をなぞります。";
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
      <div class="setting"><p>ホームの背景</p>${radio("home_background", set.home_background, [
        ["scene", "時間で変わる情景"],
        ["picture", "自分の絵"],
      ])}
        <label class="picture-pick">
          <input type="file" accept="image/png,image/jpeg,image/webp" data-home-picture />
          <span>${hasPicture ? "絵を選び直す" : "絵を選ぶ"}</span>
        </label>
        ${hasPicture ? `<button type="button" class="link-button" data-action="clear-home-picture">絵を外す</button>` : ""}
        ${pictureError ? `<p class="note error">${esc(pictureError)}</p>` : ""}
      </div>
    </section>
    <section>
      <h2>タブ</h2>
      <div class="setting"><p>タブを閉じたあとに移る先</p>${radio("after_close", set.after_close, [
        ["recent", "直前に見ていたタブ"],
        ["left", "上のタブ"],
        ["right", "下のタブ"],
      ])}</div>
      <div class="setting"><p>新しいタブで開くもの</p>${radio("new_tab", set.new_tab, [
        ["home", "ホーム"],
        ["blank", "空白のページ"],
      ])}</div>
      <div class="setting"><p>起動したとき</p>${radio("startup", set.startup, [
        ["restore", "前回のタブを開く"],
        ["home", "ホームを開く(前回のタブも残します)"],
      ])}</div>
      <div class="setting"><p>見ていない裏のタブを眠らせる</p>${radio("sleep_tabs", set.sleep_tabs, [
        ["30", "30分後"],
        ["60", "1時間後"],
        ["never", "眠らせない"],
      ])}</div>
      <p class="note">眠らせたタブは、選んだときに読み込み直します(戻る・進むの履歴は消えます)。</p>
    </section>
    <section>
      <h2>ジェスチャー</h2>
      <p class="note">${gestureNote}</p>
      <div class="gestures">${gestures}</div>
    </section>
    <section>
      <h2>広告と追跡</h2>
      <div class="setting"><p>広告と追跡を止める</p>${radio("blocking", set.blocking, [
        ["on", "止める"],
        ["off", "止めない"],
      ])}</div>
      <div class="setting"><p>日本向けの広告の規則(AdGuard Japanese)</p>${radio("blocking_japan", set.blocking_japan, [
        ["on", "使う"],
        ["off", "使わない"],
      ])}</div>
      <p class="note">変えたものは、次に読み込むページから効きます。</p>
    </section>
    <section>
      <h2>パスワード</h2>
      <p class="note">パスワードは、OSの鍵の保管場所(${s.os === "mac" ? "キーチェーン" : "資格情報マネージャー"})に置いています。ここには出しません。</p>
      ${renderLogins(s)}
    </section>
    <section>
      <h2>ページからの許可</h2>
      <div class="setting"><p>カメラ・マイク・通知・位置情報</p>${radio("permissions", set.permissions, [
        ["ask", "毎回たずねる"],
        ["deny", "すべて断る"],
      ])}</div>
    </section>
    <section class="info">
      <h2>Nocta について</h2>
      <dl>
        <dt>版</dt><dd>Nocta ${esc(s.version.app)} · CEF ${esc(s.version.cef)}</dd>
        <dt>検索</dt><dd>Google</dd>
      </dl>
      ${renderLicenses(s)}
    </section>
  </div>`;
}

// ---- ワークスペースの画面 ----

/** 名前と色を変えているワークスペース */
let editingId: number | null = null;
/** 消すボタンを一度押したワークスペース(もう一度押すと消す) */
let confirmDeleteId: number | null = null;
/** 「新しいワークスペース」を押したときにあった番号(増えたものを、そのまま編集にするため) */
let knownIds: Set<number> | null = null;

function renderEditor(w: WorkspaceState, s: AppState): string {
  const swatches = s.workspaceColors
    .map(
      (c) => `<button type="button" class="swatch ${c === w.color ? "on" : ""}" style="--ws:${esc(c)}"
        data-action="color" data-id="${w.id}" data-color="${esc(c)}" aria-label="色 ${esc(c)}" aria-pressed="${c === w.color}"></button>`,
    )
    .join("");
  const canDelete = s.workspaces.length > 1;
  const confirming = confirmDeleteId === w.id;
  const deleteLabel = confirming ? `もう一度押すと消します(${w.tabCount} タブも閉じます)` : "このワークスペースを消す";
  return `<div class="ws-editor" style="--ws:${esc(w.color)}" data-id="${w.id}">
    <label class="ws-name-field">名前
      <input class="ws-name" data-id="${w.id}" value="${esc(w.name)}" maxlength="40" spellcheck="false" /></label>
    <div class="ws-colors" role="group" aria-label="色">${swatches}</div>
    <div class="ws-editor-actions">
      <button type="button" class="pop-btn danger ${confirming ? "confirm" : ""}" data-action="delete" data-id="${w.id}"
        ${canDelete ? "" : "disabled title=\"ワークスペースが1つだけのときは消せません\""}>${deleteLabel}</button>
      <button type="button" class="pop-btn primary" data-action="done">完了</button>
    </div>
  </div>`;
}

function renderWorkspaces(s: AppState): string {
  const rows = s.workspaces
    .map((w, i) => {
      if (w.id === editingId) return renderEditor(w, s);
      const titles = w.tabTitles.map(esc).join(" ・ ");
      const more = w.tabCount > w.tabTitles.length ? ` ほか${w.tabCount - w.tabTitles.length}` : "";
      const active = w.id === s.activeWorkspaceId;
      return `<div class="ws-line">
        <button type="button" class="ws-row ${active ? "active" : ""}" style="--ws:${esc(w.color)}"
          data-action="switch" data-id="${w.id}">
          <span class="ws-dot"></span>
          <span class="ws-row-main">
            <span class="ws-row-name">${esc(w.name)}<span class="ws-row-count">${w.tabCount} タブ</span></span>
            <span class="ws-row-tabs">${titles || "タブなし"}${more}</span>
          </span>
          ${i < 9 ? `<kbd>${i + 1}</kbd>` : ""}
        </button>
        <button type="button" class="ws-edit" data-action="edit" data-id="${w.id}" title="名前と色を変える"
          aria-label="${esc(w.name)} の名前と色を変える">${icon("edit")}</button>
      </div>`;
    })
    .join("");
  return `<div class="ws-screen">
    <div class="ws-panel" role="dialog" aria-label="ワークスペース">
      <h2>ワークスペース</h2>
      <div class="ws-rows">${rows}</div>
      <button type="button" class="ws-new" data-action="new">${icon("plus")}新しいワークスペース</button>
      <p class="ws-hint">数字のキーで選ぶ · Esc で閉じる</p>
    </div>
  </div>`;
}

// ---- ホーム ----

/** ホームの世界観の中身(ホームを出すたびに読み直す) */
let homeInfo: HomeInfo | null = null;
/** いまホームを出しているか(出し始めたときに、中身を読み直すため) */
let homeShown = false;

/** ホームの中身を読み直し、描き直す(ホーム・設定を出したとき、絵を変えたとき) */
function reloadHomeInfo(): void {
  loadHomeInfo()
    .then((info) => {
      homeInfo = info;
      applyHomePicture(info);
      render();
    })
    .catch((e) => console.error(e));
}

/** 出しているもの(ホーム・設定・ほか)。ホームか設定を出し始めたときに、中身を読み直す */
let shownKind = "";

function showKind(kind: string): void {
  if (kind === shownKind) return;
  shownKind = kind;
  homeShown = kind === "home";
  if (kind === "home" || kind === "settings") reloadHomeInfo();
}

// 時計を進める(ホームを出している間だけ。描き直さずに書き換える)
window.setInterval(() => {
  if (homeShown) updateHomeClock(screenEl, homeInfo);
}, 10_000);

// ---- 描く ----

/** いま描いているもの(変わったときだけ描き直す。ラジオボタンの焦点を保つため) */
let renderedKey = "";

function render(): void {
  const s = state;
  if (!s) return;
  applyTheme(s.theme);

  const tab = s.tabs.find((t) => t.id === s.activeTabId);
  let key = "";
  let html = "";
  if (s.screen === "workspaces") {
    if (editingId !== null && !s.workspaces.some((w) => w.id === editingId)) editingId = null;
    key = `workspaces:${JSON.stringify(s.workspaces)}:${s.activeWorkspaceId}:${editingId}:${confirmDeleteId}`;
    html = renderWorkspaces(s);
  } else if (tab?.view === "settings") {
    key = `settings:${s.theme}:${JSON.stringify(s.settings)}:${JSON.stringify(s.logins)}:${s.os}:${homeInfo?.picture}:${pictureError}:${JSON.stringify(s.about)}`;
    html = renderSettings(s);
  } else if (tab?.view === "home") {
    // 世界観の中身・ワークスペース・よく見るページが変わったら描き直す(時計は updateHomeClock で進める)
    key = `home:${JSON.stringify([s.workspaces, s.activeWorkspaceId, s.bookmarks.slice(0, 6), homeInfo])}`;
    html = renderHome(s, homeInfo);
  }
  showKind(key.split(":")[0]);
  if (key === renderedKey) return;
  renderedKey = key;
  // 入力欄(ワークスペースの名前・ホームの検索)に打っている途中なら、打った文字と選択を、描き直したあとに戻す
  const typing = document.activeElement;
  const kept =
    typing instanceof HTMLInputElement && (typing.classList.contains("ws-name") || typing.dataset.keep)
      ? {
          id: typing.dataset.id ?? typing.dataset.keep,
          value: typing.value,
          start: typing.selectionStart,
          end: typing.selectionEnd,
        }
      : null;
  screenEl.innerHTML = html;
  if (kept) {
    const again = screenEl.querySelector<HTMLInputElement>(
      `input[data-keep="${CSS.escape(kept.id ?? "")}"], input.ws-name[data-id="${CSS.escape(kept.id ?? "")}"]`,
    );
    if (again) {
      again.value = kept.value;
      again.focus();
      again.setSelectionRange(kept.start, kept.end);
      return;
    }
  }
  // 編集を始めたら、名前の入力欄へ
  const input = screenEl.querySelector<HTMLInputElement>(".ws-name");
  if (input) {
    input.focus();
    input.select();
  }
}

onState((next) => {
  // 新しく作ったワークスペースは、そのまま名前と色の編集にする
  if (knownIds) {
    const created = next.workspaces.find((w) => !knownIds!.has(w.id));
    if (created) {
      editingId = created.id;
      knownIds = null;
    }
  }
  if (next.screen !== "workspaces") {
    editingId = null;
    confirmDeleteId = null;
  }
  state = next;
  render();
});

// ---- 入力を受ける ----

/** 名前の入力欄の値を送る(変わっていれば) */
function commitName(input: HTMLInputElement): void {
  const id = Number(input.dataset.id);
  const name = input.value.trim();
  const current = state?.workspaces.find((w) => w.id === id)?.name;
  if (name && name !== current) report(send("workspace/rename", { id, name }));
}

function stopEditing(): void {
  const input = screenEl.querySelector<HTMLInputElement>(".ws-name");
  if (input) {
    commitName(input);
    input.blur();
  }
  editingId = null;
  confirmDeleteId = null;
  render();
}

document.addEventListener("click", (e) => {
  const el = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-action]");
  if (!el || el.disabled) return;
  const id = Number(el.dataset.id);
  switch (el.dataset.action) {
    case "switch":
      report(send("workspace/switch", { id }));
      break;
    case "open":
      // ホームのよく見るページ: いまのタブで開く
      report(send("navigate", { input: el.dataset.url! }));
      break;
    case "edit":
      editingId = id;
      confirmDeleteId = null;
      render();
      break;
    case "done":
      stopEditing();
      break;
    case "color":
      report(send("workspace/color", { id, color: el.dataset.color! }));
      break;
    case "delete":
      if (confirmDeleteId === id) {
        confirmDeleteId = null;
        editingId = null;
        report(send("workspace/delete", { id }));
      } else {
        confirmDeleteId = id;
        render();
      }
      break;
    case "new":
      knownIds = new Set(state?.workspaces.map((w) => w.id) ?? []);
      report(send("workspace/new"));
      break;
    case "delete-login":
      report(
        send("password/delete", {
          origin: el.dataset.origin!,
          user: el.dataset.user ?? "",
          never: el.dataset.never === "1" ? 1 : 0,
        }),
      );
      break;
    case "open-license":
      report(send("about/open", { doc: el.dataset.doc! }));
      break;
    case "clear-home-picture":
      pictureError = "";
      send("home/picture/clear")
        .then(() => send("settings", { key: "home_background", value: "scene" }))
        .catch((e) => console.error(e))
        .finally(reloadHomeInfo);
      break;
  }
});

// 編集欄のボタン(色・消す・完了)を押しても、名前の入力欄から焦点を外さない。
// 外すと名前が送られて描き直しが入り、押したボタンが差し替わって、クリックが届かなくなるため
document.addEventListener("mousedown", (e) => {
  if ((e.target as HTMLElement).closest(".ws-editor button")) e.preventDefault();
});

// 名前の入力: Enter で決める・Esc で戻す・焦点が外れたら決める
document.addEventListener("keydown", (e) => {
  const target = e.target as HTMLElement;
  if (target.classList.contains("ws-name")) {
    if (e.key === "Enter") {
      e.preventDefault();
      stopEditing();
    } else if (e.key === "Escape") {
      e.preventDefault();
      (target as HTMLInputElement).value = state?.workspaces.find((w) => w.id === editingId)?.name ?? "";
      stopEditing();
    }
    return;
  }
  if (state?.screen !== "workspaces") return;
  if (e.key === "Escape") {
    e.preventDefault();
    if (editingId !== null) stopEditing();
    else report(send("screen", { name: "none" }));
  } else if (/^[1-9]$/.test(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) {
    const w = state.workspaces[Number(e.key) - 1];
    if (w) {
      e.preventDefault();
      report(send("workspace/switch", { id: w.id }));
    }
  }
});

document.addEventListener("focusout", (e) => {
  const target = e.target as HTMLElement;
  if (target instanceof HTMLInputElement && target.classList.contains("ws-name")) {
    commitName(target);
  }
});

// ホームの検索欄: URL欄と同じく、URLなら開き、言葉なら検索する
document.addEventListener("submit", (e) => {
  const form = e.target as HTMLFormElement;
  if (!form.classList.contains("home-search")) return;
  e.preventDefault();
  const input = (form.elements.namedItem("q") as HTMLInputElement).value.trim();
  if (input) report(send("navigate", { input }));
});

// よく見るページのファビコンが読めなかったら、頭文字に差し替える
installFaviconFallback(screenEl);

document.addEventListener("change", (e) => {
  const el = e.target as HTMLInputElement | HTMLSelectElement;
  if (el.dataset.setting) {
    report(send("settings", { key: el.dataset.setting, value: el.value }));
  } else if (el.dataset.gesture) {
    report(send("settings", { key: `gesture.${el.dataset.gesture}`, value: el.value }));
  } else if (el instanceof HTMLInputElement && "homePicture" in el.dataset) {
    const file = el.files?.[0];
    el.value = "";
    if (file) void uploadPicture(file);
  }
});

/** 選んだ絵を裏側へ送り、ホームの背景を「自分の絵」にする */
async function uploadPicture(file: File): Promise<void> {
  try {
    const res = await fetch("app://ui/ipc/home/picture", { method: "POST", body: await file.arrayBuffer() });
    if (!res.ok) throw new Error(await res.text());
    pictureError = "";
    await send("settings", { key: "home_background", value: "picture" });
  } catch (e) {
    pictureError = e instanceof Error && e.message ? e.message : "絵を写せませんでした";
  }
  reloadHomeInfo();
}

// 画面では、入力欄のほかは右クリックのメニューを出さない(裏側でも止めている)
document.addEventListener("contextmenu", (e) => {
  const target = e.target as HTMLElement;
  if (!target.closest("input, textarea")) e.preventDefault();
});
