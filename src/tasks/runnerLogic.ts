// Which machine runs a card (the `runner:` key), mirrors crates/tcon-core/src/machine.rs. Pure:
// used by the desktop, the phone app and tests.
import type { Task } from "./types";

/** The runner id of a headless tcon-host. */
export const HOST_RUNNER = "host";

const ACTIVE = new Set(["queued", "planning", "running", "blocked", "interrupted", "limited"]);

export function runnerOf(t: Pick<Task, "extra">): string {
  const v = t.extra?.find(([k]) => k === "runner")?.[1] ?? "";
  return v.trim().replace(/^"|"$/g, "");
}

/** May `me` work this card? An unstamped card is anyone's. */
export function runsHere(t: Pick<Task, "extra">, me: string): boolean {
  const r = runnerOf(t);
  return !r || r === me;
}

/** Queued or being worked on by another machine. */
export function activeElsewhere(t: Pick<Task, "extra" | "agent">, me: string): boolean {
  return !runsHere(t, me) && ACTIVE.has(t.agent);
}

/** "the host", or the computer's name from its id (`name-1a2b`). */
export function describeRunner(runner: string): string {
  if (runner === HOST_RUNNER) return "the host";
  return runner.replace(/-[0-9a-f]{4}$/, "");
}

/** "Host", `here` for this machine (`me`, "" when unknown), else the computer's name. */
export function runnerName(runner: string, me: string, here: string): string {
  if (runner === HOST_RUNNER) return "Host";
  return runner === me ? here : describeRunner(runner);
}

/** The label saying where a card runs or ran, or null: no runner, or nothing happened to it there.
 *  A finished card keeps it as history. */
export function runnerLabel(
  t: Pick<Task, "extra" | "agent" | "status">,
  me: string,
  here: string,
): { text: string; name: string } | null {
  const runner = runnerOf(t);
  const idle = !t.agent || t.agent === "idle";
  if (!runner || (idle && t.status !== "review" && t.status !== "done")) return null;
  const name = runnerName(runner, me, here);
  return { name, text: t.agent === "queued" ? `Queued for ${name}` : name };
}
