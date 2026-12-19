// A click on a desktop notification brings tCon forward at the project and terminal it came from.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { onAction } from "@tauri-apps/plugin-notification";
import { openFromQuick } from "./background/bridge";
import { notifyStep, type NotifyTarget } from "./notifyOpenLogic";
import { findPane, useWorkspace } from "./store/workspace";
import { livePane } from "./tasks/agent";
import { useTasks } from "./tasks/store";
import { terminals } from "./terminal/registry";

async function showWindow() {
  const w = getCurrentWindow();
  // Hidden (background mode) or minimized windows don't come forward by themselves.
  await w.show();
  await w.unminimize();
  await w.setFocus();
}

function taskPane(root: string, taskId: string): string | null {
  const board = useTasks.getState().boards[root.replace(/(.)\/+$/, "$1")];
  const task = board?.state?.tasks.find((t) => t.id === taskId);
  return task ? livePane(task) : null;
}

function open(target: NotifyTarget) {
  const ws = useWorkspace.getState();
  const step = notifyStep(target, (id) => !!findPane(ws, id), taskPane);
  if (step.kind === "none") return;
  ws.setModal(null); // settings or another dialog would cover what was asked for
  if (step.kind === "project") return openFromQuick(step.root, step.taskId, false);
  const [project] = findPane(ws, step.paneId)!;
  ws.setActive(project.id);
  ws.focusPane(project.id, step.paneId);
  requestAnimationFrame(() => terminals.focus(step.paneId));
}

/** Listen for notification clicks; returns the cleanup. */
export function installNotifyClicks(): () => void {
  const listener = onAction((event) => {
    const target = event.notification?.extra as NotifyTarget | undefined;
    void showWindow().catch(() => {});
    if (target) open(target);
  }).catch(() => null); // no notification plugin (not running in the app)
  return () => void listener.then((l) => l?.unregister());
}
