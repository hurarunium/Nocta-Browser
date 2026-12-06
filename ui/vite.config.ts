import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

export default defineConfig({
  // app://ui/ から読み込むので、パスは相対にする
  base: "./",
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      // 殻(index.html)と浮き(overlay.html)。完成図(mockup.html)は本物のビルドに入れない
      input: {
        index: fileURLToPath(new URL("./index.html", import.meta.url)),
        overlay: fileURLToPath(new URL("./overlay.html", import.meta.url)),
      },
    },
  },
});
