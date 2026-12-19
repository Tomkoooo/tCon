// Desktop notifications for Claude session and task-agent events. Settings (settings.json):
//   notifications.claude      "all" (needs you, done, error) | "attention" (needs you, error) | "off"
//   notifications.whenFocused also notify for a visible session while tCon is in the background
//   notifications.tasks       task agents: blocked, finished, queue empty
//   notifications.kind.<kind> false: that task notification is off (src/notifyKinds.ts)
//   notifications.inApp       in-app banner for task agents that need you (works in Focus mode)
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { findPane, isPaneVisible, useWorkspace } from "./store/workspace";
import type { NotifyKind } from "./notifyKinds";
import type { NotifyTarget } from "./notifyOpenLogic";
import { useTheming } from "./theming/store";
import type { ProgramStatus } from "./types";

export const NOTIFY_CLAUDE = "notifications.claude";
export const NOTIFY_BACKGROUND = "notifications.whenFocused";
export const NOTIFY_TASKS = "notifications.tasks";
export const NOTIFY_INAPP = "notifications.inApp";
/** `notifications.kind.<kind>`: false turns one kind of task notification off (see `notifyKinds`). */
export const NOTIFY_KIND_PREFIX = "notifications.kind.";
export type ClaudeNotifyMode = "all" | "attention" | "off";

function setting<T>(key: string, fallback: T): T {
  const v = useTheming.getState().settings[key];
  return (typeof v === typeof fallback ? v : fallback) as T;
}

async function appFocused(): Promise<boolean> {
  try {
    return document.hasFocus() && (await getCurrentWindow().isFocused());
  } catch {
    return document.hasFocus();
  }
}

/** Send one desktop notification (asks for permission the first time). `target`: what a click opens. */
export async function desktopNotify(title: string, body: string, target?: NotifyTarget): Promise<void> {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body, extra: target });
  } catch {
    /* notifications unavailable */
  }
}

/** A Claude pane changed state: notify unless the user is looking at it. */
export async function notifyPaneStatus(paneId: string, status: ProgramStatus): Promise<void> {
  const mode = setting<string>(NOTIFY_CLAUDE, "all") as ClaudeNotifyMode;
  if (mode === "off") return;
  if (mode === "attention" && status.state === "done") return;
  const st = useWorkspace.getState();
  const found = findPane(st, paneId);
  if (!found) return;
  const [project, pane] = found;
  if (isPaneVisible(st, paneId)) {
    // Visible on screen: only worth a notification when tCon itself is in the background.
    if (!setting(NOTIFY_BACKGROUND, true) || (await appFocused())) return;
  }
  const asks: Record<string, string> = {
    permission: "is asking for permission",
    question: "has a question",
    auth: "needs you to sign in",
  };
  const what =
    status.state === "blocked"
      ? (asks[status.kind ?? ""] ?? "needs you")
      : status.state === "done"
        ? "is done"
        : "hit an error";
  await desktopNotify(`${project.name} · ${status.title || pane.title} ${what}`, status.msg || project.rootPath, {
    root: project.rootPath,
    paneId,
  });
}

/** Task-agent events (blocked, finished, queue stopped…). `kind` is a row of `notifyKinds`: the host raises the same kinds for the phone and web app. */
export async function notifyTask(
  kind: NotifyKind,
  title: string,
  body: string,
  target?: NotifyTarget,
  /** the terminal that, if on screen, makes the notification unnecessary */
  paneId?: string | null,
): Promise<void> {
  if (!setting(NOTIFY_TASKS, true) || !setting(`${NOTIFY_KIND_PREFIX}${kind}`, true)) return;
  // An agent's terminal can be hidden (grouped, other tab, panel closed): then tCon being focused
  // doesn't mean you can see it, so notify anyway. Events without a terminal keep the old rule.
  const watching = paneId ? isPaneVisible(useWorkspace.getState(), paneId) : true;
  if (watching && (await appFocused())) return;
  await desktopNotify(title, body, target);
}
