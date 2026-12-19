// Typed wrappers for live board sync with a tcon-host (src-tauri/src/board_sync.rs). Desktop only.
import { invoke } from "../transport";

export type ProjectSyncState =
  "waiting" | "syncing" | "in-sync" | "pending" | "conflicts" | "offline" | "not-on-host" | "error";

export interface ProjectSync {
  root: string;
  state: ProjectSyncState;
  lastSync: string;
  error: string;
  conflicts: string[];
}

/** Never carries the token. */
export interface BoardSyncSnapshot {
  configured: boolean;
  url: string;
  enabled: boolean;
  /** The host's live event stream is open. */
  connected: boolean;
  error: string;
  projects: ProjectSync[];
}

export const boardSyncApi = {
  set: (roots: string[], recent: string[], enabled: boolean, register: boolean) =>
    invoke<BoardSyncSnapshot>("board_sync_set", { roots, recent, enabled, register }),
  /** Sync the board, then start the card's agent on the host. */
  start: (root: string, id: string, mode: "work" | "plan" = "work") =>
    invoke<{ id: string; warning: string | null }>("board_sync_start", { root, id, mode }),
  status: () => invoke<BoardSyncSnapshot>("board_sync_status"),
  now: (root?: string) => invoke<void>("board_sync_now", { root: root ?? null }),
  connect: (url: string, token: string) => invoke<BoardSyncSnapshot>("board_sync_connect", { url, token }),
  disconnect: () => invoke<BoardSyncSnapshot>("board_sync_disconnect"),
};
