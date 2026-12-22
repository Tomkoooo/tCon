// The decisions of "Send to host" (`handoff.ts`), kept pure.
import { taskStreamKey } from "./landingLogic.ts";
import { HOST_RUNNER, runnerOf, runsHere } from "./runnerLogic.ts";
import type { Task } from "./types";

const closed = (t: Task) => t.status === "review" || t.status === "done";

/** `ids` and the open cards of their plan streams: a stream moves as a whole. */
export function streamMates(tasks: Task[], ids: string[], me: string): Task[] {
  const keys = new Set(
    tasks
      .filter((t) => ids.includes(t.id))
      .map(taskStreamKey)
      .filter(Boolean),
  );
  return tasks.filter((t) => ids.includes(t.id) || (!closed(t) && keys.has(taskStreamKey(t)) && runsHere(t, me)));
}

/** The queued cards of this computer: what "send the queue" moves. */
export function sendableIds(tasks: Task[], me: string): string[] {
  return tasks
    .filter((t) => t.agent === "queued" && t.status !== "done" && runsHere(t, me) && runnerOf(t) !== HOST_RUNNER)
    .map((t) => t.id);
}

/** May this card be offered "Send to host" here? A card waiting for review or merge is not: queueing
 *  it would have an agent work it again. */
export function canSend(t: Task, me: string): boolean {
  const idle = !t.agent || t.agent === "idle";
  if (t.status === "done" || (t.status === "review" && (idle || t.agent === "done"))) return false;
  return runnerOf(t) !== HOST_RUNNER && (idle || runsHere(t, me));
}

/** What to do after asking live agents to save: keep waiting, send, or give up because one of
 *  them finished its card. `panesGone`: none of their terminals runs any more. */
export function handoffStep(tasks: (Task | undefined)[], panesGone: boolean): "wait" | "send" | "finished" {
  if (tasks.some((t) => t && (closed(t) || t.agent === "done"))) return "finished";
  return panesGone || tasks.every((t) => !t || !t.agent || t.agent === "idle") ? "send" : "wait";
}
