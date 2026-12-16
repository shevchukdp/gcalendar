import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Multi-window Tauri surfaces (spec §5.3): main, tray popover, quick-add.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: {
    outDir: "dist",
    rollupOptions: {
      input: {
        main: "index.html",
        popover: "popover.html",
        quickadd: "quickadd.html",
      },
    },
  },
});
