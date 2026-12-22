// A project that isn't a git repository (T-123): say so in the sync list and copy its files to
// and from the host. The size is shown before a first transfer.
import { useState } from "react";
import { boardSyncApi, type WorkspaceAction, type WorkspaceReport } from "./api";

const size = (bytes: number) => {
  if (bytes < 1024) return `${bytes} B`;
  const unit = bytes < 1024 ** 2 ? 1 : bytes < 1024 ** 3 ? 2 : 3;
  return `${(bytes / 1024 ** unit).toFixed(unit === 1 ? 0 : 1)} ${["", "KB", "MB", "GB"][unit]}`;
};

const amount = (a: { files: number; bytes: number }) => `${a.files} file(s), ${size(a.bytes)}`;

function lines(r: WorkspaceReport): string[] {
  const head = r.needsConfirm
    ? `First transfer: ${amount(r.action === "push" ? r.toPush : r.toPull)}. Nothing was copied yet.`
    : r.action === "status"
      ? `To push: ${amount(r.toPush)}. To pull: ${amount(r.toPull)}.`
      : `${r.action === "push" ? "Pushed" : "Pulled"} ${r.copied.paths.length} file(s), ${size(r.copied.bytes)}.`;
  return [
    head,
    ...r.copied.copies.map((c) => `Differs, saved beside the original: ${c}`),
    ...r.cloned.map((c) => `Cloned on the host: ${c}`),
    ...r.notes,
    ...[...r.copied.failed, ...r.skipped].map(([path, why]) => `Not copied: ${path} (${why})`),
  ];
}

export function WorkspaceSync({ root, onHost }: { root: string; onHost: boolean }) {
  const [report, setReport] = useState<WorkspaceReport | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const run = async (action: WorkspaceAction, yes = false) => {
    setBusy(true);
    setError("");
    try {
      setReport(await boardSyncApi.workspace(root, action, yes));
      // The board follows the new host folder at once.
      if (action === "push") await boardSyncApi.now(root);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="sync-workspace">
      <span className="setting-desc">Not a git repository: its files reach the host only by workspace sync.</span>
      <button className="btn small" disabled={busy} onClick={() => void run("status")}>
        Check size
      </button>
      <button className="btn small" disabled={busy} onClick={() => void run("push")}>
        Push files
      </button>
      {onHost && (
        <button className="btn small" disabled={busy} onClick={() => void run("pull")}>
          Pull new files
        </button>
      )}
      {report?.needsConfirm && (
        <button className="btn small primary" disabled={busy} onClick={() => void run(report.action, true)}>
          Copy {amount(report.action === "push" ? report.toPush : report.toPull)}
        </button>
      )}
      {busy && <span className="setting-desc">Working…</span>}
      {error && <div className="setting-desc">{error}</div>}
      {report && !busy && <div className="setting-desc sync-workspace-report">{lines(report).join("\n")}</div>}
    </div>
  );
}
