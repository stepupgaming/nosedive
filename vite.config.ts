import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { defineConfig } from "vite";

// Tauri loads a static page, so every route falls back to index.html.
export default defineConfig({
  plugins: [
    sveltekit({
      adapter: adapter({
        pages: "dist",
        assets: "dist",
        fallback: "index.html",
      }),
    }),
  ],
  clearScreen: false,
  server: { watch: { ignored: ["**/src-tauri/**"] } },
});
