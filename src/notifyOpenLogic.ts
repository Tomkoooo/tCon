// Where a click on a desktop notification goes (pure, so it can be tested without the stores).

/** What a notification is about; it travels in the notification's `extra`. */
export type NotifyTarget = {
  /** project folder */
  root?: string;
  /** the terminal that raised it */
  paneId?: string;
  taskId?: string;
};

export type NotifyStep =
  { kind: "pane"; paneId: string } | { kind: "project"; root: string; taskId: string | null } | { kind: "none" };

/** The named terminal or the task's current one; else the project, with the task's card. */
export function notifyStep(
  target: NotifyTarget,
  paneOpen: (paneId: string) => boolean,
  taskPane: (root: string, taskId: string) => string | null,
): NotifyStep {
  const { root, paneId, taskId } = target;
  if (paneId && paneOpen(paneId)) return { kind: "pane", paneId };
  const current = root && taskId ? taskPane(root, taskId) : null;
  if (current && paneOpen(current)) return { kind: "pane", paneId: current };
  return root ? { kind: "project", root, taskId: taskId ?? null } : { kind: "none" };
}
