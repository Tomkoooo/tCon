// Remote workspace (T-44): other tCons this one is paired with, so their projects open here.
// Connections, keys and signing live in Rust (src-tauri/src/remote/client.rs), which talks to the
// host's tcon-host API (docs/host-api.md). This file keeps the status for the UI and the helpers
// around remote projects. Project folders are virtual paths (src/remote/paths.ts), so files, git,
// search and the board work through the normal api.
import { useEffect } from "react";
import { create } from "zustand";
import { invoke, listen } from "../transport";
import { remoteHostOf } from "./paths";
import { useWorkspace } from "../store/workspace";
import { scheduleGitRefresh } from "../store/gitRefresh";

export type HostState = "pairing" | "connecting" | "online" | "reconnecting" | "denied" | "offline";
export type HostScope = "view" | "tasks" | "terminal";

export interface RemoteHost {
  id: string;
  name: string;
  url: string;
  /** the host's key fingerprint (Settings → Remote on the host shows the same) */
  fingerprint: string;
  scope: HostScope | null;
  enabled: boolean;
  state: HostState;
  latencyMs: number | null;
  error: string | null;
}

export interface PairStarted {
  hostId: string;
  hostFingerprint: string;
  /** how the host's "Pair …?" dialog shows this device */
  deviceFingerprint: string;
  expiresAt: number;
}

export interface HostProject {
  name: string;
  /** virtual path (tcon-remote://…) */
  root: string;
}

export const hostsApi = {
  list: () => invoke<RemoteHost[]>("remote_hosts"),
  pair: (address: string, link: string, name: string) =>
    invoke<PairStarted>("remote_host_pair", { address, link, name }),
  connect: (id: string) => invoke<void>("remote_host_connect", { id }),
  disconnect: (id: string) => invoke<void>("remote_host_disconnect", { id }),
  forget: (id: string) => invoke<void>("remote_host_forget", { id }),
  /** The projects open on the host, with virtual roots. */
  projects: (id: string) => invoke<HostProject[]>("remote_host_projects", { id }),
};

export const useHosts = create<{ hosts: RemoteHost[] }>(() => ({ hosts: [] }));

export async function refreshHosts() {
  try {
    useHosts.setState({ hosts: await hostsApi.list() });
  } catch {
    /* not running in the desktop app */
  }
}

/** Status of the host a project lives on (null for local projects). */
export function useHostOf(rootPath: string | null | undefined): RemoteHost | null {
  const id = remoteHostOf(rootPath);
  return useHosts((s) => (id ? (s.hosts.find((h) => h.id === id) ?? null) : null));
}

export const STATE_LABEL: Record<HostState, string> = {
  pairing: "waiting for approval on the host…",
  connecting: "connecting…",
  online: "online",
  reconnecting: "reconnecting…",
  denied: "access refused by the host",
  offline: "disconnected",
};

/** Keeps the host list fresh. The host only pushes board changes, so git and the file tree of
 *  remote projects are refreshed every 15 s and whenever a host comes back online. */
export function useHostsBridge() {
  useEffect(() => {
    void refreshHosts();
    const un = listen("remote-hosts-changed", () => void refreshHosts());
    const t = window.setInterval(() => {
      const online = new Set(
        useHosts
          .getState()
          .hosts.filter((h) => h.state === "online")
          .map((h) => h.id),
      );
      for (const p of Object.values(useWorkspace.getState().projects)) {
        const id = remoteHostOf(p.rootPath);
        if (id && online.has(id)) scheduleGitRefresh(p.id, 0);
      }
    }, 15000);
    const unsub = useHosts.subscribe((s, prev) => {
      for (const h of s.hosts) {
        if (h.state !== "online" || prev.hosts.find((x) => x.id === h.id)?.state === "online") continue;
        for (const p of Object.values(useWorkspace.getState().projects))
          if (remoteHostOf(p.rootPath) === h.id) scheduleGitRefresh(p.id, 0);
      }
    });
    return () => {
      window.clearInterval(t);
      unsub();
      un.then((f) => f()).catch(() => {});
    };
  }, []);
}

/** Open a project of a host as a tab (no local terminal or Claude session: those run on the host). */
export function openRemoteProject(root: string, name?: string): string {
  return useWorkspace.getState().openProject({ path: root, name, claude: false });
}
