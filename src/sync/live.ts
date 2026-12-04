// Main window side of live board sync (T-104): tells Rust which projects are open and whether
// `sync.live` is on, and keeps the latest status for the status-bar chip and Settings → Sync.
// The syncing itself (file watching, the host's events, merging) runs in Rust.
import { useEffect } from "react";
import { create } from "zustand";
import { listen } from "../transport";
import { useTheming } from "../theming/store";
import { useWorkspace } from "../store/workspace";
import { isRemotePath } from "../remote/paths";
import { boardSyncApi, type BoardSyncSnapshot, type ProjectSync } from "./api";

export const SYNC_LIVE_KEY = "sync.live";

export const useBoardSync = create<{ snap: BoardSyncSnapshot | null }>(() => ({ snap: null }));

export const setSnapshot = (snap: BoardSyncSnapshot) => useBoardSync.setState({ snap });

/** The one-word summary over all projects (worst state wins). */
export function summarize(snap: BoardSyncSnapshot | null): {
  state: "off" | "syncing" | "in-sync" | "pending" | "conflicts" | "offline" | "error";
  projects: ProjectSync[];
} {
  if (!snap || !snap.configured || !snap.enabled) return { state: "off", projects: [] };
  const ps = snap.projects.filter((p) => p.state !== "not-on-host");
  // Nothing open is on the host: nothing is in sync either.
  if (!ps.length) return { state: "off", projects: [] };
  const has = (s: string) => ps.filter((p) => p.state === s);
  for (const s of ["conflicts", "error", "offline", "syncing", "pending"] as const) {
    if (has(s).length) return { state: s, projects: has(s) };
  }
  // Not synced yet: show it as on the way, not as "Synced".
  if (has("waiting").length) return { state: "syncing", projects: has("waiting") };
  return { state: "in-sync", projects: ps };
}

export function useBoardSyncBridge() {
  useEffect(() => {
    let sent = "";
    const push = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return; // settings.json not read yet
      const enabled = st.settings[SYNC_LIVE_KEY] !== false;
      const roots = Object.values(useWorkspace.getState().projects)
        .map((p) => p.rootPath)
        .filter((r) => !isRemotePath(r));
      const key = JSON.stringify([enabled, roots]);
      if (key === sent) return;
      sent = key;
      boardSyncApi
        .set(roots, enabled)
        .then(setSnapshot)
        .catch(() => {});
    };
    push();
    const offs = [useTheming.subscribe(push), useWorkspace.subscribe(push)];
    const un = listen<BoardSyncSnapshot>("board-sync", (e) => setSnapshot(e.payload));
    return () => {
      offs.forEach((f) => f());
      void un.then((f) => f());
    };
  }, []);
}
