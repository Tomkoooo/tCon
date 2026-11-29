// Remote workspace (T-44): hosts this tCon is paired with, so their projects can be opened here.
// Connections, keys and signing live in Rust (src-tauri/src/remote/client.rs); this file keeps the
// status for the UI and the helpers around remote projects. Project folders are virtual paths
// (src/remote/paths.ts), so files, git, search and tasks work through the normal api.
import { useEffect } from "react";
import { create } from "zustand";
import { invoke, listen } from "../transport";
import { remoteHostOf } from "./paths";
import { useWorkspace } from "../store/workspace";
import { scheduleGitRefresh } from "../store/gitRefresh";

export type HostState = "connecting" | "online" | "reconnecting" | "denied" | "offline";
export type HostScope = "view" | "tasks" | "terminal";

export interface RemoteHost {
  id: string;
  name: string;
  url: string;
  fingerprint: string;
  scope: HostScope | null;
  enabled: boolean;
  state: HostState;
  latencyMs: number | null;
  error: string | null;
}

export interface PairProgress {
  name: string;
  url: string;
  code: string;
  state: "waiting" | "approved" | "rejected" | "error";
  error: string | null;
  hostId: string | null;
}

export const hostsApi = {
  list: () => invoke<{ hosts: RemoteHost[]; pairing: PairProgress | null }>("remote_hosts"),
  pair: (link: string, address: string, name: string) => invoke<{ code: string; fingerprint: string }>("remote_host_pair", { link, address, name }),
  pairCancel: () => invoke<void>("remote_host_pair_cancel"),
  connect: (id: string) => invoke<void>("remote_host_connect", { id }),
  disconnect: (id: string) => invoke<void>("remote_host_disconnect", { id }),
  forget: (id: string) => invoke<void>("remote_host_forget", { id }),
  /** Folders the host shares, as virtual paths. */
  projects: (id: string) => invoke<string[]>("remote_host_projects", { id }),
};

interface HostsState {
  hosts: RemoteHost[];
  pairing: PairProgress | null;
}
export const useHosts = create<HostsState>(() => ({ hosts: [], pairing: null }));

export async function refreshHosts() {
  try {
    useHosts.setState(await hostsApi.list());
  } catch {
    /* not running in the desktop app */
  }
}

/** Status of the host a project lives on (null for local projects). */
export function useHostOf(rootPath: string | null | undefined): RemoteHost | null {
  const id = remoteHostOf(rootPath);
  return useHosts((s) => (id ? s.hosts.find((h) => h.id === id) ?? null : null));
}

export const STATE_LABEL: Record<HostState, string> = {
  connecting: "connecting…",
  online: "online",
  reconnecting: "reconnecting…",
  denied: "access removed by the host",
  offline: "disconnected",
};

/** Keeps the host list fresh and refreshes git for remote projects (the host only pushes file events for folders it watches). */
export function useHostsBridge() {
  useEffect(() => {
    void refreshHosts();
    const un = listen("remote-hosts-changed", () => void refreshHosts());
    const t = window.setInterval(() => {
      const st = useWorkspace.getState();
      const online = new Set(useHosts.getState().hosts.filter((h) => h.state === "online").map((h) => h.id));
      for (const p of Object.values(st.projects)) {
        const id = remoteHostOf(p.rootPath);
        if (id && online.has(id)) scheduleGitRefresh(p.id, 0);
      }
    }, 15000);
    return () => {
      window.clearInterval(t);
      un.then((f) => f()).catch(() => {});
    };
  }, []);
  // A host that comes back online: reload what the project views showed while it was away.
  useEffect(() => {
    return useHosts.subscribe((s, prev) => {
      for (const h of s.hosts) {
        if (h.state !== "online") continue;
        if (prev.hosts.find((x) => x.id === h.id)?.state === "online") continue;
        for (const p of Object.values(useWorkspace.getState().projects)) if (remoteHostOf(p.rootPath) === h.id) scheduleGitRefresh(p.id, 0);
      }
    });
  }, []);
}

/** Open a folder of a host as a project tab (no local terminal, no Claude session: those stay on the host). */
export function openRemoteProject(path: string, name?: string): string {
  return useWorkspace.getState().openProject({ path, name, claude: false });
}
