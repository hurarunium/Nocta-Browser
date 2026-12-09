// 裏側(Rust)から届く状態の形。裏側の app/src/shared/state.rs の state_json と合わせる。
// 状態の正本は裏側。画面(上の帯・左の帯・画面・メニュー)は、届いた状態から描き直し、操作は依頼として裏側へ送るだけ。

export type Theme = "system" | "dark" | "light";
export type Os = "windows" | "mac";

/** タブの中に出しているもの。settings は画面のブラウザに描き、ページ用のブラウザは隠す */
export type TabView = "web" | "settings";

export interface TabState {
  id: number;
  url: string;
  title: string;
  /** ファビコンのURL(無ければ空) */
  favicon: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  view: TabView;
  /** ブラウザを閉じて、URL・タイトル・ファビコンだけを残しているか(眠らせたタブ) */
  asleep: boolean;
}

/** ワークスペース(一覧に出す分だけ。タブの中身は、いまのワークスペースの分だけ tabs に入る) */
export interface WorkspaceState {
  id: number;
  name: string;
  color: string;
  tabCount: number;
  /** はじめの3つのタブのタイトル */
  tabTitles: string[];
}

/** メニューの窓に出している部品。tabMenu はタブの右クリックのメニュー(tabId のタブについて) */
export interface PopoverState {
  kind: "menu" | "tabMenu";
  tabId: number;
}

/** ページの場所いっぱいに出す、タブに属さない画面 */
export type ScreenName = "workspaces";

export interface AppState {
  os: Os;
  maximized: boolean;
  /** 全画面か(Mac では、上の帯の左の信号機の空きを消す) */
  fullscreen: boolean;
  theme: Theme;
  activeTabId: number;
  /** いまのワークスペースのタブ(並び順) */
  tabs: TabState[];
  /** 画面分割で並べている2つのタブ(左, 右) */
  split: [number, number] | null;
  workspaces: WorkspaceState[];
  activeWorkspaceId: number;
  /** ワークスペースに選べる色 */
  workspaceColors: string[];
  screen: ScreenName | null;
  /** 閉じたタブを開き直せるか */
  canReopenTab: boolean;
  popover: PopoverState | null;
  /** 左の帯の幅(CSSのpx) */
  sideWidth: number;
  version: { app: string; cef: string };
}

/** 一度きりの知らせ(状態には残さないもの) */
export type AppEvent =
  /** ジェスチャーをしたときの、吹き出しの文字(例: 「← 戻る」) */
  | { kind: "gesture"; text: string }
  /** URL欄へ移る(新しいタブ・Ctrl+L) */
  | { kind: "focusAddress" };

declare global {
  interface Window {
    /** 裏側が、状態が変わるたびに呼ぶ(帰り) */
    __noctaState?: (state: AppState) => void;
    /** 裏側が、一度きりの知らせを送るときに呼ぶ(上の帯だけ) */
    __noctaEvent?: (event: AppEvent) => void;
  }
}
