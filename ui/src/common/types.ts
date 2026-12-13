// 裏側(Rust)から届く状態の形。裏側の app/src/shared/state.rs の state_json と合わせる。
// 状態の正本は裏側。画面(上の帯・左の帯・画面・メニュー)は、届いた状態から描き直し、操作は依頼として裏側へ送るだけ。

export type Theme = "system" | "dark" | "light";
export type Os = "windows" | "mac";

/** タブの中に出しているもの。settings・home は画面のブラウザに描き、ページ用のブラウザは隠す */
export type TabView = "web" | "settings" | "home";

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
  /** ページの倍率(百分率) */
  zoom: number;
  /** このページで止めた広告・追跡の数と、このサイトでは止めないか(URL欄の盾) */
  blocked: { ads: number; trackers: number; off: boolean };
}

/** 盾の部品の中身(いまのタブについて。部品を開いているときだけ届く) */
export interface ShieldState {
  /** ページのホスト名 */
  host: string;
  /** このサイトでは止めないか */
  off: boolean;
  ads: number;
  trackers: number;
  /** 止めた先のホスト名(はじめのいくつか) */
  hosts: string[];
  /** 規則を読み込み終えたか(終えるまでは何も止めない) */
  ready: boolean;
  /** 設定で、止めること全体を切っているか */
  disabled: boolean;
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

/**
 * メニューの窓に出している部品。tabMenu はタブの右クリックのメニュー(tabId のタブについて)、
 * bookmarks・history はブックマークと履歴の一覧
 */
export interface PopoverState {
  kind:
    | "menu"
    | "tabMenu"
    | "bookmarks"
    | "history"
    | "zoom"
    | "permission"
    | "downloads"
    | "update"
    | "shield"
    | "passwordSave"
    | "passwordPick";
  tabId: number;
}

/** ブックマーク1つ(並びは一覧の上から。番号は起動している間だけのもの) */
export interface Bookmark {
  id: number;
  url: string;
  title: string;
}

/** 履歴1件 */
export interface HistoryEntry {
  id: number;
  url: string;
  /** まだタイトルが届いていなければ空 */
  title: string;
  /** 見た時刻(1970年からのミリ秒) */
  time: number;
}

/** ホームの世界観の中身。プロフィールのフォルダの home/home.json から読む(完成図の HomePack と同じ形) */
export interface HomePack {
  /** 世界の名前 */
  name: string;
  /** 日付の横に出す小さな印(その世界の暦など) */
  era: string;
  /** 時計の下に、日替わりで出す一言 */
  words: string[];
}

/** app://ui/ipc/home の答え。picture は自分の絵の版(変わったら読み直すための数。無ければ null) */
export interface HomeInfo {
  pack: HomePack | null;
  picture: number | null;
}

/** ジェスチャーに選べること(裏側の settings.rs の ACTIONS) */
export type GestureAction = "closeTab" | "back" | "forward" | "newTab" | "reload" | "home" | "nextWorkspace" | "none";

/** 設定画面で選べること(裏側の settings.rs。キーは保存の表と同じ。配色は theme に別にある) */
export interface Settings {
  after_close: "recent" | "left" | "right";
  new_tab: "home" | "blank";
  /** 見ていない裏のタブを眠らせるまでの分 */
  sleep_tabs: "30" | "60" | "never";
  startup: "restore" | "home";
  permissions: "ask" | "deny";
  home_background: "scene" | "picture";
  /** 広告と追跡を止めるか */
  blocking: "on" | "off";
  /** 日本向けの広告の規則も使うか */
  blocking_japan: "on" | "off";
  /** なぞる向き(DR・L・R・D・UD) → すること */
  gestures: Record<string, GestureAction>;
}

/** ダウンロード1つ(新しいものが先頭。一覧は起動している間だけ) */
export interface DownloadState {
  id: number;
  /** 保存したファイルの名前 */
  name: string;
  received: number;
  /** 大きさ(分からなければ0以下) */
  total: number;
  status: "progress" | "done" | "canceled" | "failed";
}

/** 新しい版が出ているときの知らせ(crate は cef クレートの版、cef は CEF の版) */
export interface UpdateState {
  crate: string;
  cef: string;
}

/** パスワードを尋ねる部品の中身(保存するか・どのユーザー名を入れるか) */
export interface PasswordPrompt {
  kind: "save" | "pick";
  /** サイト(https://example.com の形) */
  origin: string;
  /** save なら保存するユーザー名1つ、pick なら選べるユーザー名 */
  usernames: string[];
}

/** パスワードを保存したサイト(設定画面の一覧。パスワードそのものは来ない) */
export interface SavedLogin {
  origin: string;
  /** never のときは空 */
  username: string;
  /** このサイトでは保存しない */
  never: boolean;
}

/** ページが求めた許可(尋ねる部品に出す中身) */
export interface PermissionRequest {
  /** 求めたサイト(https://example.com の形) */
  origin: string;
  /** 求めたもの(カメラ・通知など) */
  kinds: string[];
}

/** ページの場所いっぱいに出す、タブに属さない画面 */
export type ScreenName = "workspaces";

export interface AppState {
  os: Os;
  maximized: boolean;
  /** 全画面か(Mac では、上の帯の左の信号機の空きを消す) */
  fullscreen: boolean;
  theme: Theme;
  settings: Settings;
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
  /** ブックマーク(新しく入れたものが上) */
  bookmarks: Bookmark[];
  /** 履歴(新しい順)。履歴の一覧を開いているときだけ入る */
  history: HistoryEntry[];
  /** 許可を尋ねているときの中身(尋ねる部品を出しているときだけ) */
  permission: PermissionRequest | null;
  /** パスワードを尋ねる部品の中身(尋ねているときだけ) */
  password: PasswordPrompt | null;
  /** パスワードを保存したサイトの一覧 */
  logins: SavedLogin[];
  /** 盾の部品の中身(開いているときだけ) */
  shield: ShieldState | null;
  /** ダウンロード(新しいものが先頭) */
  downloads: DownloadState[];
  /** 新しい版の知らせ(無い・「あとで」を押したら null) */
  update: UpdateState | null;
  /** 左の帯の幅(CSSのpx) */
  sideWidth: number;
  version: { app: string; cef: string };
  /** 設定画面の「Nocta について」で開ける、ライセンスのファイル(リリース版にだけある) */
  about: AboutState;
}

/** 添えたライセンスのファイルがあるか(裏側の about.rs) */
export interface AboutState {
  /** Nocta 自身のライセンス(LICENSE.txt) */
  license: boolean;
  /** Rust の依存のライセンスの一覧(THIRD-PARTY-LICENSES.html) */
  thirdParty: boolean;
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
