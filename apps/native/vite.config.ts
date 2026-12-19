import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// Tauri loads a static SPA: no server, so every route falls back to index.html.
const host = process.env.TAURI_DEV_HOST;

const PATH_SEPARATOR = /[/\\]/;

export default defineConfig({
  plugins: [
    tailwindcss(),
    sveltekit({
      compilerOptions: {
        runes: ({ filename }) =>
          filename.split(PATH_SEPARATOR).includes("node_modules")
            ? undefined
            : true,
      },
      adapter: adapter({
        pages: "dist",
        assets: "dist",
        fallback: "index.html",
      }),
    }),
  ],
  clearScreen: false,
  // Dev only: keep a single copy of three.js when @workspace/3d is used
  // (otherwise Vite pre-bundles one copy inside Threlte and serves another from source).
  optimizeDeps: {
    include: [
      "@workspace/3d > three",
      "@workspace/3d > three/examples/jsm/environments/RoomEnvironment.js",
    ],
  },
  server: {
    port: 3000,
    strictPort: true,
    host,
    hmr: host ? { protocol: "ws", host, port: 3001 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
    // Serve shared assets (e.g. packages/ui/src/assets) in dev.
    fs: { allow: ["../../packages"] },
  },
});
