// The run queue's start order, as the engine computes it (tcon-core `queue_order`). Pure, shared
// by the desktop's queue and the phone's queue screen.
import { taskStreamKey } from "./landingLogic.ts";
import type { BoardState } from "./types.ts";

/** The board's `runQueue` (queued tasks only), then queued tasks it doesn't list yet (oldest
 *  first). Tasks of approved plan streams are not in it. */
export function queueOrder(state: BoardState): string[] {
  const queued = new Map(state.tasks.filter((t) => t.agent === "queued" && !taskStreamKey(t)).map((t) => [t.id, t]));
  const out = (state.board.runQueue ?? []).filter((id) => queued.has(id));
  const rest = [...queued.values()]
    .filter((t) => !out.includes(t.id))
    .sort((a, b) => a.updated.localeCompare(b.updated));
  return [...out, ...rest.map((t) => t.id)];
}
