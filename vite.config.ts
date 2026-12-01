import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { fileIcons } from "./vite-plugin-file-icons";
// @ts-expect-error type error without @types/node package
import process from "node:process";
// @ts-expect-error type error without @types/node package
import { readFileSync, writeFileSync } from "node:fs";
import type { Plugin } from "vite";
const host = process.env.TAURI_DEV_HOST;

// The phone web app (`vite build --mode pwa`, `vite --mode pwa`): its own root (pwa/), output in
// dist-pwa/, no Tauri plugins. In dev, /api is proxied to a local tcon-host (start it with
// `--allow-origin http://localhost:5173`). scripts/check-pwa.mjs checks the output.
const appVersion = (): string => JSON.parse(readFileSync("package.json", "utf8")).version;

// Stamps the app version into the phone app: `__TCON_VERSION__` in the code, a <meta> in index.html,
// the cache name in sw.js and dist-pwa/version.json (which tcon-host reports as `webVersion`, so
// installed copies know when the host serves something newer). scripts/check-pwa.mjs verifies it.
const stampVersion = (version: string): Plugin => {
  let outDir = "";
  return {
    name: "tcon-stamp-version",
    configResolved: (c) => {
      outDir = c.build.outDir.startsWith("/") ? c.build.outDir : `${c.root}/${c.build.outDir}`;
    },
    transformIndexHtml: () => [{ tag: "meta", attrs: { name: "tcon-version", content: version }, injectTo: "head" }],
    closeBundle() {
      const sw = `${outDir}/sw.js`;
      writeFileSync(sw, readFileSync(sw, "utf8").replaceAll("__TCON_VERSION__", version));
      writeFileSync(`${outDir}/version.json`, JSON.stringify({ version }) + "\n");
    },
  };
};

const pwaConfig = (build: boolean) => ({
  root: "pwa",
  define: { __TCON_VERSION__: JSON.stringify(build ? appVersion() : "dev") },
  plugins: [react(), ...(build ? [stampVersion(appVersion())] : [])],
  build: { outDir: "../dist-pwa", emptyOutDir: true },
  server: { port: 5173, proxy: { "/api": { target: process.env.TCON_HOST_URL ?? "http://127.0.0.1:8787", ws: true } } },
});

// https://vite.dev/config/
export default defineConfig(({ mode, command }) =>
  mode === "pwa"
    ? pwaConfig(command === "build")
    : {
        plugins: [react(), fileIcons()],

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
      },
);
