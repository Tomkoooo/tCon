// App-level task runtime: watches .tcon/ for every open project, runs the agent queue /
// auto-pickup logic, and shows the non-blocking "Start the agent on this task?" prompts.
import { useEffect, useState } from "react";
import { isPaneVisible, useWorkspace } from "../../store/workspace";
import { useTheming } from "../../theming/store";
import { NOTIFY_INAPP } from "../../notify";
import { openBoard } from "../../tasks/actions";
import { installTaskWatchers, useTasks } from "../../tasks/store";
import { installReviewRuntime } from "../../tasks/review";
import { installLandingRuntime } from "../../tasks/landing";
import { installAgentRuntime, openAgentTerminal, resumeAgent, startAgent } from "../../tasks/agent";
import { hasBackend } from "../../tasks/api";
import { ClaudeMark } from "./parts";
import { useAgents } from "./AgentStatus";
import { ImportNotesModal } from "./ImportNotesModal";
import { CleanupModal } from "./CleanupModal";
import "./tasks.css";

function needsText(kind: string | null): string {
  if (kind === "permission") return "is asking for permission";
  if (kind === "question") return "has a question";
  if (kind === "auth") return "needs you to sign in";
  return "needs you";
}

export function TasksHost() {
  const loaded = useWorkspace((s) => s.loaded);
  const roots = useWorkspace((s) =>
    s.order
      .map((id) => s.projects[id]?.rootPath)
      .filter(Boolean)
      .join("\n"),
  );
  const prompts = useTasks((s) => s.prompts);
  const importOpen = useTasks((s) => s.importOpen);
  const cleanupRoot = useTasks((s) => s.cleanupRoot);

  useEffect(() => {
    const a = installTaskWatchers();
    const b = installAgentRuntime();
    const c = installReviewRuntime();
    const d = installLandingRuntime();
    return () => {
      a();
      b();
      c();
      d();
    };
  }, []);

  // Load every open project's board (after restore, so dead agent panes are reaped correctly).
  useEffect(() => {
    if (!loaded || !hasBackend()) return;
    for (const r of roots.split("\n").filter(Boolean)) useTasks.getState().ensure(r);
  }, [loaded, roots]);

  const inApp = useTheming((s) => s.settings[NOTIFY_INAPP] !== false);
  const agents = useAgents();
  const [dismissed, setDismissed] = useState<Set<string>>(new Set());
  // One banner per blocked agent: it asked a question in the task file, or its live terminal waits
  // for you (a permission prompt such as using the browser). The banner follows the live state, so
  // it disappears by itself once the prompt is answered or expires. A new prompt alerts again.
  const needing = inApp
    ? agents.filter(
        (e) => e.view.kind === "blocked" && !(e.task.paneId && isPaneVisible(useWorkspace.getState(), e.task.paneId)),
      )
    : [];
  const alertKey = (e: (typeof agents)[number]) => `${e.root}|${e.task.id}|${e.blockedAt ?? e.task.updated}`;
  const alerts = needing.filter((e) => !dismissed.has(alertKey(e)));

  const importModal = (
    <>
      {importOpen && <ImportNotesModal onClose={() => useTasks.getState().setImportOpen(false)} />}
      {cleanupRoot && <CleanupModal root={cleanupRoot} onClose={() => useTasks.getState().setCleanupRoot(null)} />}
    </>
  );
  if (!prompts.length && !alerts.length) return importModal;
  const projects = useWorkspace.getState().projects;
  const multi = new Set(prompts.map((p) => p.root)).size > 1 || Object.keys(projects).length > 1;

  return (
    <>
      {importModal}
      <div className="tk-toasts" role="status">
        {alerts.map((e) => (
          <div key={alertKey(e)} className="tk-toast attn" role="alert">
            <span className="sb-pip" />
            <div className="tk-toast-body">
              <div className="tk-toast-title">{p.kind === "resume" ? `Resume the interrupted agent on ${p.taskId}?` : `Start the agent on ${p.taskId}?`}</div>
              <div className="tk-toast-sub" title={p.title}>
                {p.title}
                {multi && project ? <span className="tk-toast-proj"> · {project.name}</span> : null}
              </div>
              <div className="tk-toast-sub" title={e.task.title}>
                {e.task.title}
                {multi ? <span className="tk-toast-proj"> · {e.projectName}</span> : null}
              </div>
              {e.detail && (
                <div className="tk-toast-sub" title={e.detail}>
                  {e.detail}
                </div>
              )}
            </div>
            <div className="tk-toast-actions">
              <button
                className="btn small primary"
                onClick={() => {
                  setDismissed((d) => new Set(d).add(alertKey(e)));
                  if (!openAgentTerminal(e.root, e.task.id) && e.projectId) openBoard(e.projectId, e.task.id);
                }}
              >
                Open terminal
              </button>
              <button className="btn small ghost" onClick={() => setDismissed((d) => new Set(d).add(alertKey(e)))}>
                Dismiss
              </button>
            </div>
          </div>
        ))}
        {prompts.map((p) => {
          const project = Object.values(projects).find((x) => x.rootPath.replace(/\/+$/, "") === p.root);
          return (
            <div key={p.key} className="tk-toast">
              <ClaudeMark size={14} />
              <div className="tk-toast-body">
                <div className="tk-toast-title">
                  {p.kind === "resume"
                    ? `Resume the interrupted agent on ${p.taskId}?`
                    : `Start Claude on ${p.taskId}?`}
                </div>
                <div className="tk-toast-sub" title={p.title}>
                  {p.title}
                  {multi && project ? <span className="tk-toast-proj"> · {project.name}</span> : null}
                </div>
              </div>
              <div className="tk-toast-actions">
                <button
                  className="btn small primary"
                  onClick={() => {
                    useTasks.getState().dismissPrompt(p.key);
                    void (p.kind === "resume"
                      ? resumeAgent(p.root, p.taskId, "Resumed after an interruption")
                      : startAgent(p.root, p.taskId));
                  }}
                >
                  {p.kind === "resume" ? "Resume" : "Start"}
                </button>
                <button className="btn small ghost" onClick={() => useTasks.getState().dismissPrompt(p.key)}>
                  Not now
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </>
  );
}
