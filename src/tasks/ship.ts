// Review runs and the ship agent: the "Start review" / "Ship" buttons, and the agent that checks
// everything together once every card landed. Mirrors crates/tcon-core/src/agent/ship.rs.
import { tasksApi } from "./api";
import { launchCustomAgent, projectForRoot } from "./agent";
import { shipPrompt } from "./prompts";
import { taskById, useTasks } from "./store";
import {
  REVIEW_LABEL,
  SHIP_LABEL,
  isVerified,
  parseReviewInfo,
  reviewCandidates,
  shipReady,
  workPending,
} from "./reviewSelect";
import type { BoardState } from "./types";

const note = (text: string, error = false) => useTasks.getState().setNotice(text, error);
const save = useTasks.getState;

/** Start or stop a review run: the review runtime takes it from the setting. */
export async function toggleReviewRun(root: string, state: BoardState) {
  const on = !state.board.settings.reviewRun;
  if (on && !reviewCandidates(state, { auto: true }).length && !workPending(state)) {
    note("Nothing to review: no finished Review card with its own tcon/ branch (or all hit the round limit).", true);
    return;
  }
  await save().saveSettings(root, { reviewRun: on });
}

export async function toggleShip(root: string, state: BoardState) {
  const on = !state.board.settings.shipRequested;
  await save().saveSettings(root, { shipRequested: on });
  if (on && !shipReady(state)) note("The ship agent starts once no card is in progress or in review.");
}

const starting = new Set<string>();

/** Start the ship agent on a fresh worktree of the base branch. */
export async function startShip(root: string): Promise<void> {
  if (starting.has(root) || !projectForRoot(root)) return;
  starting.add(root);
  try {
    const target = save().boards[root]?.state?.board.settings.reviewTarget ?? "branch";
    // One attempt per request.
    await save().saveSettings(root, { shipRequested: false });
    let info;
    try {
      const stamp = new Date().toISOString().replace(/\D/g, "").slice(0, 14);
      info = await tasksApi.integratePrepare(root, [], stamp);
    } catch (e) {
      note(`Couldn't prepare the ship agent: ${e}`, true);
      return;
    }
    const body = [
      "Ship agent card, created by tCon. Checks everything that landed, together, and follows it on GitHub.",
      "",
      `Integration branch: ${info.branch}`,
      `Base: ${info.base}`,
      `Worktree: ${info.path}`,
    ].join("\n");
    const card = await save().create(root, `Ship: verify ${info.base}`, body, "in-progress");
    if (!card) return;
    await save().update(root, card.id, {
      labels: [REVIEW_LABEL, SHIP_LABEL],
      worktree: info.path,
      branch: info.branch,
      priority: "high",
    });
    const prompt = shipPrompt({
      cardId: card.id,
      root,
      worktree: info.path,
      branch: info.branch,
      base: info.base,
      target,
    });
    const fresh = taskById(root, card.id) ?? card;
    if (!(await launchCustomAgent(root, fresh, info.path, prompt, "Ship agent started")))
      await save().update(root, card.id, { agent: "failed", log: "Couldn't start the ship agent" });
  } finally {
    starting.delete(root);
  }
}

const cleaning = new Set<string>();

/** A ship agent that had nothing to commit finishes without landing: remove its worktree. */
export async function cleanShipped(root: string, state: BoardState) {
  for (const card of state.tasks) {
    if (!card.labels.includes(SHIP_LABEL) || card.status !== "done" || isVerified(card) || !card.worktree) continue;
    const key = `${root}::${card.id}`;
    if (cleaning.has(key)) continue;
    cleaning.add(key);
    const info = parseReviewInfo(card);
    try {
      await tasksApi.worktreeRemove(root, info.worktree, info.branch, false);
      await save().update(root, card.id, { worktree: "" });
    } catch {
      // Unmerged or in use: it stays, and Branches & Worktrees lists it.
    } finally {
      cleaning.delete(key);
    }
  }
}
