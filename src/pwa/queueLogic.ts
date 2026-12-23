// Pure helpers of the phone's queue screen (tests/pwaQueue.test.ts).
import type { BoardState, Task } from "../tasks/types.ts";
import { PRIORITY_RANK } from "./board.ts";

/** `order` with `id` moved one place up (-1) or down (+1); unchanged at either end. */
export function moveInQueue(order: string[], id: string, dir: -1 | 1): string[] {
  const i = order.indexOf(id);
  const j = i + dir;
  if (i < 0 || j < 0 || j >= order.length) return order;
  const out = [...order];
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

/** May join the queue: as the desktop's `canQueue`. An agent that can continue its session is
 *  resumed from its card instead. */
export function canQueue(t: Task): boolean {
  if (t.status === "done" || ["queued", "running", "planning", "blocked"].includes(t.agent)) return false;
  return !((t.agent === "interrupted" || t.agent === "limited") && t.session);
}

/** Cards that can be added, grouped by column in board order (empty columns left out). */
export function queueCandidates(state: BoardState): { id: string; title: string; tasks: Task[] }[] {
  const byId = new Map(state.tasks.map((t) => [t.id, t]));
  return state.board.columns
    .map(({ id, title }) => ({
      id,
      title,
      tasks: (state.columns[id] ?? []).flatMap((x) => byId.get(x) ?? []).filter(canQueue),
    }))
    .filter((g) => g.tasks.length);
}

/** Todo cards without an agent: what "Queue all Todo" adds. */
export const idleTodo = (state: BoardState): string[] =>
  queueCandidates(state)
    .find((g) => g.id === "todo")
    ?.tasks.map((t) => t.id) ?? [];

/** `queue` with `ids` put in at `position` ("end" | "front" | "priority"), as the engine's
 *  `insert_into_queue` (crates/tcon-core/src/agent/schedule.rs). */
export function insertIntoQueue(state: BoardState, queue: string[], ids: string[], position: string): string[] {
  const rest = queue.filter((id) => !ids.includes(id));
  if (position === "front") return [...ids, ...rest];
  if (position !== "priority") return [...rest, ...ids];
  const prio = new Map(state.tasks.map((t) => [t.id, t.priority]));
  const rank = (id: string) => PRIORITY_RANK[prio.get(id) ?? "none"] ?? PRIORITY_RANK.none;
  for (const id of ids) {
    const at = rest.findIndex((x) => rank(x) > rank(id));
    rest.splice(at < 0 ? rest.length : at, 0, id);
  }
  return rest;
}

/** Agents the board counts as at work (the engine also checks that their terminal is alive). */
export const busyAgents = (state: BoardState) =>
  state.tasks.filter((t) => ["running", "blocked", "planning"].includes(t.agent));
