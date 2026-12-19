// "Start on host" on a card: sync the board, start the agent on the tcon-host, and say what the
// host can't see (it clones from the git remote).
import { useState } from "react";
import { Icon } from "../components/icons";
import { isRemotePath } from "../remote/paths";
import { useTasks } from "../tasks/store";
import { boardSyncApi } from "./api";
import { useBoardSync } from "./live";

export function StartOnHost({ root, id }: { root: string; id: string }) {
  const configured = useBoardSync((s) => !!s.snap?.configured);
  const [busy, setBusy] = useState(false);
  if (!configured || isRemotePath(root)) return null;
  const start = async () => {
    setBusy(true);
    const { setNotice } = useTasks.getState();
    try {
      const r = await boardSyncApi.start(root, id);
      setNotice(`${r.id} started on the host.${r.warning ? ` ${r.warning}` : ""}`, !!r.warning);
    } catch (e) {
      setNotice(String(e), true);
    } finally {
      setBusy(false);
    }
  };
  return (
    <button
      className="btn small"
      disabled={busy}
      title="Sync the board and run this task's agent on the host"
      onClick={() => void start()}
    >
      <Icon name="cloud" size={14} />
      {busy ? "Starting…" : "Start on host"}
    </button>
  );
}
