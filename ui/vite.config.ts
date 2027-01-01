import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  // The computers of the workflow are slow. No test measures the speed.
  test: { maxConcurrency: 10, testTimeout: 60_000 },
  server: { port: 1420, strictPort: true },
  build: {
    // WebView2 updates itself. WebKit comes with the system: Safari 16.4 is the one of Ubuntu 22.04 and macOS 13.
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome120" : ["chrome120", "safari16.4"],
    // The security policy forbids data: URLs.
    assetsInlineLimit: 0,
    modulePreload: false,
  },
});
