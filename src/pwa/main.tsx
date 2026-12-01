// Entry of the phone web app (`vite build --mode pwa`). It must not import @tauri-apps/*
// (scripts/check-pwa.mjs fails the build if the output does).
import ReactDOM from "react-dom/client";
import "../styles.css";
import "./pwa.css";
import { TCON_BRAND } from "../theming/builtin";
import { computeTokens } from "../theming/tokens";
import App from "./App";
import { initHost } from "./host";

// Same look as the desktop's tCon Brand theme: tokens computed from its colors, no hard-coded values.
const vars = computeTokens(TCON_BRAND.colors ?? {}, "dark");
for (const [k, v] of Object.entries(vars)) document.documentElement.style.setProperty(k, v);

initHost();
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<App />);

if (import.meta.env.PROD && "serviceWorker" in navigator) {
  window.addEventListener("load", () => void navigator.serviceWorker.register("/sw.js").catch(() => undefined));
}
