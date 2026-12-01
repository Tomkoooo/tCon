// Agents set `agent: blocked` when they ask the user something, but often forget to set it back
// to `running` after the answer. tCon watches the agent's pane instead: once a blocked agent's
// pane has been seen waiting (it asked) and then turns `working` again (the user answered), the
// card is unblocked. Pure so it can be tested without the app.

/** Pane states that mean Claude stopped and is waiting for the user. */
const WAITING = new Set(["blocked", "idle", "done"]);

export type UnblockStep = "track" | "seen" | "unblock" | "forget";

/**
 * One step of the unblock watcher for a task.
 * - `forget`: the task isn't blocked or has no live pane; drop what we remembered.
 * - `seen`: the pane is waiting for the user while the file says blocked; remember it.
 * - `unblock`: the pane was seen waiting and is now working again: set `agent: running`.
 * - `track`: nothing to do yet (e.g. the agent wrote `blocked` but is still mid-turn).
 */
export function unblockStep(
  agent: string,
  paneAlive: boolean,
  paneState: string | undefined,
  seenWaiting: boolean,
): UnblockStep {
  if (agent !== "blocked" || !paneAlive) return "forget";
  if (paneState && WAITING.has(paneState)) return "seen";
  if (paneState === "working" && seenWaiting) return "unblock";
  return "track";
}
