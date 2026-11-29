// Review agent: which Review tasks may be integrated, as pure functions (no stores, no I/O) so
// they can be unit tested. The runtime lives in review.ts.
import type { BoardState, Task } from "./types";
import { taskStreamKey } from "./landingLogic.ts";

export const REVIEW_LABEL = "review-agent";
export const VERIFIED_LABEL = "verified";
export const FIX_LABEL = "review-fix";
/** A verified review card whose pull request is open: it stays on the board (status review)
 *  until the pull request is merged or closed, and keeps its tasks claimed meanwhile. */
export const PR_OPEN_LABEL = "pr-open";
/** Auto mode never puts a task into more review cards than this (loop guard). */
export const MAX_AUTO_REVIEWS = 2;

export const isReviewCard = (t: Task) => t.labels.includes(REVIEW_LABEL);
export const isVerified = (t: Task) => isReviewCard(t) && t.labels.includes(VERIFIED_LABEL);
export const isPrOpen = (t: Task) => isReviewCard(t) && t.labels.includes(PR_OPEN_LABEL) && t.status !== "done";

/** Facts tCon writes into a review card's description (one `Key: value` per line). */
export interface ReviewInfo {
  tasks: string[];
  branch: string;
  base: string;
  worktree: string;
}

export function parseReviewInfo(task: Pick<Task, "description" | "branch" | "worktree">): ReviewInfo {
  const get = (k: string) => new RegExp(`^${k}:[ \\t]*(.*)$`, "im").exec(task.description)?.[1].trim() ?? "";
  return {
    tasks: get("Tasks").match(/\bT-\d+\b/g) ?? [],
    branch: get("Integration branch") || task.branch,
    base: get("Base"),
    worktree: get("Worktree") || task.worktree,
  };
}

/** Per task id: how many review cards listed it, and whether one of them was verified. */
export function reviewHistory(state: BoardState): Map<string, { cards: number; verified: boolean; open: boolean }> {
  const out = new Map<string, { cards: number; verified: boolean; open: boolean }>();
  for (const card of state.tasks) {
    if (!isReviewCard(card)) continue;
    for (const id of parseReviewInfo(card).tasks) {
      const h = out.get(id) ?? { cards: 0, verified: false, open: false };
      h.cards++;
      if (isVerified(card)) h.verified = true;
      if (card.status !== "done") h.open = true;
      out.set(id, h);
    }
  }
  return out;
}

/** A task or stream branch: `tcon/T-12` or `tcon/<plan>-<stream>` (not an integration branch). */
export const isWorkBranch = (b: string) => /^tcon\/(T-\d+|[a-z0-9]+-[a-z0-9]+)$/.test(b);

/** Finished with its own work branch; a stream is one branch, integrated once every task of the
 *  stream is finished. */
const integrable = (t: Task, state: BoardState) => {
  if (t.status !== "review" || t.agent !== "done" || !isWorkBranch(t.branch) || isReviewCard(t)) return false;
  const key = taskStreamKey(t);
  const finished = (x: Task) => x.status === "done" || (x.status === "review" && x.agent === "done");
  return !key || state.tasks.filter((x) => taskStreamKey(x) === key).every(finished);
};

/** Review tasks the review agent can pick up: own branch (isolation: worktree), agent finished,
 *  and not part of an open review card (one in progress, waiting for fixes, or with its pull
 *  request still open). With `auto`, also skip tasks a review card already verified (landed or
 *  pull request opened) and tasks that were in MAX_AUTO_REVIEWS cards: re-reviewing them is the
 *  user's call (the Integrate button). */
export function reviewCandidates(state: BoardState, opts: { auto?: boolean } = {}): Task[] {
  const hist = reviewHistory(state);
  return state.tasks.filter((t) => {
    if (!integrable(t, state)) return false;
    const h = hist.get(t.id);
    if (!h) return true;
    if (h.open) return false;
    return !opts.auto || (!h.verified && h.cards < MAX_AUTO_REVIEWS);
  });
}

/** Review tasks auto mode holds back because of the loop guard (not already verified). */
export function reviewCapped(state: BoardState): Task[] {
  const hist = reviewHistory(state);
  return state.tasks.filter((t) => {
    const h = integrable(t, state) ? hist.get(t.id) : undefined;
    return !!h && !h.open && !h.verified && h.cards >= MAX_AUTO_REVIEWS;
  });
}

/** A review card that's still running, waiting for fixes, verified but not landed, or waiting
 *  for its pull request. Auto mode starts no second integration meanwhile. */
export const openReviewCard = (state: BoardState) =>
  state.tasks.some((t) => isReviewCard(t) && t.status !== "done" && t.agent !== "failed");

/** `gh pr view --json state` output → "open" | "merged" | "closed" | null (unknown). */
export function prState(raw: string): "open" | "merged" | "closed" | null {
  const s = raw.trim().toUpperCase();
  return s === "OPEN" ? "open" : s === "MERGED" ? "merged" : s === "CLOSED" ? "closed" : null;
}
