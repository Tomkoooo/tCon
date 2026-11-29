// Main window side of host mode (src-tauri/src/remote/): pushes the `remote.*` settings to
// Rust, keeps the status fresh for the settings page and the status-bar chip, and holds the
// "keep the computer awake" assertion while agents work. The server itself runs in Rust.
import { useEffect } from "react";
import { create } from "zustand";
import { invoke, listen } from "../transport";
import { useTheming } from "../theming/store";
import { collectAgents } from "../tasks/status";
import { useTasks } from "../tasks/store";
import { useWorkspace } from "../store/workspace";

export const REMOTE_ENABLED_KEY = "remote.enabled";
export const REMOTE_BIND_KEY = "remote.bind";
export const REMOTE_PORT_KEY = "remote.port";
export const REMOTE_KEEP_AWAKE_KEY = "remote.keepAwake";
export const DEFAULT_REMOTE_PORT = 7878;

export type RemoteScope = "view" | "tasks" | "terminal";
export type RemoteBind = "loopback" | "tailnet" | "lan";

export interface RemoteDevice {
  id: string;
  name: string;
  scope: RemoteScope;
  created: number;
  lastSeen: number;
  expiresAt: number | null;
  revoked: boolean;
}
export interface ConnectedDevice { conn: number; deviceId: string; name: string; scope: RemoteScope; since: number }
export interface PendingPairing { id: string; name: string; fingerprint: string; expiresAt: number }
export interface RemoteStatus {
  listening: boolean;
  address: string | null;
  bind: RemoteBind | null;
  error: string | null;
  fingerprint: string | null;
  keepAwake: boolean;
  connected: ConnectedDevice[];
  pending: PendingPairing[];
  devices: RemoteDevice[];
}
export interface PairOffer { link: string; url: string; expiresAt: number; fingerprint: string }

export const useRemote = create<{ status: RemoteStatus | null }>(() => ({ status: null }));

export const remoteApi = {
  apply: (input: { enabled?: boolean; bind?: string; port?: number }) => invoke<RemoteStatus>("remote_apply", { input }),
  status: () => invoke<RemoteStatus>("remote_status"),
  pairStart: () => invoke<PairOffer>("remote_pair_start"),
  pairCancel: () => invoke<void>("remote_pair_cancel"),
  pairConfirm: (id: string, scope: RemoteScope, code?: string, expiresIn?: number) =>
    invoke<RemoteDevice>("remote_pair_confirm", { id, scope, code: code ?? null, expiresIn: expiresIn ?? null, renew: !!expiresIn }),
  pairReject: (id: string) => invoke<void>("remote_pair_reject", { id }),
  revoke: (id: string) => invoke<void>("remote_revoke", { id }),
  disconnectAll: () => invoke<number>("remote_disconnect_all"),
  keepAwake: (active: boolean) => invoke<boolean>("keepawake_set", { active }),
};

/** Re-read the status from Rust into the store. */
export async function refreshRemote() {
  try {
    useRemote.setState({ status: await remoteApi.status() });
  } catch {
    /* backend unavailable */
  }
}

function pick(settings: Record<string, unknown>) {
  const s = settings;
  return {
    enabled: s[REMOTE_ENABLED_KEY] === true,
    bind: typeof s[REMOTE_BIND_KEY] === "string" ? (s[REMOTE_BIND_KEY] as string) : "loopback",
    port: typeof s[REMOTE_PORT_KEY] === "number" ? (s[REMOTE_PORT_KEY] as number) : DEFAULT_REMOTE_PORT,
    keepAwake: s[REMOTE_KEEP_AWAKE_KEY] === true,
  };
}

/** Agents that are doing something now (not interrupted or failed ones waiting for a person). */
const BUSY = new Set(["working", "planning", "waiting", "queued", "blocked"]);
export function agentsBusy(): boolean {
  return collectAgents().some((a) => BUSY.has(a.view.kind));
}

export function useRemoteBridge() {
  useEffect(() => {
    let applied = "";
    const apply = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return; // settings.json not read yet: don't push defaults over it
      const p = pick(st.settings);
      const key = JSON.stringify([p.enabled, p.bind, p.port]);
      if (key !== applied) {
        applied = key;
        remoteApi.apply({ enabled: p.enabled, bind: p.bind, port: p.port }).then((s) => useRemote.setState({ status: s })).catch(() => {});
      }
      syncAwake();
    };

    let held = false;
    const syncAwake = () => {
      const st = useTheming.getState();
      if (!st.settingsText) return;
      const want = pick(st.settings).keepAwake && agentsBusy();
      if (want === held) return;
      held = want;
      remoteApi.keepAwake(want).then(() => refreshRemote()).catch(() => {});
    };

    apply();
    const offs = [useTheming.subscribe(apply), useTasks.subscribe(syncAwake), useWorkspace.subscribe(syncAwake)];
    const events = [
      listen("remote-clients", () => void refreshRemote()),
      listen("remote-pairing", () => void refreshRemote()),
    ];
    return () => {
      offs.forEach((f) => f());
      events.forEach((p) => p.then((f) => f()).catch(() => {}));
      remoteApi.keepAwake(false).catch(() => {});
    };
  }, []);
}
