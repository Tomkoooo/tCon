// Review agent: which Review tasks may be integrated, as pure functions (no stores, no I/O) so
// they can be unit tested. The runtime lives in review.ts.
import type { BoardState, Task } from "./types";
import { prOf, taskStreamKey } from "./landingLogic.ts";
import { scheduleOf } from "./scheduled.ts";
import { isGoalRun, isLanded, mergeableByShip } from "./goalLogic.ts";

export const REVIEW_LABEL = "review-agent";
export const VERIFIED_LABEL = "verified";
export const FIX_LABEL = "review-fix";
/** A verified review card whose pull request is open: it stays on the board (status review)
 *  until the pull request is merged or closed, and keeps its tasks claimed meanwhile. */
export const PR_OPEN_LABEL = "pr-open";
/** The ship agent's card carries this next to REVIEW_LABEL. */
export const SHIP_LABEL = "ship-agent";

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
  // Already on the base branch: a goal run's ship agent checks it there.
  if (isLanded(t)) return false;
  const key = taskStreamKey(t);
  const finished = (x: Task) => x.status === "done" || (x.status === "review" && x.agent === "done");
  return !key || state.tasks.filter((x) => taskStreamKey(x) === key).every(finished);
};

/** Review tasks the review agent can pick up: own branch (isolation: worktree), agent finished,
 *  and not part of an open review card (one in progress, waiting for fixes, or with its pull
 *  request still open). With `auto`, also skip tasks a review card already verified (landed or
 *  pull request opened) and tasks that were in `reviewRounds` cards: re-reviewing them is the
 *  user's call (the Integrate button). */
export function reviewCandidates(state: BoardState, opts: { auto?: boolean } = {}): Task[] {
  const hist = reviewHistory(state);
  return state.tasks.filter((t) => {
    if (!integrable(t, state)) return false;
    const h = hist.get(t.id);
    if (!h) return true;
    if (h.open) return false;
    return !opts.auto || (!h.verified && h.cards < state.board.settings.reviewRounds);
  });
}

/** Review tasks auto mode holds back because of the loop guard (not already verified). */
export function reviewCapped(state: BoardState): Task[] {
  const hist = reviewHistory(state);
  return state.tasks.filter((t) => {
    const h = integrable(t, state) ? hist.get(t.id) : undefined;
    return !!h && !h.open && !h.verified && h.cards >= state.board.settings.reviewRounds;
  });
}

/** The review card that holds the next integration back: still running, waiting for fixes,
 *  verified but not landed, or waiting for its pull request. */
const holdingCard = (state: BoardState) =>
  state.tasks.find(
    (t) =>
      isReviewCard(t) &&
      t.status !== "done" &&
      t.agent !== "failed" &&
      // A goal run that may merge keeps integrating; its ship agent merges them all.
      !mergeableByShip(t, state.board.settings),
  );

/** Auto mode starts no second integration meanwhile. */
export const openReviewCard = (state: BoardState) => !!holdingCard(state);

/** `reviewRound:` in a task file: how often the review agent sent it back. */
export const reviewRound = (t: Pick<Task, "extra">) =>
  Number.parseInt(t.extra.find(([k]) => k === "reviewRound")?.[1].replace(/"/g, "") ?? "", 10) || 0;

const PENDING = ["queued", "running", "interrupted", "limited"];

/** An agent is still working on something that may reach Review. */
export const workPending = (state: BoardState) =>
  state.tasks.some((t) => !isReviewCard(t) && t.status !== "done" && PENDING.includes(t.agent));

/** Whether a task still keeps the ship agent from starting. */
function holdsShip(t: Task, state: BoardState): boolean {
  const s = state.board.settings;
  if (isReviewCard(t)) return false;
  if (t.status === "in-progress") return true;
  if (t.status === "review") {
    if (!isGoalRun(s)) return true;
    // Without a branch of its own there is nothing to land.
    return !(isLanded(t) || mergeableByShip(t, s) || (t.agent === "done" && !isWorkBranch(t.branch)));
  }
  // Failed review too often: the run can't reach its goal without the user.
  return t.status === "todo" && isGoalRun(s) && (t.agent === "blocked" || t.agent === "failed");
}

/** Every card reached its target: nothing in progress, in review or still being worked on. */
export const shipReady = (state: BoardState) =>
  !openReviewCard(state) && !workPending(state) && !state.tasks.some((t) => holdsShip(t, state));

/** Tasks the one final review waits for: queued or being worked on. Blocked, failed and idle
 *  cards don't hold it back, nor do queued cards that only run in the board's time window. */
export const reviewWaitsFor = (state: BoardState): string[] =>
  state.tasks
    .filter(
      (t) =>
        !isReviewCard(t) &&
        t.status !== "done" &&
        PENDING.includes(t.agent) &&
        !(t.agent === "queued" && scheduleOf(t)),
    )
    .map((t) => t.id);

// ---------------- where the review stands, in words ----------------
// Mirrored in crates/tcon-core/src/agent/review_stage.rs (the `review_status` tool).

const prName = (url: string) => {
  const n = /\/pull\/(\d+)/.exec(url)?.[1];
  return n ? `PR #${n}` : "the pull request";
};

const list = (ids: string[]) => {
  if (ids.length > 3) return `${ids.slice(0, 3).join(", ")} and ${ids.length - 3} more`;
  return ids.length > 1 ? `${ids.slice(0, -1).join(", ")} and ${ids[ids.length - 1]}` : (ids[0] ?? "");
};

const finalWhen = (waits: string[]) =>
  waits.length
    ? `Final review starts when ${list(waits)} ${waits.length === 1 ? "finishes" : "finish"}`
    : "Final review starts shortly";

/** A review (or ship) card's own stage. */
function cardStage(card: Task): string {
  const pr = prOf(card);
  if (pr) return `Waiting for ${prName(pr)} to merge`;
  if (card.agent === "failed") return "Failed: move it to Done so its tasks can be reviewed again";
  if (card.agent === "blocked") return "Needs your answer";
  if (card.agent === "waiting") return `Waiting for fixes (${list(card.depends)})`;
  if (card.agent === "interrupted") return "Interrupted: resume it to continue";
  if (card.agent === "limited") return "Paused by a usage limit";
  if (isVerified(card) && card.agent === "done") return "Verified, landing";
  const ids = parseReviewInfo(card).tasks;
  return ids.length ? `Reviewing ${list(ids)}` : "Reviewing";
}

/** One line for a card: what the review process is doing with it. "" when there is nothing to say. */
export function reviewStage(state: BoardState, t: Task): string {
  if (t.status === "done") return "";
  if (isReviewCard(t)) return cardStage(t);
  if (t.status !== "review") return "";
  const mine = state.tasks.find(
    (c) =>
      isReviewCard(c) && c.status !== "done" && (parseReviewInfo(c).tasks.includes(t.id) || c.depends.includes(t.id)),
  );
  if (mine) {
    const pr = prOf(mine);
    if (pr) return `In ${prName(pr)} (${mine.id}), waiting for merge`;
    const busy = ["running", "queued"].includes(mine.agent) && !isVerified(mine);
    return busy ? `In review by ${mine.id}` : `${mine.id}: ${cardStage(mine)}`;
  }
  if (isLanded(t))
    return isGoalRun(state.board.settings)
      ? "Landed: the ship agent still checks the goal"
      : "Landed: move it to Done once you have checked it";
  if (prOf(t)) return `In ${prName(prOf(t))}, waiting for merge`;
  if (t.agent !== "done") return "";
  if (!isWorkBranch(t.branch)) return "No tcon/ branch: the review agent doesn't pick it up";
  const key = taskStreamKey(t);
  const unfinished = key
    ? state.tasks
        .filter(
          (x) => taskStreamKey(x) === key && x.status !== "done" && !(x.status === "review" && x.agent === "done"),
        )
        .map((x) => x.id)
    : [];
  if (unfinished.length) return `Waits for ${list(unfinished)} of its stream to finish`;
  const s = state.board.settings;
  const h = reviewHistory(state).get(t.id);
  if (h?.verified) return "Already verified by a review: use Integrate to review it again";
  if (h && h.cards >= s.reviewRounds) return `Review limit reached (${h.cards}×): use Integrate to try again`;
  if (s.reviewMode !== "auto" && !s.reviewRun)
    return s.reviewMode === "off" ? "Review agent is off" : "Not reviewed automatically: Integrate it or Start review";
  if (s.paused) return "Review is paused with the board";
  const other = holdingCard(state);
  if (other) return `Held until ${other.id} closes (${cardStage(other)})`;
  return finalWhen(reviewWaitsFor(state));
}

/** One line for the whole board (top of the Review column). */
export function reviewSummary(state: BoardState): string {
  const s = state.board.settings;
  const open = holdingCard(state);
  const due = reviewCandidates(state, { auto: true });
  const auto = s.reviewMode === "auto" || s.reviewRun;
  if (open) return `${open.id}: ${cardStage(open)}${auto && due.length ? ". The next review waits for it" : ""}`;
  if (!auto || !due.length) return "";
  if (s.paused) return "Review is paused with the board";
  const out = state.tasks
    .filter((t) => !isReviewCard(t) && t.status !== "done" && (t.agent === "blocked" || t.agent === "failed"))
    .map((t) => `${t.id} (${t.agent})`);
  return `${finalWhen(reviewWaitsFor(state))}${out.length ? `. Left out: ${list(out)}` : ""}`;
}

/** `gh pr view --json state` output → "open" | "merged" | "closed" | null (unknown). */
export function prState(raw: string): "open" | "merged" | "closed" | null {
  const s = raw.trim().toUpperCase();
  return s === "OPEN" ? "open" : s === "MERGED" ? "merged" : s === "CLOSED" ? "closed" : null;
}
