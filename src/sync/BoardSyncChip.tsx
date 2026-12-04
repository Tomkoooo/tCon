// Status-bar chip for live board sync (T-104): in sync, syncing, pending, offline or conflicts.
import { useWorkspace } from "../store/workspace";
import { Icon } from "../components/icons";
import { summarize, useBoardSync } from "./live";

const LABEL = {
  syncing: "Syncing…",
  "in-sync": "Synced",
  pending: "Sync pending",
  offline: "Host offline",
  conflicts: "Sync conflicts",
  error: "Sync error",
} as const;

const base = (p: string) => p.split("/").filter(Boolean).pop() ?? p;

export function BoardSyncChip() {
  const snap = useBoardSync((s) => s.snap);
  const setModal = useWorkspace((s) => s.setModal);
  const { state, projects } = summarize(snap);
  if (state === "off" || !snap) return null;
  const attn = state === "conflicts" || state === "error";
  const where = snap.connected ? "live" : "checking every minute (no live connection)";
  const detail =
    state === "in-sync"
      ? `Boards in sync with ${snap.url}, ${where}`
      : `${LABEL[state]}: ${projects.map((p) => base(p.root) + (p.error ? ` (${p.error})` : "")).join(", ")}`;
  return (
    <button
      className={`sb-item clickable${attn ? " attn" : ""}`}
      title={`${detail}. Click for sync settings.`}
      onClick={() => setModal({ kind: "profiles", section: "sync" })}
    >
      <Icon name={state === "syncing" ? "refresh" : "cloud"} size={12} />
      {LABEL[state]}
    </button>
  );
}
