// Review agent: integrates the branches of tasks that reached Review (isolation: worktree),
// verifies them, asks for fixes when something fails, waits for the fixes and then lands the
// result (pull request, or a push to the base branch).
//
// The pieces: tCon prepares the integration worktree (Rust: agent_worktree.rs), a Claude agent
// verifies it and creates fix tasks, and tCon starts the fixes, wakes the agent when they arrive
// and lands the verified result. The agent itself never pushes.
import { tasksApi } from "./api";
import { launchCustomAgent, livePane, projectForRoot, resumeAgent, enqueue } from "./agent";
import { onBoardLoaded, taskById, useTasks } from "./store";
import { removeTaskWorktree } from "./worktree";
import { notifyTask } from "../notify";
import type { BoardSettings, BoardState, Task } from "./types";
import {
  FIX_LABEL, MAX_AUTO_REVIEWS, PR_OPEN_LABEL, REVIEW_LABEL, VERIFIED_LABEL, isPrOpen, isReviewCard, isVerified, openReviewCard, parseReviewInfo, prState,
  reviewCandidates, reviewCapped, type ReviewInfo,
} from "./reviewSelect";

const trim = (p: string) => (p.length > 1 ? p.replace(/\/+$/, "") : p);
const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();
const note = (text: string, error = false) => useTasks.getState().setNotice(text, error);

export {
  FIX_LABEL, MAX_AUTO_REVIEWS, PR_OPEN_LABEL, REVIEW_LABEL, VERIFIED_LABEL,
  isPrOpen, isReviewCard, isVerified, openReviewCard, parseReviewInfo, reviewCandidates, reviewCapped,
} from "./reviewSelect";
export type { ReviewInfo } from "./reviewSelect";

const stampNow = () => new Date().toISOString().replace(/\D/g, "").slice(0, 14);

export function buildReviewPrompt(card: Task, root: string, info: ReviewInfo, tasks: Task[], conflicts: [string, string][], s: Pick<BoardSettings, "reviewAutoFix" | "reviewTarget">): string {
  root = trim(root);
  const list = tasks.map((t) => `${t.id} ("${oneLine(t.title)}", branch ${t.branch})`).join("; ");
  const conflictText = conflicts.length
    ? `These branches conflicted and are NOT merged yet: ${conflicts.map(([b, e]) => `${b} (${oneLine(e).slice(0, 160)})`).join("; ")}. Resolve small conflicts yourself in the integration worktree (git merge, fix, commit); for a conflict that needs the task's author, create a fix task.`
    : "All branches merged cleanly.";
  return oneLine(`
    You are the tCon review agent, card ${card.id}. Your job: verify and integrate the work of these tasks that reached Review: ${list}.
    You are in the integration worktree ${info.worktree} on branch ${info.branch} (made from ${info.base}); tCon already merged the task branches into it. ${conflictText}
    Your card is ${root}/.tcon/tasks/${card.id}.md (the task file is NOT in this worktree: edit it at that absolute path); the protocol is ${root}/.tcon/PROTOCOL.md, see its "Review agent" section.
    Steps: 1) Review each task's diff against ${info.base} (git diff ${info.base}...<branch>) and its ## Verification for obvious problems, leftovers, secrets or unrelated changes.
    2) Run the project's checks on the integrated branch (tests, typecheck, linter, build; see CLAUDE.md, package.json, Cargo.toml, CI config) and record what you ran under ## Verification of your card, and a short result in each task's ## Progress log.
    3) If something fails and a small, certain fix in the integration worktree is enough, commit it there ("${card.id}: …"). Otherwise create one fix task per problem: a new .tcon/tasks/T-<next free number>.md with status: todo, agent: idle, labels: [${FIX_LABEL}], a description naming the exact failure, the integration branch and the files, and a "Files: …" line in its ## Plan.
    To reuse the original task instead, put it back: set its status: todo, agent: idle, append the failure to its ## Progress log and ## Plan (never rewrite its description); it keeps its branch and worktree.
    ${s.reviewAutoFix ? "tCon starts the fix tasks automatically." : "The user starts the fix tasks (they stay in Todo)."}
    Then set your own card to agent: waiting, status: in-progress, add depends: [the fix task ids and put-back task ids] to its frontmatter, log "Waiting for fixes: …" and stop. tCon wakes you when they are all back in Review; then merge their branches into the integration branch (git merge --no-ff <branch>), rerun the checks and continue from step 2.
    4) When everything passes: write a summary to ${root}/.tcon/reviews/${card.id}.md (tasks, merged branches, commands run and results), add the label "${VERIFIED_LABEL}" to your card's labels, set status: review and agent: done and log "Verified — ready to land (${s.reviewTarget === "push-main" ? "push to base" : "pull request"})".
    Never push, never force anything, never touch the task branches except by merging them into the integration branch, never commit secrets or keys, and don't change the main checkout.
    If you need a decision from me, set agent: blocked, log the question, and ask me here.
  `);
}

const starting = new Set<string>();

/** Integrate the given Review tasks and start a review agent on the result. */
export async function startReview(root: string, ids: string[]): Promise<boolean> {
  root = trim(root);
  if (starting.has(root)) return false;
  starting.add(root);
  try {
    await useTasks.getState().load(root);
    const state = useTasks.getState().boards[root]?.state;
    if (!state || !projectForRoot(root)) return false;
    const tasks = ids
      .map((id) => state.tasks.find((t) => t.id === id))
      .filter((t): t is Task => !!t && t.status === "review" && /^tcon\/T-\d+$/.test(t.branch) && !isReviewCard(t));
    if (!tasks.length) {
      note("Nothing to integrate: the review agent works on Review cards that have a tcon/T-n branch (isolation: Worktree per task).", true);
      return false;
    }
    const s = state.board.settings;
    let info;
    try {
      info = await tasksApi.integratePrepare(root, tasks.map((t) => t.branch), stampNow());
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
    const title = `Review: integrate ${tasks.map((t) => t.id).join(", ")}`;
    const card = await useTasks.getState().create(root, title, lines.join("\n"), "in-progress");
    if (!card) return false;
    await useTasks.getState().update(root, card.id, { labels: [REVIEW_LABEL], worktree: info.path, branch: info.branch, priority: "high" });
    for (const t of tasks) await useTasks.getState().update(root, t.id, { log: `Picked up by review agent ${card.id} (integration ${info.branch})` });
    const fresh = taskById(root, card.id) ?? card;
    const prompt = buildReviewPrompt(fresh, root, parseReviewInfo(fresh), tasks, info.conflicts, s);
    const ok = await launchCustomAgent(root, fresh, info.path, prompt, `Review agent started for ${tasks.map((t) => t.id).join(", ")}`);
    if (!ok) await useTasks.getState().update(root, card.id, { agent: "failed", log: "Couldn't start the review agent" });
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
    if (!state || !card || !isVerified(card) || isPrOpen(card)) return false;
    const info = parseReviewInfo(card);
    const target = state.board.settings.reviewTarget;
    let msg: string;
    try {
      msg = await tasksApi.integrateLand(root, info.branch, target, card.title);
    } catch (e) {
      await useTasks.getState().update(root, id, { agent: "blocked", log: `Landing failed: ${e}` });
      note(`${id}: landing failed — ${e}`, true);
      void notifyTask(`${projectForRoot(root)?.name ?? root} · ${id} couldn't land`, String(e));
      return false;
    }
    const sources = info.tasks.map((tid) => taskById(root, tid)).filter((t): t is Task => !!t);
    if (target === "push-main") {
      await finishTasks(root, info, `Integrated and pushed by review agent ${id}`);
      await useTasks.getState().update(root, id, { status: "done", agent: "done", worktree: "", log: `Landed — ${msg}` });
    } else {
      // The card stays in Review (label pr-open) until the pull request is merged or closed: its
      // tasks stay claimed, so auto mode doesn't integrate them again (T-78). pollPullRequests closes it.
      for (const t of sources) await useTasks.getState().update(root, t.id, { log: `Pull request from review agent ${id}: ${msg || "opened"} — moves to Done when it's merged` });
      await useTasks.getState().update(root, id, {
        status: "review",
        agent: "done",
        labels: [...card.labels.filter((l) => l !== PR_OPEN_LABEL), PR_OPEN_LABEL],
        log: `Pull request opened — ${msg || "see GitHub"}; waiting for it to be merged`,
      });
    }
    note(`${id}: ${msg || "landed"}`);
    return true;
  } finally {
    landing.delete(key);
  }
}

/** Close the integrated tasks of a landed card: Done, worktrees removed. */
async function finishTasks(root: string, info: ReviewInfo, log: string) {
  for (const tid of info.tasks) {
    const t = taskById(root, tid);
    if (!t) continue;
    await useTasks.getState().update(root, t.id, { status: "done", log });
    if (t.worktree) await removeTaskWorktree(root, taskById(root, t.id) ?? t);
  }
  if (info.worktree) await tasksApi.worktreeRemove(root, info.worktree, info.branch, false).catch(() => undefined);
}

const polling = new Set<string>();

/** Check the pull requests of review cards that wait for them (label pr-open): merged → the
 *  tasks and the card move to Done; closed without merging → the card closes as failed and its
 *  tasks stay in Review (auto mode won't integrate them again; the Integrate button can). */
export async function pollPullRequests(root: string): Promise<void> {
  root = trim(root);
  const state = useTasks.getState().boards[root]?.state;
  if (!state || !projectForRoot(root)) return;
  for (const card of state.tasks.filter(isPrOpen)) {
    const key = `${root}::${card.id}`;
    if (polling.has(key)) continue;
    polling.add(key);
    try {
      const info = parseReviewInfo(card);
      let st;
      try {
        st = prState(await tasksApi.integratePrState(root, info.branch));
      } catch {
        continue; // gh missing / offline / no PR yet: try again next round
      }
      const drop = card.labels.filter((l) => l !== PR_OPEN_LABEL);
      if (st === "merged") {
        await finishTasks(root, info, `Pull request of review agent ${card.id} merged`);
        await useTasks.getState().update(root, card.id, { status: "done", agent: "done", labels: drop, worktree: "", log: "Pull request merged" });
        note(`${card.id}: pull request merged — ${info.tasks.join(", ")} moved to Done.`);
      } else if (st === "closed") {
        for (const tid of info.tasks) if (taskById(root, tid)) await useTasks.getState().update(root, tid, { log: `Pull request of review agent ${card.id} was closed without merging` });
        await useTasks.getState().update(root, card.id, { status: "done", agent: "failed", labels: drop, log: "Pull request closed without merging" });
        note(`${card.id}: pull request closed without merging. ${info.tasks.join(", ")} stay in Review.`, true);
      }
    } finally {
      polling.delete(key);
    }
  }
}

const resuming = new Set<string>();

/** A review card waiting for fixes continues once every task it depends on is back in Review. */
async function wakeWaiting(root: string, state: BoardState) {
  for (const card of state.tasks) {
    if (!isReviewCard(card) || card.agent !== "waiting" || livePane(card)) continue;
    const deps = card.depends.map((d) => state.tasks.find((t) => t.id === d));
    if (!deps.length || deps.some((d) => !d || !["review", "done"].includes(d.status) || d.agent === "running")) continue;
    const key = `${root}::${card.id}`;
    if (resuming.has(key)) continue;
    resuming.add(key);
    try {
      const prompt = oneLine(`The fixes you asked for (${deps.map((d) => d!.id).join(", ")}) are back in Review. Continue as review agent ${card.id}: merge their branches
        (${deps.map((d) => d!.branch).filter(Boolean).join(", ") || "see their task files"}) into the integration branch with git merge --no-ff, rerun all the checks, record the results
        in your card's ## Verification, and either wait for more fixes again (agent: waiting + depends) or finish with the "${VERIFIED_LABEL}" label, status: review, agent: done.
        Check the ## Progress log in ${trim(root)}/.tcon/tasks/${card.id}.md first.`);
      await resumeAgent(root, card.id, "Fixes arrived", prompt);
    } finally {
      resuming.delete(key);
    }
  }
}

let autoTimer = 0;
const PR_POLL_MS = 120_000;
const warned = new Set<string>();

/** Tell the user once per task when the loop guard keeps auto mode from integrating it again. */
function warnCapped(root: string, state: BoardState) {
  const fresh = reviewCapped(state).filter((t) => !warned.has(`${root}::${t.id}`));
  if (!fresh.length) return;
  fresh.forEach((t) => warned.add(`${root}::${t.id}`));
  const ids = fresh.map((t) => t.id).join(", ");
  note(`${ids}: already reviewed ${MAX_AUTO_REVIEWS}× without landing — auto review skips ${fresh.length === 1 ? "it" : "them"}. Use Integrate to try again.`, true);
}
let installed = false;

/** Hooks into the board: starts fixes, wakes waiting review agents, lands verified work and
 *  (mode "auto") starts a review agent when tasks arrive in Review. Call once (TasksHost). */
export function installReviewRuntime(): () => void {
  if (installed) return () => {};
  installed = true;
  const off = onBoardLoaded((root, prev, next) => {
    if (!projectForRoot(root)) return;
    const s = next.board.settings;
    const before = new Map((prev?.tasks ?? []).map((t) => [t.id, t.status]));
    if (prev && s.reviewAutoFix) {
      const fixes = next.tasks.filter((t) => t.labels.includes(FIX_LABEL) && t.status === "todo" && before.get(t.id) !== "todo" && (t.agent === "idle" || !t.agent));
      if (fixes.length) void enqueue(root, fixes.map((t) => t.id));
    }
    void wakeWaiting(root, next);
    if (s.reviewMode === "auto") {
      for (const t of next.tasks) if (isVerified(t) && !isPrOpen(t) && t.agent === "done" && t.status !== "done") void landReview(root, t.id);
      if (prev && !openReviewCard(next) && !s.paused) {
        warnCapped(root, next);
        const cands = reviewCandidates(next, { auto: true });
        if (cands.length) {
          window.clearTimeout(autoTimer);
          // A short pause so tasks finishing together share one integration.
          autoTimer = window.setTimeout(() => {
            const st = useTasks.getState().boards[root]?.state;
            if (!st || st.board.settings.reviewMode !== "auto" || openReviewCard(st)) return;
            const ids = reviewCandidates(st, { auto: true }).map((t) => t.id);
            if (ids.length) void startReview(root, ids);
          }, 20000);
        }
      }
    }
  });
  // Pull requests opened by landing (reviewTarget "branch") are checked every few minutes.
  const poll = () => {
    for (const [root, b] of Object.entries(useTasks.getState().boards)) if (b?.state?.tasks.some(isPrOpen)) void pollPullRequests(root);
  };
  const pollTimer = window.setInterval(poll, PR_POLL_MS);
  const first = window.setTimeout(poll, 5000);
  return () => {
    installed = false;
    off();
    window.clearTimeout(autoTimer);
    window.clearInterval(pollTimer);
    window.clearTimeout(first);
  };
}
