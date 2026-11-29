import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./pwa.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

// App shell only: the worker never touches /ws or any data. Needs a secure context.
if ("serviceWorker" in navigator && globalThis.isSecureContext) {
  addEventListener("load", () => {
    navigator.serviceWorker.register("/pwa/sw.js", { scope: "/pwa/" }).catch(() => {});
  });
}
