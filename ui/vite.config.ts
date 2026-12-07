import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

export default defineConfig({
  // app://ui/ から読み込むので、パスは相対にする
  base: "./",
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      // 上の帯・左の帯・画面・メニュー(それぞれ別の画面用のブラウザ)。完成図(mockup.html)は本物のビルドに入れない
      input: {
        top: fileURLToPath(new URL("./top.html", import.meta.url)),
        side: fileURLToPath(new URL("./side.html", import.meta.url)),
        screen: fileURLToPath(new URL("./screen.html", import.meta.url)),
        menu: fileURLToPath(new URL("./menu.html", import.meta.url)),
      },
    },
  },
});
