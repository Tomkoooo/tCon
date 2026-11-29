// Workbench-level task actions used by commands, the sidebar and the board.
import { useWorkspace } from "../store/workspace";
import { useTasks } from "./store";
import { boardRoots, planTasks, resumeQueue, stopAfterCurrent } from "./agent";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);

/** Virtual editor path of a project's board tab. */
export const boardPath = (root: string) => `${trim(root)}/.tcon/Task Board`;

function activeProject() {
  const s = useWorkspace.getState();
  return s.activeProjectId ? s.projects[s.activeProjectId] : null;
}

/** Open (or reveal) the board editor tab; optionally open a task's detail drawer. */
export function openBoard(projectId?: string, taskId?: string | null) {
  const ws = useWorkspace.getState();
  const p = projectId ? ws.projects[projectId] : activeProject();
  if (!p) return;
  if (taskId !== undefined) useTasks.getState().setOpenTask(p.rootPath, taskId);
  ws.openEditor(p.id, boardPath(p.rootPath), { kind: "board" });
}

/** Virtual path of the dashboard editor tab (one per project tab strip, but account-wide data). */
export const DASHBOARD_PATH = "tcon://dashboard";

/** Open (or reveal) the cross-project dashboard in the active project's editor area. */
export function openDashboard() {
  const ws = useWorkspace.getState();
  const id = ws.activeProjectId;
  if (!id) return;
  ws.setModal(null);
  ws.openEditor(id, DASHBOARD_PATH, { kind: "dashboard" });
}

export function showTasksView(projectId?: string) {
  const ws = useWorkspace.getState();
  const p = projectId ? ws.projects[projectId] : activeProject();
  if (p) ws.updateProject(p.id, { sidebarOpen: true, sidebarTab: "tasks" });
}

/** Show the Tasks view and focus its quick-capture box. */
export function quickAddTask() {
  showTasksView();
  useTasks.getState().requestCapture();
}

/** Root of the active project's board. */
export function activeRoot(): string | null {
  return activeProject()?.rootPath ?? null;
}

/** Stop the active board's queue after its running agents finish. */
export function stopQueueAfterCurrent() {
  const r = activeRoot();
  if (r) void stopAfterCurrent(r);
}

export function resumeActiveQueue() {
  const r = activeRoot();
  if (r) void resumeQueue(r);
}

/** Every open board: stop after current / resume. */
export function stopAllQueues() {
  for (const r of boardRoots()) void stopAfterCurrent(r);
}
export function resumeAllQueues() {
  for (const r of boardRoots()) void resumeQueue(r);
}

/** Plan every Inbox card of the active board with Claude. */
export async function planInbox() {
  const r = activeRoot();
  if (!r) return;
  await useTasks.getState().load(r);
  const ids = useTasks.getState().boards[r.replace(/\/+$/, "")]?.state?.columns.inbox ?? [];
  if (!ids.length) return useTasks.getState().setNotice("The Inbox is empty.");
  const n = await planTasks(r, ids);
  useTasks.getState().setNotice(`Planning ${n} Inbox task${n === 1 ? "" : "s"} with Claude.`);
}
