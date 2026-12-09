// ホーム(設計書「ホーム」。P-16)。完成図(src/mockup/main.ts の renderHome)を、本物に移したもの。
// 時計・日付・暦の印・日替わりの一言・時間で変わる情景(または自分の絵)・検索・ワークスペースの一覧・よく見るページ。
// 世界観の中身(世界の名前・暦・一言・絵)は、裏側がプロフィールのフォルダの home/ から読む(app://ui/ipc/home)。
// home/ が無いときは、名前・暦・一言を出さず、時計と日付だけにする。
// 詩織の入口の枠は、Ver1.0.0 では置かない(企画書の対象外)。

import { send } from "../common/ipc";
import { esc, faviconImg } from "../common/site";
import type { AppState, HomeInfo, HomePack } from "../common/types";

type Phase = "dawn" | "day" | "dusk" | "night";

/** よく見るページに出す、ブックマークの数(完成図と同じ) */
const TILES = 6;

function phaseOf(hour: number): Phase {
  if (hour >= 5 && hour < 9) return "dawn";
  if (hour >= 9 && hour < 16) return "day";
  if (hour >= 16 && hour < 19) return "dusk";
  return "night";
}

/** 日替わりの一言。同じ日なら、何度開いても同じ言葉 */
function wordOfToday(pack: HomePack | null, now: Date): string {
  const words = pack?.words ?? [];
  if (words.length === 0) return "";
  const day = Math.floor(new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 86_400_000);
  return words[day % words.length];
}

function timeText(now: Date): string {
  return `${now.getHours()}:${String(now.getMinutes()).padStart(2, "0")}`;
}

function dateText(now: Date): string {
  return now.toLocaleDateString("ja-JP", { month: "long", day: "numeric", weekday: "long" });
}

/** 世界観の中身を、裏側から読み直す(ホームを出すたびに呼ぶ。home/ を置き換えたら、起動し直さなくても出る) */
export async function loadHomeInfo(): Promise<HomeInfo> {
  const res = await send("home");
  return (await res.json()) as HomeInfo;
}

/** ホームを描く。時計など時間で変わる所は、updateHomeClock で書き換える */
export function renderHome(s: AppState, info: HomeInfo | null): string {
  const now = new Date();
  const pack = info?.pack ?? null;
  // 自分の絵は、設定で「自分の絵」を選んでいて、絵があるときだけ出す
  const picture = info?.picture != null && s.settings.home_background === "picture";
  const era = pack?.era ? `<span class="home-era">${esc(pack.era)}</span>` : "";
  const cards = s.workspaces
    .map(
      (w) => `<button type="button" class="ws-card ${w.id === s.activeWorkspaceId ? "active" : ""}" style="--ws:${esc(w.color)}"
        data-action="switch" data-id="${w.id}">
        <span class="ws-card-name"><span class="ws-dot"></span>${esc(w.name)}</span>
        <span class="ws-card-count">${w.tabCount} タブ</span>
        <ul>${w.tabTitles.map((t) => `<li>${esc(t)}</li>`).join("")}</ul>
      </button>`,
    )
    .join("");
  const tiles = s.bookmarks
    .slice(0, TILES)
    .map(
      (b) => `<button type="button" class="tile" data-action="open" data-url="${esc(b.url)}" title="${esc(b.url)}">
        ${faviconImg(b.url)}<span>${esc(b.title || b.url)}</span></button>`,
    )
    .join("");
  const tilesBlock = tiles
    ? `<h2>よく見るページ</h2><div class="tiles">${tiles}</div>`
    : `<h2>よく見るページ</h2><p class="home-empty">ブックマークに入れたページが、ここに並びます。</p>`;
  return `<div class="home phase-${phaseOf(now.getHours())} ${picture ? "has-picture" : ""}">
    <div class="home-scene" aria-hidden="true"></div>
    <div class="home-inner">
      <p class="home-time">${timeText(now)}</p>
      <p class="home-date"><span class="home-date-text">${esc(dateText(now))}</span>${era}</p>
      <p class="home-words">${esc(wordOfToday(pack, now))}</p>
      <form class="home-search" autocomplete="off">
        <input name="q" placeholder="検索するか、URLを入力" spellcheck="false" aria-label="検索するか、URLを入力" data-keep="home-search" />
      </form>
      <h2>ワークスペース</h2>
      <div class="ws-cards">${cards}</div>
      ${tilesBlock}
    </div>
  </div>`;
}

/** 時計・日付・一言・情景の時間帯を、いまに合わせる(描き直さずに書き換える。検索欄の文字を消さないため) */
export function updateHomeClock(root: HTMLElement, info: HomeInfo | null): void {
  const home = root.querySelector<HTMLElement>(".home");
  if (!home) return;
  const now = new Date();
  const set = (selector: string, text: string) => {
    const el = home.querySelector(selector);
    if (el && el.textContent !== text) el.textContent = text;
  };
  set(".home-time", timeText(now));
  set(".home-date-text", dateText(now));
  set(".home-words", wordOfToday(info?.pack ?? null, now));
  const phase = phaseOf(now.getHours());
  if (!home.classList.contains(`phase-${phase}`)) {
    home.classList.remove("phase-dawn", "phase-day", "phase-dusk", "phase-night");
    home.classList.add(`phase-${phase}`);
  }
}

/** 自分の絵を、CSS の変数に入れる(版が変わったときだけ読み直す) */
export function applyHomePicture(info: HomeInfo | null): void {
  const root = document.documentElement.style;
  if (info?.picture != null) root.setProperty("--home-picture", `url("app://ui/home/picture?v=${info.picture}")`);
  else root.removeProperty("--home-picture");
}
