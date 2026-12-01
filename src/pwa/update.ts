// The installed phone app follows the host: when the web app the host serves is newer than the
// one running here, the service worker is refreshed and the page reloads itself at a safe moment
// (otherwise a "New version — Reload" banner). /api/* is never cached, so the check always asks the host.
import { create } from "zustand";
import { invoke, listen } from "../transport";
import { updateStep, type HostInfo, type PageState } from "./updateLogic";

/** Stamped at build time (vite.config.ts); "dev" under `vite dev`. */
export const BUILT_VERSION: string = typeof __TCON_VERSION__ === "string" ? __TCON_VERSION__ : "dev";

const CHECK_EVERY = 5 * 60_000;

export const useUpdate = create<{ ready: boolean }>(() => ({ ready: false }));

export const hostInfo = () => invoke<HostInfo>("host_info");

function pageState(): PageState {
  const el = document.activeElement;
  const typing = !!el && (el.tagName === "TEXTAREA" || (el.tagName === "INPUT" && !(el as HTMLInputElement).readOnly));
  const dirty = Array.from(document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")).some(
    (f) => f.type !== "hidden" && f.type !== "password" && f.value !== f.defaultValue && f.value.trim() !== "",
  );
  return { dialogOpen: !!document.querySelector('[role="dialog"]'), typing, dirty };
}

export const reloadNow = () => window.location.reload();

let checking = false;
/** Ask the host which web version it serves; reload (or offer to) when it isn't ours. */
export async function checkForUpdate() {
  if (checking || document.hidden) return;
  checking = true;
  try {
    const info = await hostInfo();
    const step = updateStep(info, BUILT_VERSION, pageState());
    if (step === "none") return;
    // fetch the new service worker; its install caches the new shell
    const reg = await navigator.serviceWorker?.getRegistration();
    await reg?.update().catch(() => undefined);
    if (step === "reload") reloadNow();
    else useUpdate.setState({ ready: true });
  } catch {
    /* host unreachable: try again later */
  } finally {
    checking = false;
  }
}

let started = false;
export function startUpdateWatch() {
  if (started) return;
  started = true;
  void checkForUpdate();
  setInterval(() => void checkForUpdate(), CHECK_EVERY);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) void checkForUpdate();
  });
  // the host announces a finished update; it restarts a moment later, so look once it's back
  void listen("host.updated", () => setTimeout(() => void checkForUpdate(), 8000));
  // the stream was resynced (host restarted): the web app may have changed meanwhile
  void listen("resync", () => void checkForUpdate());
}
