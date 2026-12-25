import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  test: { maxConcurrency: 10 },
  server: { port: 1420, strictPort: true },
  build: {
    target: "chrome120",
    // The security policy forbids data: URLs.
    assetsInlineLimit: 0,
    modulePreload: false,
  },
});
