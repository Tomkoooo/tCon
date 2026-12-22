// The decisions behind a board's pinned Claude account (see queueAccount.ts). Pure, so tests run
// them in Node.
import { isLimited, limitedUntil, type AccountLimit } from "../accountRotation.ts";
import { claudeEnvPrefix } from "../shellSyntax.ts";

/** What a launch adds for a pinned board. `pin`: "default", a config dir, or null (not pinned). */
export function pinnedLaunch(pin: string | null, win?: boolean): { prefix: string; env?: Record<string, string> } {
  if (pin === null) return { prefix: "" };
  const dir = pin === "default" ? null : pin;
  // The pane env too, so a usage limit is recorded on this account; the prefix because a shell
  // profile may set its own config dir.
  return { prefix: claudeEnvPrefix(dir, win), env: { CLAUDE_CONFIG_DIR: dir ?? "" } };
}

/** Why the pinned account can't be used at all, or null. `loggedIn` undefined = not checked yet. */
export function pinProblem(label: string, missing: boolean, loggedIn: boolean | undefined): string | null {
  if (missing) return `The pinned Claude account ${label} isn't set up in tCon`;
  if (loggedIn === false) return `The pinned Claude account ${label} is logged out`;
  return null;
}

/** Why the queue of a pinned board waits: it never moves to another account. */
export function pinHold(
  problem: string | null,
  limit: AccountLimit | undefined,
  now: number,
): { reason: string; resetAt: number | null } | null {
  if (problem) return { reason: problem, resetAt: null };
  if (limit && isLimited(limit, now))
    return { reason: "The pinned Claude account hit its usage limit", resetAt: limitedUntil(limit) };
  return null;
}
