// Run: npm test
// The pure parts of a goal run; the host's side is tested in crates/tcon-core/src/agent/review.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { checksOf, endGoalPatch, goalDone, outOfRounds, startGoalPatch } from "../src/tasks/goalLogic.ts";
import { openReviewCard, reviewCandidates, reviewStage, reviewSummary, shipReady } from "../src/tasks/reviewSelect.ts";
import { DEFAULT_SETTINGS, type BoardSettings, type BoardState, type Task } from "../src/tasks/types.ts";

const task = (id: string, t: Partial<Task> = {}) =>
  ({
    id,
    status: "review",
    agent: "done",
    branch: `tcon/${id}`,
    labels: [],
    depends: [],
    extra: [],
    description: "",
    sections: "",
    ...t,
  }) as unknown as Task;
const state = (tasks: Task[], s: Partial<BoardSettings> = {}) =>
  ({ tasks, board: { settings: { ...DEFAULT_SETTINGS, ...s } } }) as unknown as BoardState;
const run = { runGoal: "it works" };

test("starting a goal run unpauses, reviews and asks for the ship agent; ending it takes all back", () => {
  const p = startGoalPatch({ goal: "  done  ", mayMerge: true, mayDeploy: false });
  assert.equal(p.runGoal, "done");
  assert.deepEqual([p.paused, p.reviewRun, p.shipRequested], [false, true, true]);
  const end = endGoalPatch(p as BoardSettings);
  assert.deepEqual([end.runGoal, end.runMayMerge, end.reviewRun, end.shipRequested], ["", false, false, false]);
  assert.deepEqual(endGoalPatch({ runGoal: "" }), {});
});

test("landed and branchless cards don't hold the ship agent of a goal run", () => {
  const tasks = [task("T-1", { extra: [["landed", '"T-9"']] }), task("T-2", { branch: "main" })];
  assert.equal(shipReady(state(tasks)), false);
  assert.equal(shipReady(state(tasks, run)), true);
  assert.equal(shipReady(state([task("T-3")], run)), false);
  assert.equal(shipReady(state([task("T-4", { status: "todo", agent: "blocked" })], run)), false);
});

test("an open pull request holds it unless the run may merge", () => {
  const pr: [string, string][] = [["pr", '"https://github.com/x/y/pull/1"']];
  const tasks = [task("T-1", { extra: pr }), task("T-9", { extra: pr, agent: "waiting", labels: ["review-agent"] })];
  assert.equal(shipReady(state(tasks, run)), false);
  const may = state(tasks, { ...run, runMayMerge: true });
  assert.equal(openReviewCard(may), false);
  assert.equal(shipReady(may), true);
});

test("cards move to Done only once the run's ship agent confirmed", () => {
  const card = (labels: string[]) =>
    task("T-9", { status: "done", labels, description: "x\nChecks: T-1, T-2\nGoal: g" });
  const tasks = [task("T-1"), task("T-2"), task("T-3")];
  const s = { ...run, runGoalCard: "T-9" };
  assert.deepEqual(checksOf(card([])), ["T-1", "T-2"]);
  assert.equal(goalDone(state([...tasks, card(["ship-agent"])], s)), null);
  const done = goalDone(state([...tasks, card(["ship-agent", "goal-met"])], s));
  assert.deepEqual(
    done?.close.map((t) => t.id),
    ["T-1", "T-2"],
  );
});

test("the ship agent is out of rounds after asking too often", () => {
  const card = task("T-9", { sections: "- a — Waiting for fixes: 1\n- b — Waiting for fixes: 2" });
  const s = { ...run, runGoalCard: "T-9" };
  assert.equal(outOfRounds(state([card], { ...s, reviewRounds: 2 })), undefined);
  assert.equal(outOfRounds(state([card], { ...s, reviewRounds: 1 }))?.id, "T-9");
});

test("a goal run neither reviews landed cards again nor waits for pull requests it may merge", () => {
  const pr: [string, string][] = [["pr", '"https://github.com/x/y/pull/7"']];
  const b = state(
    [
      task("T-1", { extra: [["landed", '"T-8"']] }),
      task("T-3"),
      task("T-9", { extra: pr, labels: ["review-agent"], description: "Tasks: T-2" }),
    ],
    { ...run, runMayMerge: true, reviewMode: "auto" },
  );
  assert.deepEqual(
    reviewCandidates(b).map((t) => t.id),
    ["T-3"],
  );
  assert.equal(reviewStage(b, b.tasks[0]), "Landed: the ship agent still checks the goal");
  assert.equal(reviewStage(b, b.tasks[1]), "Final review starts shortly");
  assert.equal(reviewSummary(b), "Final review starts shortly");
});
