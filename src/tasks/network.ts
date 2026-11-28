// Is the network (the Claude API) reachable? Task agents die when the connection drops, so the
// runner asks before it counts an exit as a failure, and continues the agents when it's back.
// `navigator.onLine` only says whether there is a network interface, so every "offline" is
// confirmed with a TCP probe from Rust (`net_check`).
import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";
import { hasBackend } from "./api";

interface NetState {
  online: boolean;
}

export const useNetwork = create<NetState>(() => ({ online: true }));

export const isOnline = () => useNetwork.getState().online;

const listeners = new Set<() => void>();
/** Call `fn` every time the connection comes back. Returns an unsubscribe function. */
export const onBackOnline = (fn: () => void) => {
  listeners.add(fn);
  return () => void listeners.delete(fn);
};

/** Probe now and update the state. Resolves to whether we're online. */
export async function checkOnline(): Promise<boolean> {
  let ok = true;
  if (typeof navigator !== "undefined" && navigator.onLine === false) ok = false;
  else if (hasBackend()) ok = await invoke<boolean>("net_check").catch(() => true);
  setOnline(ok);
  return ok;
}

function setOnline(ok: boolean) {
  const was = useNetwork.getState().online;
  if (was === ok) return;
  useNetwork.setState({ online: ok });
  if (ok) listeners.forEach((fn) => fn());
  scheduleRecheck();
}

let timer: number | undefined;
/** While offline keep probing, so the agents continue as soon as the connection is back. */
function scheduleRecheck() {
  window.clearTimeout(timer);
  if (useNetwork.getState().online) return;
  timer = window.setTimeout(() => void checkOnline().then(scheduleRecheck), 10_000);
}

let installed = false;
export function installNetworkWatch(): () => void {
  if (installed) return () => {};
  installed = true;
  const down = () => void checkOnline();
  window.addEventListener("offline", down);
  window.addEventListener("online", down);
  return () => {
    installed = false;
    window.removeEventListener("offline", down);
    window.removeEventListener("online", down);
    window.clearTimeout(timer);
  };
}
