import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { fileIcons } from "./vite-plugin-file-icons";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
// `vite build --mode pwa` builds the phone app (pwa/index.html + src/pwa) into dist/pwa/, which the
// desktop build embeds so the host serves it at /pwa/. It must not contain any Tauri code.
const pwaBuild = (mode: string) =>
  mode === "pwa"
    ? { root: "pwa", base: "/pwa/", publicDir: "public", build: { outDir: "../dist/pwa", emptyOutDir: true, target: "es2022" } }
    : {};

export default defineConfig(({ mode }) => ({
  ...pwaBuild(mode),
  plugins: [react(), ...(mode === "pwa" ? [] : [fileIcons()])],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
