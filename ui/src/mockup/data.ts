// 完成図で使う、型と仮のデータ。
// 本物の裏側ができたら、ここの仮のデータは、裏側から受け取る形に置き換える。
// 公開する可能性があるので、URLは example.com などの一般のものだけを使う。

export type PageKind = "home" | "settings" | "blank" | "web" | "search" | "login";

/** タブの中の1ページ(戻る・進むの1歩) */
export interface Page {
  kind: PageKind;
  url: string;
  title: string;
  /** 検索のページのときの、検索語 */
  query?: string;
}

export interface Tab {
  id: number;
  history: Page[];
  /** history の中の、いま表示している位置 */
  index: number;
}

export interface Workspace {
  id: string;
  name: string;
  color: string;
  tabs: Tab[];
  activeTabId: number | null;
  /** 画面分割で並べている2つのタブ(左, 右) */
  split: [number, number] | null;
  /** タブを選んだ順(新しいものが末尾)。「直前に見ていたタブ」へ移るのに使う */
  recent: number[];
}

export interface Bookmark {
  title: string;
  url: string;
}

export interface HistoryEntry {
  title: string;
  url: string;
  time: string;
}

export interface Download {
  id: number;
  name: string;
  size: string;
  /** 0〜1 */
  progress: number;
}

export type GestureAction =
  | "closeTab"
  | "back"
  | "forward"
  | "newTab"
  | "reload"
  | "home"
  | "nextWorkspace"
  | "none";

export const ACTION_LABELS: Record<GestureAction, string> = {
  closeTab: "タブを閉じる",
  back: "戻る",
  forward: "進む",
  newTab: "新しいタブ",
  reload: "再読み込み",
  home: "ホームを開く",
  nextWorkspace: "次のワークスペース",
  none: "何もしない",
};

/** 設定画面で選べること。どれも、もとからある動きの「どうするか」だけ */
export interface Settings {
  afterClose: "left" | "right" | "recent";
  newTab: "home" | "blank";
  startup: "restore" | "home";
  permissions: "ask" | "deny";
  /** 配色。system は OS の明るさの設定に合わせる */
  theme: "system" | "dark" | "light";
  /** ホームの背景。scene は時間で変わる情景、picture は自分で選んだ絵 */
  homeBackground: "scene" | "picture";
  /** なぞる向き(U・D・L・R の並び) → すること */
  gestures: Record<string, GestureAction>;
}

export const DEFAULT_SETTINGS: Settings = {
  afterClose: "recent",
  newTab: "home",
  startup: "restore",
  permissions: "ask",
  theme: "system",
  homeBackground: "scene",
  gestures: {
    DR: "closeTab",
    L: "back",
    R: "forward",
    D: "newTab",
    UD: "reload",
  },
};

/**
 * ホームの中身(世界観)。本物では、コードに入れず、プロフィールのフォルダの home/ に置いたファイルから読み込む
 * (自分の世界の設定をリポジトリに載せないため)。完成図では、仮の中身を使う。
 */
export interface HomePack {
  /** 世界の名前 */
  name: string;
  /** 日付の横に出す小さな印(その世界の暦など) */
  era: string;
  /** 時計の下に、日替わりで出す一言 */
  words: string[];
}

export const SAMPLE_HOME_PACK: HomePack = {
  name: "仮の世界",
  era: "仮の暦",
  words: [
    "仮の一言。ここに、自分で決めた言葉が入る。",
    "仮の一言 その2。日が変わると入れ替わる。",
    "仮の一言 その3。中身は home/ のファイルに書く。",
  ],
};

export const HOME_URL = "app://ui/home";
export const SETTINGS_URL = "app://ui/settings";

/** 完成図の中で開けるページ(仮) */
const KNOWN_PAGES: Record<string, { kind: PageKind; title: string }> = {
  "https://example.org/docs/cef": { kind: "web", title: "CEF の使い方 — ドキュメント" },
  "https://example.com/issues/12": { kind: "web", title: "Issue #12: 縦のタブの幅" },
  "https://example.net/guide": { kind: "web", title: "Vite ガイド" },
  "https://example.org/article/vertical-tabs": { kind: "web", title: "縦のタブは便利か — 記事" },
  "https://example.com/login": { kind: "login", title: "ログイン — example.com" },
  "https://example.net/gallery": { kind: "web", title: "参考の画像集" },
  "https://example.org/notes": { kind: "web", title: "世界観のメモ" },
  "https://example.com/": { kind: "web", title: "Example Domain" },
};

export function homePage(): Page {
  return { kind: "home", url: HOME_URL, title: "ホーム" };
}

export function settingsPage(): Page {
  return { kind: "settings", url: SETTINGS_URL, title: "設定" };
}

export function blankPage(): Page {
  return { kind: "blank", url: "about:blank", title: "新しいタブ" };
}

export function webPage(url: string): Page {
  const known = KNOWN_PAGES[url];
  if (known) return { kind: known.kind, url, title: known.title };
  return { kind: "web", url, title: hostOf(url) };
}

export function searchPage(query: string): Page {
  return {
    kind: "search",
    url: `https://www.google.com/search?q=${encodeURIComponent(query)}`,
    title: `${query} - Google 検索`,
    query,
  };
}

/** アドレスバーの入力を、開くページに変える(設計書「移動と検索」: URLの形なら開き、それ以外は検索) */
export function pageFromInput(input: string): Page | null {
  const text = input.trim();
  if (!text) return null;
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(text)) return webPage(text);
  if (/^[^\s/]+\.[a-z]{2,}(\/\S*)?$/i.test(text)) return webPage(`https://${text}`);
  return searchPage(text);
}

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** ページごとに止めた広告・追跡の数(仮) */
export function blockedCounts(page: Page): { ads: number; trackers: number } {
  if (page.kind === "search") return { ads: 2, trackers: 4 };
  if (page.kind !== "web" && page.kind !== "login") return { ads: 0, trackers: 0 };
  const table: Record<string, { ads: number; trackers: number }> = {
    "example.com": { ads: 12, trackers: 5 },
    "example.org": { ads: 3, trackers: 2 },
    "example.net": { ads: 0, trackers: 1 },
  };
  return table[hostOf(page.url)] ?? { ads: 4, trackers: 3 };
}

export const BLOCKED_HOSTS = [
  "ads.example.net",
  "track.example.com",
  "pixel.example.org",
  "metrics.example.net",
  "banner.example.com",
];

let nextId = 1;
export function newTabId(): number {
  return nextId++;
}

function tabOf(...pages: Page[]): Tab {
  return { id: newTabId(), history: pages, index: pages.length - 1 };
}

export function initialWorkspaces(): Workspace[] {
  const dev = [
    tabOf(homePage(), webPage("https://example.org/docs/cef")),
    tabOf(webPage("https://example.com/issues/12")),
    tabOf(webPage("https://example.net/guide")),
  ];
  const research = [
    tabOf(searchPage("ブラウザ 縦のタブ")),
    tabOf(webPage("https://example.org/article/vertical-tabs")),
    tabOf(webPage("https://example.com/login")),
  ];
  const create = [tabOf(webPage("https://example.net/gallery")), tabOf(webPage("https://example.org/notes"))];
  return [
    { id: "dev", name: "開発", color: "#5ed3a5", tabs: dev, activeTabId: dev[0].id, split: null, recent: [dev[0].id] },
    {
      id: "research",
      name: "調べもの",
      color: "#7aa2f7",
      tabs: research,
      activeTabId: research[0].id,
      split: null,
      recent: [research[0].id],
    },
    {
      id: "create",
      name: "創作",
      color: "#c49be8",
      tabs: create,
      activeTabId: create[0].id,
      split: null,
      recent: [create[0].id],
    },
  ];
}

export const INITIAL_BOOKMARKS: Bookmark[] = [
  { title: "CEF の使い方 — ドキュメント", url: "https://example.org/docs/cef" },
  { title: "Vite ガイド", url: "https://example.net/guide" },
  { title: "縦のタブは便利か — 記事", url: "https://example.org/article/vertical-tabs" },
  { title: "参考の画像集", url: "https://example.net/gallery" },
  { title: "世界観のメモ", url: "https://example.org/notes" },
  { title: "Example Domain", url: "https://example.com/" },
];

export const INITIAL_HISTORY: HistoryEntry[] = [
  { title: "Issue #12: 縦のタブの幅", url: "https://example.com/issues/12", time: "21:40" },
  { title: "Vite ガイド", url: "https://example.net/guide", time: "21:12" },
  { title: "ブラウザ 縦のタブ - Google 検索", url: "https://www.google.com/search?q=…", time: "20:58" },
  { title: "参考の画像集", url: "https://example.net/gallery", time: "昨日" },
];

export const INITIAL_DOWNLOADS: Download[] = [
  { id: 1, name: "cef_binary_158_windows64.tar.bz2", size: "412 MB", progress: 0.35 },
  { id: 2, name: "reference-sheet.pdf", size: "2.4 MB", progress: 1 },
  { id: 3, name: "palette.png", size: "180 KB", progress: 1 },
];

/** いまの版と、出ている新しい版(更新の知らせ。仮) */
export const VERSIONS = { app: "0.1.0", cef: "158.0.0", latestCef: "159.0.0" };
