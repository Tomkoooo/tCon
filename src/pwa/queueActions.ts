// What the phone's queue screen asks the host to do when one tap needs several commands.
import { tasksApi } from "../tasks/api";
import { endGoalPatch } from "../tasks/goalLogic";
import { queueOrder } from "../tasks/queueOrder";
import type { BoardState } from "../tasks/types";
import { hostApi } from "./hostApi";
import { busyAgents, insertIntoQueue } from "./queueLogic";

/** Queue the cards and put them at `position`. One `task_update` each, so the host marks them to
 *  run on itself and starts what there is room for. */
export async function enqueue(root: string, ids: string[], position: string): Promise<void> {
  const added: string[] = [];
  try {
    for (const id of ids) {
      await tasksApi.update(root, id, { agent: "queued", schedule: "", log: "Queued for a Claude agent" });
      added.push(id);
    }
  } finally {
    if (added.length) {
      const state = await tasksApi.load(root);
      const order = queueOrder(state);
      const waiting = added.filter((id) => order.includes(id));
      if (waiting.length) await tasksApi.setQueue(root, insertIntoQueue(state, order, waiting, position));
    }
  }
}

/** Stop every running agent of the board. The host starts the next task after each stop, so first
 *  nothing may be left to start: pause the queue (needs the Terminal scope, `canPause`), or else
 *  take the waiting tasks out of it. */
export async function stopAll(root: string, state: BoardState, canPause: boolean): Promise<void> {
  const s = state.board.settings;
  if (canPause) await tasksApi.saveSettings(root, { ...s, paused: true, ...endGoalPatch(s) });
  else if (!s.paused) {
    const waiting = state.tasks.filter((t) => t.agent === "queued" && t.status !== "done");
    if (waiting.length) {
      const patch = { agent: "idle", log: "Removed from the agent queue (stop all)" };
      const { failed } = await tasksApi.bulk(
        root,
        waiting.map((t) => ({ id: t.id, patch })),
      );
      if (failed.length) throw new Error(failed.map(([id, why]) => `${id}: ${why}`).join("; "));
    }
  }
  // Read again: something may have started meanwhile.
  const failed: string[] = [];
  for (const t of busyAgents(await tasksApi.load(root))) {
    await hostApi.stop(root, t.id).catch((e: unknown) => failed.push(`${t.id}: ${String(e)}`));
  }
  if (failed.length) throw new Error(failed.join("; "));
}
