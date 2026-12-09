// サイトの見せ方(左の帯・メニュー・画面で共通)。文字の逃がし方・ホスト名・ファビコン。

/** HTML に入れる文字を逃がす */
export function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** URL のホスト名(読めなければ空) */
export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

/** サイトの頭文字と色(ファビコンが無いとき・読めないときの代わり) */
export function letterIcon(url: string): string {
  const host = hostOf(url).replace(/^www\./, "");
  const hue = [...host].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const letter = host ? host.charAt(0).toUpperCase() : "·";
  return `<span class="fav" style="--hue:${hue}">${esc(letter)}</span>`;
}

/** サイトの直下の favicon.ico(http・https のときだけ。裏側の client.rs の favicon_of と同じ決め方) */
export function faviconUrlOf(url: string): string {
  try {
    const u = new URL(url);
    return u.protocol === "http:" || u.protocol === "https:" ? `${u.origin}/favicon.ico` : "";
  } catch {
    return "";
  }
}

/**
 * ファビコンの画像。読めなかったら頭文字に差し替える(installFaviconFallback を一度呼んでおく)。
 * favicon を省くと、サイトの直下の favicon.ico を使う
 */
export function faviconImg(url: string, favicon = faviconUrlOf(url)): string {
  if (!favicon) return letterIcon(url);
  return `<img class="fav fav-img" src="${esc(favicon)}" alt="" data-fallback="${esc(letterIcon(url))}" />`;
}

/** root の中のファビコンが読めなかったら、頭文字に差し替える */
export function installFaviconFallback(root: HTMLElement | Document): void {
  root.addEventListener(
    "error",
    (e) => {
      const img = e.target as HTMLElement;
      if (img instanceof HTMLImageElement && img.dataset.fallback) img.outerHTML = img.dataset.fallback;
    },
    true,
  );
}
