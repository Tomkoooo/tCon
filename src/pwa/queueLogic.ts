// Pure helpers of the phone's queue screen (tests/pwaQueue.test.ts).
import type { BoardState, Task } from "../tasks/types.ts";

/** `order` with `id` moved one place up (-1) or down (+1); unchanged at either end. */
export function moveInQueue(order: string[], id: string, dir: -1 | 1): string[] {
  const i = order.indexOf(id);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= order.length) return order;
  const out = [...order];
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

/** Cards the queue screen offers to add: In Progress and Todo cards that no agent has. */
export function queueCandidates(state: BoardState): Task[] {
  const free = (t: Task) => !["queued", "running", "planning", "blocked"].includes(t.agent);
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  return ["in-progress", "todo"]
    .flatMap((col) => state.columns[col] ?? [])
    .flatMap((id) => byId.get(id) ?? [])
    .filter(free);
}

/** Agents the board counts as at work (the engine also checks that their terminal is alive). */
export const busyAgents = (state: BoardState) =>
  state.tasks.filter((t) => ["running", "blocked", "planning"].includes(t.agent));
