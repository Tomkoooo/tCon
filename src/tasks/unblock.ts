// Agents set `agent: blocked` when they ask the user something, but often forget to set it back
// to `running` after the answer. tCon watches the agent's pane instead: once a stuck card's pane
// has been seen waiting and then works again after you answered, the card goes back to running.
// The same holds for `failed` and `limited` cards you continue by hand in their terminal (those
// also need your input in that pane, so a pane that is only winding down can't flip them).
// Pure so it can be tested without the app.

/** Pane states that mean Claude stopped and is waiting for the user. */
const WAITING = new Set(["blocked", "idle", "done", "error"]);
/** Card states tCon returns to `running` when the agent continues. */
export const STUCK = new Set(["blocked", "failed", "limited"]);

/** What the watcher remembers per card while it is stuck. */
export interface UnblockMemo {
  /** When the pane was first seen waiting. */
  seenAt: number;
  /** It worked after that (the turn may already be over). */
  workedSince: boolean;
}

export type UnblockStep = "track" | "seen" | "unblock" | "forget";

/**
 * One step of the watcher for a card.
 * - `forget`: not stuck, or no live pane; drop the memo.
 * - `seen`: the pane waits for the user; remember when (keep the first time).
 * - `unblock`: it was seen waiting and worked again after your input: set `agent: running`
 *   (also when the turn already ended by the time we look).
 * - `track`: nothing to do yet (e.g. still mid-turn when the agent wrote `blocked`).
 */
export function unblockStep(
  agent: string,
  paneAlive: boolean,
  paneState: string | undefined,
  memo: UnblockMemo | undefined,
  lastInput: number,
  /** The pane state is tCon's guess from your keystroke, not a status Claude sent. */
  assumed = false,
): UnblockStep {
  if (!STUCK.has(agent) || !paneAlive) return "forget";
  // A failed or limited agent only continues because you typed to it.
  const answered = !!memo && (agent === "blocked" || lastInput > memo.seenAt);
  // An Enter may only have answered one of several questions: wait for Claude's own status.
  if (paneState === "working") return memo && answered && !assumed ? "unblock" : "track";
  if (paneState && WAITING.has(paneState)) return memo?.workedSince && answered ? "unblock" : "seen";
  return "track";
}
