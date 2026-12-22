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
  /** Not a git repository: its files only reach the host by workspace sync. */
  workspace: boolean;
}

export type WorkspaceAction = "status" | "push" | "pull";

export interface WorkspaceReport {
  action: WorkspaceAction;
  hostRoot: string;
  /** Nothing was copied yet: it is the first transfer, repeat with `yes`. */
  needsConfirm: boolean;
  toPush: { files: number; bytes: number };
  toPull: { files: number; bytes: number };
  copied: { paths: string[]; copies: string[]; bytes: number; failed: [string, string][] };
  cloned: string[];
  notes: string[];
  skipped: [string, string][];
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
  /** Copy a non-git project to or from the host (`status` only counts). */
  workspace: (root: string, action: WorkspaceAction, yes = false) =>
    invoke<WorkspaceReport>("workspace_sync", { root, action, yes }),
  set: (roots: string[], recent: string[], enabled: boolean, register: boolean) =>
    invoke<BoardSyncSnapshot>("board_sync_set", { roots, recent, enabled, register }),
  /** Sync the board, then start the card's agent on the host. */
  start: (root: string, id: string, mode: "work" | "plan" = "work") =>
    invoke<{ id: string; warning: string | null }>("board_sync_start", { root, id, mode }),
  /** Send stopped or queued cards (with their streams) and their branches to the host. */
  handoff: (root: string, ids: string[]) =>
    invoke<{ ids: string[]; branches: string[]; warning: string | null }>("board_sync_handoff", { root, ids }),
  status: () => invoke<BoardSyncSnapshot>("board_sync_status"),
  now: (root?: string) => invoke<void>("board_sync_now", { root: root ?? null }),
  connect: (url: string, token: string) => invoke<BoardSyncSnapshot>("board_sync_connect", { url, token }),
  disconnect: () => invoke<BoardSyncSnapshot>("board_sync_disconnect"),
};
