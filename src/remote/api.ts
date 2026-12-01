// Typed wrappers for host mode's Tauri commands (src-tauri/src/remote/host.rs). Desktop only.
import { invoke } from "../transport";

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
/** An open event stream or terminal socket. `who` is a device id, or "owner" for the host token. */
export interface RemoteClient {
  id: number;
  who: string;
  name: string;
  kind: "events" | "terminal";
  since: number;
}
export interface PendingPairing {
  id: string;
  name: string;
  fingerprint: string;
  /** typed back here to grant terminal access */
  terminalCode: string;
  expiresAt: number;
}
export interface RemoteStatus {
  listening: boolean;
  address: string | null;
  bind: RemoteBind | null;
  error: string | null;
  fingerprint: string | null;
  /** the phone web app is served too (else the API only) */
  web: boolean;
  keepAwake: boolean;
  connected: RemoteClient[];
  pending: PendingPairing[];
  devices: RemoteDevice[];
}
export interface PairOffer {
  link: string;
  url: string;
  expiresAt: number;
  fingerprint: string;
}

export const remoteApi = {
  apply: (input: { enabled?: boolean; bind?: string; port?: number }) =>
    invoke<RemoteStatus>("remote_apply", { input }),
  status: () => invoke<RemoteStatus>("remote_status"),
  setProjects: (roots: string[]) => invoke<void>("remote_set_projects", { roots }),
  token: () => invoke<string>("remote_token"),
  pairStart: () => invoke<PairOffer>("remote_pair_start"),
  pairCancel: () => invoke<void>("remote_pair_cancel"),
  pairConfirm: (id: string, scope: RemoteScope, code?: string, expiresIn?: number) =>
    invoke<RemoteDevice>("remote_pair_confirm", {
      id,
      scope,
      code: code ?? null,
      expiresIn: expiresIn ?? null,
      renew: !!expiresIn,
    }),
  pairReject: (id: string) => invoke<void>("remote_pair_reject", { id }),
  revoke: (id: string) => invoke<void>("remote_revoke", { id }),
  forget: (id: string) => invoke<void>("remote_forget", { id }),
  disconnectAll: () => invoke<number>("remote_disconnect_all"),
  keepAwake: (active: boolean) => invoke<boolean>("keepawake_set", { active }),
};
