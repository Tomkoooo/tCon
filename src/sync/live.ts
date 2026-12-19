// Main window side of live board sync (T-104): tells Rust which projects are open or recent and
// the sync settings, shows the host's notifications, and keeps the latest status for the status-bar chip and Settings → Sync.
// The syncing itself (file watching, the host's events, merging) runs in Rust.
import { useEffect } from "react";
import { create } from "zustand";
import { api } from "../api";
import { listen } from "../transport";
import { notifyTask } from "../notify";
import { notifyKinds, type NotifyKind } from "../notifyKinds";
import { useTheming } from "../theming/store";
import { useWorkspace } from "../store/workspace";
import { isRemotePath } from "../remote/paths";
import { boardSyncApi, type BoardSyncSnapshot, type ProjectSync } from "./api";

export const SYNC_LIVE_KEY = "sync.live";
export const SYNC_REGISTER_KEY = "sync.registerProjects";

/** A notification the Rust side passed on: from the host, or about reaching it. */
function showHostNotification(p: { kind: string; title: string; body: string }) {
  if (p.kind === "hostUnreachable") void notifyTask("hostUnreachable", p.title, p.body);
  else if (notifyKinds.some((k) => k.kind === p.kind))
    void notifyTask(p.kind as NotifyKind, `${p.title} (host)`, p.body);
}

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
    let recent: string[] = [];
    const push = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return; // settings.json not read yet
      const enabled = st.settings[SYNC_LIVE_KEY] !== false;
      const roots = Object.values(useWorkspace.getState().projects)
        .map((p) => p.rootPath)
        .filter((r) => !isRemotePath(r));
      const register = st.settings[SYNC_REGISTER_KEY] !== false;
      recent = [...new Set([...recent, ...roots])]; // closing a project opened just now keeps it
      const key = JSON.stringify([enabled, register, roots, recent]);
      if (key === sent) return;
      sent = key;
      boardSyncApi
        .set(roots, recent, enabled, register)
        .then(setSnapshot)
        .catch(() => {});
    };
    push();
    // Projects closed lately still sync, so the host doesn't keep showing their old cards.
    void api
      .recentList(50)
      .then((r) => {
        recent = [...new Set([...recent, ...r.map((x) => x.path).filter((x) => !isRemotePath(x))])];
        push();
      })
      .catch(() => {});
    const offHost = listen<{ kind: string; title: string; body: string }>("host-notify", (e) =>
      showHostNotification(e.payload),
    );
    const offs = [useTheming.subscribe(push), useWorkspace.subscribe(push)];
    const un = listen<BoardSyncSnapshot>("board-sync", (e) => setSnapshot(e.payload));
    return () => {
      offs.forEach((f) => f());
      void un.then((f) => f());
      void offHost.then((f) => f());
    };
  }, []);
}
