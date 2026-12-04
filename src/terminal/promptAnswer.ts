// What a keystroke in a Claude pane means for a prompt it is blocked on (T-99). Claude Code often
// sends no new status after you answer a permission prompt or a question until its turn ends, so
// tCon treats your answer as the end of "Needs you" itself. Pure so it can be tested.

export type AnswerEffect = "working" | "idle" | null;

/**
 * The pane state your input implies while the pane is blocked:
 * - Enter (a choice, a typed answer, Submit): `working`.
 * - A lone Esc (cancelled): `idle`.
 * - A digit 1–9 on a permission prompt (picks an option): `working`.
 * - Anything else (arrows, typing, pastes): `null`, you are still choosing.
 */
export function answerEffect(kind: string | null | undefined, data: string): AnswerEffect {
  if (data.includes("\x1b[200~")) return null; // bracketed paste
  if (data === "\x1b") return "idle";
  if (data === "\r" || data === "\n" || data === "\r\n") return "working";
  if (kind === "permission" && /^[1-9]$/.test(data)) return "working";
  return null;
}

/**
 * Bytes xterm sends by itself, not keys you pressed: focus in/out reports, device attribute and
 * cursor position replies, OSC/DCS answers (colors, terminal name).
 */
export function isTerminalReply(data: string): boolean {
  if (data.startsWith("\x1b]") || data.startsWith("\x1bP")) return true;
  if (!data.startsWith("\x1b[")) return false;
  return /^(?:I|O|[?>]?[\d;]*c|\??\d+;\d+R|\?[\d;]*\$y|\d+;\d+;\d+t)$/.test(data.slice(2));
}

/** When you last typed into each pane (not throttled, unlike `markActivity`). */
const lastInput = new Map<string, number>();

export function noteInputAt(paneId: string, at = Date.now()): void {
  lastInput.set(paneId, at);
}

export function lastInputAt(paneId: string): number {
  return lastInput.get(paneId) ?? 0;
}
