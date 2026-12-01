// Usage reserve: how much of the Claude 5-hour / weekly usage limit automation must leave
// alone. Pure functions (no stores, no Tauri) so they can be unit tested: tests/usageBudget.test.ts.
// Times are milliseconds since the epoch.
import { formatReset, usageCurrent, type AccountUsageByWindow, type UsageWindow } from "./accountRotation.ts";

/** Percent of each limit to keep free; 0 = no reserve (automation may use everything). */
export interface UsageReserve {
  session: number;
  weekly: number;
}

export interface BudgetCheck {
  /** automation must not start new agents */
  blocked: boolean;
  /** when the blocking window resets (ms), if known */
  resetAt: number | null;
  /** "5h usage 85% — 20% reserved" */
  reason: string;
  window: UsageWindow | null;
}

const clampPct = (n: number) => (Number.isFinite(n) ? Math.min(100, Math.max(0, Math.round(n))) : 0);
const LABEL: Record<UsageWindow, string> = { session: "5h", weekly: "Weekly" };
/** A reading can't describe a window that has rolled over since: at most this old. */
const MAX_AGE: Record<UsageWindow, number> = { session: 5 * 60 * 60 * 1000, weekly: 7 * 24 * 60 * 60 * 1000 };

/**
 * Is the account over the point where automation should stop? Uses the latest usage warning
 * Claude printed per window; with no current warning nothing is known, so nothing is blocked.
 */
export function checkBudget(reserve: UsageReserve, usage: AccountUsageByWindow | undefined, now: number): BudgetCheck {
  let hit: BudgetCheck | null = null;
  for (const w of ["session", "weekly"] as UsageWindow[]) {
    const keep = clampPct(reserve[w]);
    const u = usage?.[w];
    if (!keep || !u || !usageCurrent(u, now) || u.percent === null || now - u.at > MAX_AGE[w]) continue;
    if (u.percent >= 100 - keep) {
      const seen = u.at ? ` (seen ${formatReset(u.at, now)})` : "";
      const cand: BudgetCheck = {
        blocked: true,
        resetAt: u.resetAt,
        window: w,
        reason: `${LABEL[w]} usage ${u.percent}%${seen} — ${keep}% kept in reserve`,
      };
      // Several windows over budget: wait for the one that resets last.
      if (!hit || (cand.resetAt ?? Infinity) > (hit.resetAt ?? Infinity)) hit = cand;
    }
  }
  return hit ?? { blocked: false, resetAt: null, reason: "", window: null };
}

/** Board value (-1 = use the global one) → effective reserve. */
export function effectiveReserve(board: { session: number; weekly: number }, global: UsageReserve): UsageReserve {
  return {
    session: board.session < 0 ? global.session : board.session,
    weekly: board.weekly < 0 ? global.weekly : board.weekly,
  };
}

/** Board choice ("global" | "on" | "off") → whether to continue after the reset. */
export function effectiveResume(board: string, global: boolean): boolean {
  return board === "on" ? true : board === "off" ? false : global;
}

/** A pause waits at least this long, so a reset time in the past can't spin a timer. */
export const MIN_WAIT = 30_000;
/** Margin after the reset before resuming. */
export const RESET_MARGIN = 60_000;

export function resumeDelay(resetAt: number, now: number): number {
  return Math.max(MIN_WAIT, resetAt - now + RESET_MARGIN);
}
