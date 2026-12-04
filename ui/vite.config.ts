import { defineConfig } from "vite";

export default defineConfig({
  // app://ui/ から読み込むので、パスは相対にする
  base: "./",
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
});
