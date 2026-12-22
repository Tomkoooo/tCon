// Review agent: integrates the branches of tasks that reached Review (isolation: worktree),
// verifies them, asks for fixes when something fails, waits for the fixes and then lands the
// result (pull request, or a push to the base branch).
//
// The pieces: tCon prepares the integration worktree (Rust: agent_worktree.rs), a Claude agent
// verifies it and creates fix tasks, and tCon starts the fixes, wakes the agent when they arrive
// and lands the verified result. The agent itself never pushes.
import { endGoalPatch, goalDone, isGoalRun, outOfRounds, reviewClause } from "./goalLogic";
import { tasksApi } from "./api";
import { launchCustomAgent, livePane, projectForRoot, resumeAgent, enqueue } from "./agent";
import { fixesBackPrompt, reviewPrompt } from "./prompts";
import { onBoardLoaded, taskById, useTasks } from "./store";
import { removeTaskWorktree } from "./worktree";
import { prOf } from "./landingLogic";
import { notifyTask } from "../notify";
import { isRemotePath } from "../remote/paths";
import { loadMachine, myRunner } from "./machine";
import { runnerOf, runsHere } from "./runnerLogic.ts";
import type { BoardSettings, BoardState, Task } from "./types";
import {
  FIX_LABEL,
  REVIEW_LABEL,
  SHIP_LABEL,
  VERIFIED_LABEL,
  isPrOpen,
  isReviewCard,
  isVerified,
  openReviewCard,
  parseReviewInfo,
  isWorkBranch,
  reviewCandidates,
  reviewCapped,
  reviewRound,
  reviewWaitsFor,
  shipReady,
  workPending,
  type ReviewInfo,
} from "./reviewSelect";
import { cleanShipped, startShip } from "./ship";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const note = (text: string, error = false) => useTasks.getState().setNotice(text, error);

export {
  FIX_LABEL,
  PR_OPEN_LABEL,
  REVIEW_LABEL,
  VERIFIED_LABEL,
  isPrOpen,
  isReviewCard,
  isVerified,
  isWorkBranch,
  openReviewCard,
  parseReviewInfo,
  reviewCandidates,
  reviewCapped,
} from "./reviewSelect";
export type { ReviewInfo } from "./reviewSelect";

const stampNow = () => new Date().toISOString().replace(/\D/g, "").slice(0, 14);

export function buildReviewPrompt(
  card: Task,
  root: string,
  info: ReviewInfo,
  tasks: Task[],
  conflicts: [string, string][],
  s: BoardSettings,
): string {
  return reviewPrompt({
    cardId: card.id,
    root,
    worktree: info.worktree,
    branch: info.branch,
    base: info.base,
    tasks: tasks.map((t) => ({ id: t.id, title: t.title, branch: t.branch })),
    conflicts,
    autoFix: s.reviewAutoFix || s.reviewRun,
    rounds: s.reviewRounds,
    target: s.reviewTarget,
    fixLabel: FIX_LABEL,
    verifiedLabel: VERIFIED_LABEL,
    goalClause: reviewClause(s),
  });
}

const starting = new Set<string>();

/** Integrate the given Review tasks and start a review agent on the result. */
export async function startReview(root: string, ids: string[], final = false): Promise<boolean> {
  root = trim(root);
  if (starting.has(root)) return false;
  starting.add(root);
  try {
    await useTasks.getState().load(root);
    const state = useTasks.getState().boards[root]?.state;
    if (!state || !projectForRoot(root)) return false;
    const tasks = ids
      .map((id) => state.tasks.find((t) => t.id === id))
      .filter((t): t is Task => !!t && t.status === "review" && isWorkBranch(t.branch) && !isReviewCard(t));
    if (!tasks.length) {
      note(
        "Nothing to integrate: the review agent works on Review cards that have their own tcon/ branch (a stream or a task worktree).",
        true,
      );
      return false;
    }
    const s = state.board.settings;
    let info;
    try {
      info = await tasksApi.integratePrepare(root, [...new Set(tasks.map((t) => t.branch))], stampNow());
    } catch (e) {
      note(`Couldn't prepare the integration: ${e}`, true);
      return false;
    }
    const merged = tasks.filter((t) => info.merged.includes(t.branch));
    const lines = [
      `Review agent card, created by tCon. Integrates tasks that reached Review, verifies them and lands the result (${s.reviewTarget === "push-main" ? `push to ${info.base}` : "pull request"}).`,
      "",
      `Tasks: ${tasks.map((t) => t.id).join(", ")}`,
      `Integration branch: ${info.branch}`,
      `Base: ${info.base}`,
      `Worktree: ${info.path}`,
      `Merged: ${merged.map((t) => t.branch).join(", ") || "none"}`,
      ...(info.conflicts.length ? [`Conflicts: ${info.conflicts.map(([b]) => b).join(", ")}`] : []),
    ];
    const title = `${final ? "Final review:" : "Review: integrate"} ${tasks.map((t) => t.id).join(", ")}`;
    const card = await useTasks.getState().create(root, title, lines.join("\n"), "in-progress");
    if (!card) return false;
    // Top of In Progress, where the running review is looked for.
    await useTasks.getState().move(root, card.id, "in-progress", 0);
    await useTasks
      .getState()
      .update(root, card.id, { labels: [REVIEW_LABEL], worktree: info.path, branch: info.branch, priority: "high" });
    for (const t of tasks)
      await useTasks
        .getState()
        .update(root, t.id, { log: `Picked up by review agent ${card.id} (integration ${info.branch})` });
    const fresh = taskById(root, card.id) ?? card;
    const prompt = buildReviewPrompt(fresh, root, parseReviewInfo(fresh), tasks, info.conflicts, s);
    const ok = await launchCustomAgent(
      root,
      fresh,
      info.path,
      prompt,
      `Review agent started for ${tasks.map((t) => t.id).join(", ")}`,
    );
    if (!ok)
      await useTasks.getState().update(root, card.id, { agent: "failed", log: "Couldn't start the review agent" });
    else note(`Review agent ${card.id} started for ${tasks.length} task${tasks.length === 1 ? "" : "s"}.`);
    return ok;
  } finally {
    starting.delete(root);
  }
}

const landing = new Set<string>();

/** Land a verified review card: pull request or push to the base branch (the board's
 *  `reviewTarget`), then close the integrated tasks. Never forces anything. */
export async function landReview(root: string, id: string): Promise<boolean> {
  root = trim(root);
  const key = `${root}::${id}`;
  if (landing.has(key)) return false;
  landing.add(key);
  try {
    const state = useTasks.getState().boards[root]?.state;
    const card = state && taskById(root, id);
    // Already landed as a pull request that hasn't merged yet: nothing to do.
    if (!state || !card || !isVerified(card) || isPrOpen(card) || prOf(card)) return false;
    const info = parseReviewInfo(card);
    const target = state.board.settings.reviewTarget;
    let msg: string;
    try {
      msg = await tasksApi.integrateLand(root, info.branch, target, card.title);
    } catch (e) {
      await useTasks.getState().update(root, id, { agent: "blocked", log: `Landing failed: ${e}` });
      note(`${id}: landing failed — ${e}`, true);
      void notifyTask("landFailed", `${projectForRoot(root)?.name ?? root} · ${id} couldn't land`, String(e), {
        root,
        taskId: id,
      });
      return false;
    }
    // The integrated tasks plus the fix tasks the review agent merged in.
    const sources = [...new Set([...info.tasks, ...card.depends])]
      .map((tid) => taskById(root, tid))
      .filter((t): t is Task => !!t && t.id !== id);
    if (target === "push-main") {
      // A goal run keeps landed tasks in Review until its ship agent confirms the criteria.
      const landed = isGoalRun(state.board.settings) ? id : "";
      await finishTasks(root, sources, info, `Integrated and pushed by review agent ${id}`, landed);
      await useTasks
        .getState()
        .update(root, id, { status: "done", agent: "done", worktree: "", log: `Landed — ${msg}` });
    } else {
      // tCon watches the pull request (landing.ts): when it merges, the cards move to Done and
      // their worktrees and branches are removed; when it's closed, they're blocked. The card stays
      // in Review meanwhile, so its tasks stay claimed and auto mode doesn't integrate them again (T-78).
      const pr = /^https:\/\//.test(msg) ? msg : "";
      for (const t of sources)
        await useTasks
          .getState()
          .update(root, t.id, { pr, log: `Pull request from review agent ${id}: ${msg || "opened"}` });
      await useTasks.getState().update(root, id, {
        pr,
        status: pr ? "review" : "done",
        agent: pr ? "waiting" : "done",
        log: pr
          ? `Pull request opened — ${msg}. Waiting for it to merge; tCon cleans up afterwards.`
          : `Pull request opened — ${msg || "see GitHub"}`,
      });
      void warnAboutCi(root);
    }
    const s = useTasks.getState().boards[root]?.state?.board.settings;
    if (s?.shipAfterReview && !card.labels.includes(SHIP_LABEL))
      await useTasks.getState().saveSettings(root, { shipRequested: true });
    note(`${id}: ${msg || "landed"}`);
    return true;
  } finally {
    landing.delete(key);
  }
}

/** Close the integrated tasks of a landed card: Done, worktrees removed. A stream's cards share
 *  one worktree and branch: it is removed once. Removal refuses unmerged branches. */
async function finishTasks(root: string, tasks: Task[], info: ReviewInfo, log: string, landed = "") {
  const removedBranches = new Set<string>();
  for (const t of tasks) {
    await useTasks.getState().update(root, t.id, landed ? { landed, log } : { status: "done", log });
    if (/^tcon\//.test(t.branch) && !removedBranches.has(t.branch)) {
      removedBranches.add(t.branch);
      await removeTaskWorktree(root, taskById(root, t.id) ?? t);
    }
  }
  if (info.worktree) await tasksApi.worktreeRemove(root, info.worktree, info.branch, false).catch(() => undefined);
}

const ciWarned = new Set<string>();

/** Once per project and session: warn when its CI runs on pushes to every branch. */
async function warnAboutCi(root: string) {
  if (ciWarned.has(root)) return;
  ciWarned.add(root);
  const w = await tasksApi.ciWarning(root).catch(() => null);
  if (w) note(w, true);
}

const resuming = new Set<string>();

/** A review card waiting for fixes continues once every task it depends on is back in Review. */
async function wakeWaiting(root: string, state: BoardState) {
  for (const card of state.tasks) {
    // A card waiting for its pull request is handled by landing.ts.
    if (!isReviewCard(card) || card.agent !== "waiting" || livePane(card) || prOf(card)) continue;
    const deps = card.depends.map((d) => state.tasks.find((t) => t.id === d));
    if (!deps.length || deps.some((d) => !d || !["review", "done"].includes(d.status) || d.agent === "running"))
      continue;
    const key = `${root}::${card.id}`;
    if (resuming.has(key)) continue;
    resuming.add(key);
    try {
      const prompt = fixesBackPrompt(
        card.id,
        root,
        deps.map((d) => d!.id),
        deps.map((d) => d!.branch).filter(Boolean),
        card.labels.includes(SHIP_LABEL),
      );
      await resumeAgent(root, card.id, "Fixes arrived", prompt);
    } finally {
      resuming.delete(key);
    }
  }
}

const finishing = new Set<string>();

/** The ship agent confirmed the goal: close the run's cards and end the run. */
async function finishGoal(root: string) {
  if (finishing.has(root)) return;
  finishing.add(root);
  try {
    const state = useTasks.getState().boards[root]?.state;
    const done = state && goalDone(state);
    if (!state || !done) return;
    for (const t of done.close) {
      const log = `Goal met, confirmed by ship agent ${done.card.id}`;
      await useTasks.getState().update(root, t.id, { status: "done", agent: "done", log });
      // Refuses unmerged or dirty work, which then stays.
      if (/^tcon\//.test(t.branch) && t.worktree) await removeTaskWorktree(root, t).catch(() => undefined);
    }
    await useTasks.getState().saveSettings(root, endGoalPatch(state.board.settings));
    const name = projectForRoot(root)?.name ?? root;
    note(`Goal met: ${done.close.map((t) => t.id).join(", ") || "no cards"} moved to Done.`);
    void notifyTask("prMerged", `${name} · goal met`, `Confirmed by ship agent ${done.card.id}.`, { root });
  } finally {
    finishing.delete(root);
  }
}

const autoTimers = new Map<string, number>();
const warned = new Set<string>();

/** Tell the user once per task when the loop guard keeps auto mode from integrating it again. */
function warnCapped(root: string, state: BoardState) {
  const fresh = reviewCapped(state).filter((t) => !warned.has(`${root}::${t.id}`));
  if (!fresh.length) return;
  fresh.forEach((t) => warned.add(`${root}::${t.id}`));
  const ids = fresh.map((t) => t.id).join(", ");
  note(
    `${ids}: already reviewed ${state.board.settings.reviewRounds}× without landing — auto review skips ${fresh.length === 1 ? "it" : "them"}. Use Integrate to try again.`,
    true,
  );
}
let installed = false;

/** Fix and put-back tasks that entered Todo: queue them; past the round limit, block them. */
function queueFixes(root: string, prev: BoardState, next: BoardState) {
  const s = next.board.settings;
  if (!s.reviewAutoFix && !s.reviewRun) return;
  const runStarted = s.reviewRun && !prev.board.settings.reviewRun;
  const before = new Map(prev.tasks.map((t) => [t.id, t.status]));
  // A goal run's ship agent gets `reviewRounds` tries; then it and its fix tasks wait for you.
  const spent = outOfRounds(next);
  if (spent && spent.agent !== "blocked")
    void useTasks.getState().update(root, spent.id, {
      agent: "blocked",
      log: `Blocked — the goal is still not met after ${s.reviewRounds} rounds of fixes`,
    });
  const isOut = (t: Task) => !!spent?.depends.includes(t.id);
  const due = next.tasks.filter(
    (t) =>
      t.labels.includes(FIX_LABEL) &&
      t.status === "todo" &&
      (runStarted || before.get(t.id) !== "todo") &&
      (t.agent === "idle" || !t.agent),
  );
  const capped = (t: Task) => isOut(t) || reviewRound(t) >= s.reviewRounds;
  for (const t of due.filter(capped))
    void useTasks.getState().update(root, t.id, {
      agent: "blocked",
      log: isOut(t)
        ? "Blocked — the run used up its rounds of fixes"
        : `Blocked — failed review ${reviewRound(t)} times; start it by hand to try again`,
    });
  const ids = due.filter((t) => !capped(t)).map((t) => t.id);
  if (ids.length) void enqueue(root, ids);
}

/** Lands verified work and starts the next review agent (mode "auto" or a review run). */
function driveReview(root: string, prev: BoardState | null | undefined, next: BoardState) {
  const s = next.board.settings;
  for (const t of next.tasks)
    if (runsHere(t, myRunner(root)) && isVerified(t) && !isPrOpen(t) && t.agent === "done" && t.status !== "done")
      void landReview(root, t.id);
  if ((!prev && !s.reviewRun) || openReviewCard(next) || s.paused) return;
  warnCapped(root, next);
  if (!reviewCandidates(next, { auto: true }).length) {
    // A goal run only ends when the goal is met or the user stops it.
    if (s.reviewRun && !isGoalRun(s) && !workPending(next))
      void useTasks.getState().saveSettings(root, { reviewRun: false });
    return;
  }
  // One final review: nothing starts while tasks are still queued or being worked on.
  if (reviewWaitsFor(next).length) return void window.clearTimeout(autoTimers.get(root));
  // A short pause so tasks finishing together share one integration; none for "Start review".
  const delay = s.reviewRun && !prev?.board.settings.reviewRun ? 0 : 20000;
  window.clearTimeout(autoTimers.get(root));
  autoTimers.set(
    root,
    window.setTimeout(() => {
      const st = useTasks.getState().boards[root]?.state;
      if (!st || openReviewCard(st) || reviewWaitsFor(st).length) return;
      if (st.board.settings.reviewMode !== "auto" && !st.board.settings.reviewRun) return;
      const ids = reviewCandidates(st, { auto: true }).map((t) => t.id);
      if (ids.length) void startReview(root, ids, true);
    }, delay),
  );
}

/** Hooks into the board: starts fixes, wakes waiting review agents, lands verified work, starts
 *  review agents (mode "auto" or a review run) and the ship agent. Call once (TasksHost). */
export function installReviewRuntime(): () => void {
  if (installed) return () => {};
  installed = true;
  const off = onBoardLoaded((root, prev, next) => {
    // A host drives the review of its own projects.
    if (!projectForRoot(root) || isRemotePath(root)) return;
    void loadMachine(root).then((machine) => drive(root, prev, next, machine?.automation !== false));
  });
  /** `auto`: the board's automation runs on this machine (`autoRunner`). */
  const drive = (root: string, prev: BoardState | null, next: BoardState, auto: boolean) => {
    const s = next.board.settings;
    const me = myRunner(root);
    // A verified card is landed by the machine that reviewed it (it has the worktree).
    const landsHere = (t: Task) => (runnerOf(t) ? runnerOf(t) === me : auto);
    if (auto && prev) queueFixes(root, prev, next);
    void wakeWaiting(root, next);
    void cleanShipped(root, next);
    // A ship agent was asked for explicitly: its verified fixes land in any mode.
    for (const t of next.tasks)
      if (t.labels.includes(SHIP_LABEL) && landsHere(t) && isVerified(t) && !isPrOpen(t))
        if (t.agent === "done" && t.status !== "done") void landReview(root, t.id);
    if (!auto) {
      // Another machine reviews; what was reviewed here still lands here.
      for (const t of next.tasks)
        if (landsHere(t) && isVerified(t) && !isPrOpen(t) && t.agent === "done" && t.status !== "done")
          void landReview(root, t.id);
    } else if (goalDone(next)) void finishGoal(root);
    else if (s.shipRequested && !s.paused && shipReady(next)) void startShip(root);
    else if (s.reviewMode === "auto" || s.reviewRun) driveReview(root, prev, next);
  };
  return () => {
    installed = false;
    off();
    autoTimers.forEach((t) => window.clearTimeout(t));
  };
}
