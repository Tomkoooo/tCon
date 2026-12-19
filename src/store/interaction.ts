// What counts as "you did something in this project" (T-110). The tab bar moves a project under
// "Inactive" once nothing here has happened for a while. Looking at it (opening, switching, focusing)
// and terminal output (redraws, spinners, logs) don't count. Pure so it can be tested.
import { isTerminalReply } from "../terminal/promptAnswer.ts";

export const INACTIVE_AFTER_MS = 30 * 60 * 1000;

/** Terminal input you made: not xterm's own replies, and not mouse movement or scrolling. */
export function isUserTyping(data: string): boolean {
  if (isTerminalReply(data)) return false;
  return !(data.startsWith("\x1b[<") || data.startsWith("\x1b[M"));
}

/** A Claude session started or stopped working. A pane's first status after launch is not a change. */
export function sessionActed(prev: string | undefined, next: string): boolean {
  return prev !== undefined && (prev === "working") !== (next === "working");
}

interface RepoState {
  isRepo: boolean;
  head?: string | null;
  files: unknown[];
}

/** A new commit or checkout, or a different set of changed files, since the last look. */
export function gitActed(prev: RepoState | null | undefined, next: RepoState | null): boolean {
  if (!prev?.isRepo || !next?.isRepo) return false;
  return prev.head !== next.head || JSON.stringify(prev.files) !== JSON.stringify(next.files);
}

/** A session that is working or waiting for you keeps its project listed; everything else ages out. */
export function isProjectIdle(lastInteracted: number, state: string | undefined, now: number): boolean {
  if (state === "working" || state === "blocked") return false;
  return now - lastInteracted > INACTIVE_AFTER_MS;
}
