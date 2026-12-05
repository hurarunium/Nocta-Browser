// マウスのジェスチャー: 右ボタンを押したまま、なぞった向きの並び(例: "DR" = 下→右)を読み取る。
// 完成図では、ページの場所(仮の絵)の上で動く。本物では、ページ用のブラウザの上の動きを
// 裏側(Rust)で受け取る仕組みが要る(CEFでできるかは、別の試作で確かめる)。

/** 1つの向きと数えるのに要る、なぞる長さ(px) */
const STEP = 28;
/** これより短い動きは、ジェスチャーではなく普通の右クリックとみなす */
const MIN_MOVE = 10;

interface Point {
  x: number;
  y: number;
}

const ARROWS: Record<string, string> = { U: "↑", D: "↓", L: "←", R: "→" };

/** "DR" → "↓→" */
export function arrowsOf(dirs: string): string {
  return [...dirs].map((d) => ARROWS[d] ?? d).join("");
}

/** なぞった点の列から、向きの並びを読み取る。同じ向きが続くときは1つにまとめる */
function recognize(points: Point[]): string {
  let dirs = "";
  let anchor = points[0];
  for (const p of points) {
    const dx = p.x - anchor.x;
    const dy = p.y - anchor.y;
    if (Math.abs(dx) < STEP && Math.abs(dy) < STEP) continue;
    const dir = Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "R" : "L") : dy > 0 ? "D" : "U";
    if (!dirs.endsWith(dir)) dirs += dir;
    anchor = p;
  }
  return dirs;
}

export interface GestureHandlers {
  /** なぞっている途中(向きの並びが変わるたび) */
  onTrack: (dirs: string) => void;
  /** 右ボタンを離したとき。dirs が空なら、ジェスチャーにならなかった */
  onEnd: (dirs: string) => void;
}

export function attachGestures(area: HTMLElement, trail: SVGPolylineElement, handlers: GestureHandlers): void {
  let points: Point[] | null = null;
  let lastDirs = "";

  const pointOf = (e: MouseEvent): Point => {
    const rect = area.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  };

  area.addEventListener("mousedown", (e) => {
    if (e.button !== 2) return;
    // 開発者ツールの上ではなぞらない(ページの上だけ)
    if ((e.target as Element).closest(".devtools")) return;
    points = [pointOf(e)];
    lastDirs = "";
  });

  window.addEventListener("mousemove", (e) => {
    if (!points) return;
    points.push(pointOf(e));
    const first = points[0];
    const last = points[points.length - 1];
    if (Math.hypot(last.x - first.x, last.y - first.y) < MIN_MOVE && points.length < 4) return;
    trail.setAttribute("points", points.map((p) => `${p.x},${p.y}`).join(" "));
    const dirs = recognize(points);
    if (dirs !== lastDirs) {
      lastDirs = dirs;
      handlers.onTrack(dirs);
    }
  });

  window.addEventListener("mouseup", (e) => {
    if (e.button !== 2 || !points) return;
    const dirs = recognize(points);
    points = null;
    trail.setAttribute("points", "");
    handlers.onEnd(dirs);
  });

  // 完成図では、ページの上の右クリックのメニューを出さない(ジェスチャーと取り合うため)
  area.addEventListener("contextmenu", (e) => e.preventDefault());
}
