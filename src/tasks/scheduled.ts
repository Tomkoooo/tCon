// Scheduled cards: queued tasks that only run inside the board's time window. The rules live in
// crates/tcon-core/src/agent/window.rs; this reads the card key and, on the desktop, carries out
// what the engine says about agents whose window closed.
import type { Task } from "./types";

/** `schedule:` of a card: "window", "paused" (cut off, its session continues) or "" (none). */
export const scheduleOf = (task: Pick<Task, "extra">): string =>
  task.extra
    ?.find(([k]) => k === "schedule")?.[1]
    .replace(/"/g, "")
    .trim() ?? "";

export interface WindowStep {
  action: "warn" | "stop" | "park";
  id: string;
}

export interface WindowDeps {
  tasks: Task[];
  /** ids with a live agent terminal */
  live: string[];
  steps(live: string[]): Promise<WindowStep[]>;
  /** Tell the agent to save (not while it waits on a question). */
  warn(id: string): Promise<void>;
  /** Close the agent's terminal. */
  close(id: string): void;
  park(id: string): Promise<void>;
}

export async function enforceWindow(d: WindowDeps): Promise<boolean> {
  if (!d.tasks.some(scheduleOf)) return false;
  let parked = false;
  for (const step of await d.steps(d.live)) {
    if (step.action === "warn") await d.warn(step.id);
    else {
      if (step.action === "stop") d.close(step.id);
      await d.park(step.id);
      parked = true;
    }
  }
  return parked;
}
