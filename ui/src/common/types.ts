// 裏側(Rust)から届く状態の形。裏側の app/src/shared/state.rs の state_json と合わせる。
// 状態の正本は裏側。画面(殻・浮き)は、届いた状態から描き直し、操作は依頼として裏側へ送るだけ。

export type Theme = "system" | "dark" | "light";
export type Os = "windows" | "mac";

/** タブの中に出しているもの。settings は殻の中に描き、ページ用のブラウザは隠す */
export type TabView = "web" | "settings";

export interface TabState {
  id: number;
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  view: TabView;
}

/** 浮きに出している部品 */
export interface PopoverState {
  kind: "menu";
}

export interface AppState {
  os: Os;
  maximized: boolean;
  theme: Theme;
  activeTabId: number;
  tabs: TabState[];
  popover: PopoverState | null;
  version: { app: string; cef: string };
}

/** 一度きりの知らせ(状態には残さないもの) */
export interface AppEvent {
  /** ジェスチャーをしたときの、吹き出しの文字(例: 「← 戻る」) */
  kind: "gesture";
  text: string;
}

declare global {
  interface Window {
    /** 裏側が、状態が変わるたびに呼ぶ(帰り) */
    __noctaState?: (state: AppState) => void;
    /** 裏側が、一度きりの知らせを送るときに呼ぶ(殻だけ) */
    __noctaEvent?: (event: AppEvent) => void;
  }
}
