import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;

// Tauri expects a fixed port and no HMR overlay noise.
export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "safari15",
    // A desktop app loads its bundle from disk, so one large core chunk costs nothing at runtime.
    chunkSizeWarningLimit: 800,
    minify: "esbuild",
    sourcemap: false,
  },
});
