// A goal run: "Start queue" with end criteria, as pure functions. Mirrors
// crates/tcon-core/src/agent/goal.rs.
import { prOf } from "./landingLogic.ts";
import type { BoardSettings, BoardState, Task } from "./types";

/** The ship agent adds this to its card when every part of the goal is verified. */
export const GOAL_MET_LABEL = "goal-met";

export interface Goal {
  goal: string;
  mayMerge: boolean;
  mayDeploy: boolean;
}

export const isGoalRun = (s: Pick<BoardSettings, "runGoal">) => !!s.runGoal;

/** Settings that start a goal run: the queue, a review run and a ship request. */
export const startGoalPatch = (g: Goal): Partial<BoardSettings> => ({
  runGoal: g.goal.trim().slice(0, 2000),
  runMayMerge: g.mayMerge,
  runMayDeploy: g.mayDeploy,
  runGoalCard: "",
  paused: false,
  reviewRun: true,
  shipRequested: true,
});

/** What to change when the user stops a run, or it ends ({} without a goal run). */
export const endGoalPatch = (s: Pick<BoardSettings, "runGoal"> | undefined): Partial<BoardSettings> =>
  s?.runGoal
    ? {
        runGoal: "",
        runMayMerge: false,
        runMayDeploy: false,
        runGoalCard: "",
        reviewRun: false,
        shipRequested: false,
      }
    : {};

export const isLanded = (t: Pick<Task, "extra">) => t.extra.some(([k, v]) => k === "landed" && !!v);

/** A card waiting for a pull request that this run's ship agent is allowed to merge. */
export const mergeableByShip = (t: Task, s: BoardSettings) =>
  isGoalRun(s) && s.runMayMerge && t.status === "review" && t.agent !== "blocked" && !!prOf(t);

const spaced = (s: string) => s.split(/\s+/).filter(Boolean).join(" ");

export const reviewClause = (s: BoardSettings) =>
  isGoalRun(s) ? `Run goal (set by the user, check the work against it too): "${spaced(s.runGoal)}".` : "";

export function shipClause(s: BoardSettings, checks: string[]): string {
  const merge = s.runMayMerge
    ? "You MAY merge pull requests and push (never force)."
    : "You may NOT merge pull requests or push.";
  const deploy = s.runMayDeploy ? "You MAY deploy, the way the goal says." : "You may NOT deploy.";
  return `Run goal (set by the user): "${spaced(s.runGoal)}". Cards of this run: ${checks.join(", ") || "none"}. ${merge} ${deploy} Before each of these, check that board_settings_get still shows the goal and the permission. Add the label ${GOAL_MET_LABEL} only when every part of the goal is verified. Ask for fixes at most ${s.reviewRounds} times.`;
}

/** The ship agent's card of this run once it asked for fixes more often than allowed. */
export function outOfRounds(state: BoardState): Task | undefined {
  const s = state.board.settings;
  if (!isGoalRun(s)) return undefined;
  const card = state.tasks.find((t) => t.id === s.runGoalCard);
  return card && card.sections.split("— Waiting for fixes").length - 1 > s.reviewRounds ? card : undefined;
}

/** `Checks: T-1, T-2` in the ship card's description: what was in Review when it started. */
export const checksOf = (card: Pick<Task, "description">) =>
  /^Checks:(.*)$/m
    .exec(card.description)?.[1]
    .split(",")
    .map((x) => x.trim())
    .filter(Boolean) ?? [];

/** Once the ship agent confirmed the goal and finished: the cards to move to Done (null = not yet). */
export function goalDone(state: BoardState): { card: Task; close: Task[] } | null {
  const s = state.board.settings;
  if (!isGoalRun(s)) return null;
  const card = state.tasks.find((t) => t.id === s.runGoalCard);
  if (!card || card.status !== "done") return null;
  if (!card.labels.includes("ship-agent") || !card.labels.includes(GOAL_MET_LABEL)) return null;
  const ids = new Set([...checksOf(card), ...card.depends]);
  const close = state.tasks.filter(
    (t) =>
      t.status === "review" &&
      t.id !== card.id &&
      // Or a review card of this run whose pull request the ship agent merged.
      (ids.has(t.id) || (t.labels.includes("review-agent") && !!prOf(t))),
  );
  return { card, close };
}
