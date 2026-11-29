// Board ⋯ → "Branches & Worktrees…": every tCon worktree and tcon/* branch of a project (local
// and on origin) with size and merged state. "Clean merged" is the safe one-click cleanup;
// removing unmerged work asks for the branch name to be typed.
import { useCallback, useEffect, useState } from "react";
import { tasksApi, type WorktreeEntry } from "../../tasks/api";
import { cleanMerged, AUTO_CLEANUP_SETTING } from "../../tasks/landing";
import { formatKb, busyBranches } from "../../tasks/landingLogic";
import { projectForRoot } from "../../tasks/agent";
import { useBoard, useTasks } from "../../tasks/store";
import { useSetting } from "../settingsKit";
import { Modal } from "../Modal";
import { Badge, Toggle } from "../ui";
import { Icon } from "../icons";

function age(iso: string): string {
  const t = Date.parse(iso);
  if (!t) return "";
  const d = Math.floor((Date.now() - t) / 86400000);
  return d <= 0 ? "today" : d === 1 ? "yesterday" : `${d} days ago`;
}

export function CleanupModal({ root, onClose }: { root: string; onClose(): void }) {
  const { state } = useBoard(root);
  const [rows, setRows] = useState<WorktreeEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [ci, setCi] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<{ row: WorktreeEntry; typed: string } | null>(null);
  const [auto, setAuto] = useSetting<boolean>(AUTO_CLEANUP_SETTING, true);

  const refresh = useCallback(async () => {
    setError(null);
    try {
      setRows(await tasksApi.worktreeList(root));
    } catch (e) {
      setError(String(e));
      setRows([]);
    }
  }, [root]);

  useEffect(() => {
    void refresh();
    void tasksApi
      .ciWarning(root)
      .then(setCi)
      .catch(() => setCi(null));
  }, [root, refresh]);

  const busyList = busyBranches(state?.tasks ?? []);
  const taskOf = (branch: string) => state?.tasks.find((t) => t.branch === branch);
  const total = (rows ?? []).reduce((n, r) => n + r.sizeKb, 0);
  const cleanable = (rows ?? []).filter(
    (r) => r.merged && !r.dirty && !r.current && !busyList.includes(r.branch) && (r.registered || !r.path),
  );

  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(String(e));
    }
    await refresh();
    setBusy(false);
  };

  const removeRow = (r: WorktreeEntry, force: boolean) =>
    run(async () => {
      const msg =
        !r.registered && r.path
          ? await tasksApi.worktreeRemoveLeftover(root, r.path)
          : await tasksApi.worktreeRemove(root, r.path, r.branch, force);
      const t = taskOf(r.branch);
      if (t && r.registered)
        await useTasks.getState().update(root, t.id, {
          worktree: "",
          log: `Worktree removed (${force ? "discarded" : "merged"}) from Branches & Worktrees`,
        });
      useTasks.getState().setNotice(msg);
      setConfirm(null);
    });

  const name = projectForRoot(root)?.name ?? root;
  return (
    <Modal
      title="Branches & worktrees"
      subtitle={`${name} · tCon task branches (tcon/*) and their worktrees`}
      onClose={onClose}
      className="wide"
    >
      <div className="modal-body">
        {ci && (
          <div className="tk-clean-warn">
            <Icon name="help" size={12} /> {ci}
          </div>
        )}
        {error && <div className="tkb-error">{error}</div>}
        {!rows ? (
          <div className="tk-clean-dim">Fetching and checking branches…</div>
        ) : !rows.length ? (
          <div className="tk-clean-dim">No tCon worktrees or branches. Nothing to clean up.</div>
        ) : (
          <div className="tk-clean-list">
            {rows.map((r) => {
              const t = taskOf(r.branch);
              const inUse = r.current || busyList.includes(r.branch);
              return (
                <div key={`${r.branch}|${r.path}`} className="tk-clean-row">
                  <div className="tk-clean-main">
                    <span className="tk-clean-branch">
                      <Icon name="branch" size={12} />
                      {r.branch}
                    </span>
                    {t && (
                      <span className="tk-clean-dim" title={t.title}>
                        {t.id} · {t.status}
                      </span>
                    )}
                    <span className="tk-clean-badges">
                      {r.merged ? (
                        <Badge tone="ok" title={`Merged into ${r.merged}`}>
                          merged
                        </Badge>
                      ) : (
                        <Badge tone="warn">not merged</Badge>
                      )}
                      {r.dirty && (
                        <Badge tone="warn" title="The worktree has uncommitted changes">
                          uncommitted
                        </Badge>
                      )}
                      {inUse && (
                        <Badge tone="accent" title="A task still works on it, or it's checked out">
                          in use
                        </Badge>
                      )}
                      {!r.registered && r.path && (
                        <Badge tone="warn" title="A folder git no longer knows as a worktree">
                          leftover folder
                        </Badge>
                      )}
                      {r.local && <Badge title="Local branch">local</Badge>}
                      {r.remote && <Badge title="The branch exists on origin">origin</Badge>}
                    </span>
                  </div>
                  <div className="tk-clean-meta">
                    <span title={r.path}>{r.path ? formatKb(r.sizeKb) : "no worktree"}</span>
                    {r.lastCommit && <span>{age(r.lastCommit)}</span>}
                    {!r.current && (r.local || r.path || r.merged) && (
                      <button
                        className="btn small ghost"
                        disabled={busy}
                        title={
                          r.merged && !r.dirty
                            ? "Remove the worktree, the local branch and the merged branch on origin"
                            : "Discard: asks you to type the branch name"
                        }
                        onClick={() =>
                          r.merged && !r.dirty && (r.registered || !r.path)
                            ? void removeRow(r, false)
                            : setConfirm({ row: r, typed: "" })
                        }
                      >
                        Remove…
                      </button>
                    )}
                  </div>
                  {confirm?.row === r && (
                    <div className="tk-clean-confirm">
                      <span>
                        {r.registered || !r.path ? "This discards work that isn't merged" : "This deletes the folder"}
                        {r.dirty ? " and uncommitted changes" : ""}. The branch on origin is kept. Type{" "}
                        <code>{r.branch}</code> to confirm.
                      </span>
                      <input
                        autoFocus
                        value={confirm.typed}
                        onChange={(e) => setConfirm({ row: r, typed: e.target.value })}
                        aria-label="Branch name"
                      />
                      <button
                        className="btn small danger"
                        disabled={busy || confirm.typed !== r.branch}
                        onClick={() => void removeRow(r, true)}
                      >
                        Remove
                      </button>
                      <button className="btn small ghost" onClick={() => setConfirm(null)}>
                        Cancel
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>
      <div className="modal-foot">
        <Toggle checked={auto} onChange={setAuto} label="Clean up merged work automatically" />
        <span className="spacer" />
        <span className="tk-clean-dim">
          {rows ? `${rows.length} entr${rows.length === 1 ? "y" : "ies"} · ${formatKb(total)}` : ""}
        </span>
        <button className="btn" disabled={busy} onClick={() => void run(async () => {})}>
          Refresh
        </button>
        <button
          className="btn primary"
          disabled={busy || !cleanable.length}
          title="Removes merged, clean worktrees and branches (also on origin). Never touches unmerged or uncommitted work."
          onClick={() => void run(() => cleanMerged(root))}
        >
          Clean merged{cleanable.length ? ` (${cleanable.length})` : ""}
        </button>
      </div>
    </Modal>
  );
}
