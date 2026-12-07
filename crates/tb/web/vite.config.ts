import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5188,
    host: "127.0.0.1",
    fs: { allow: [".", "../../../design"] },
    proxy: { "/api": { target: "http://127.0.0.1:7777", ws: true } },
  },
  build: { outDir: "dist", emptyOutDir: true },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./src/test-setup.ts"],
    pool: "forks",
    maxWorkers: 1,
  },
});
