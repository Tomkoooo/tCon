// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  isPrOpen,
  openReviewCard,
  prState,
  reviewCandidates,
  reviewCapped,
  reviewRound,
  reviewStage,
  reviewSummary,
  reviewWaitsFor,
  shipReady,
} from "../src/tasks/reviewSelect.ts";
import type { BoardState, Task } from "../src/tasks/types.ts";

const task = (id: string, over: Partial<Task> = {}): Task => ({
  id,
  title: id,
  status: "review",
  priority: "none",
  labels: [],
  created: "",
  updated: "",
  agent: "done",
  branch: `tcon/${id}`,
  commits: [],
  paneId: "",
  depends: [],
  worktree: "",
  session: "",
  extra: [],
  description: "",
  sections: "",
  ...over,
});
const card = (id: string, tasks: string[], over: Partial<Task> = {}): Task =>
  task(id, {
    labels: ["review-agent"],
    branch: "tcon/integration-1",
    status: "in-progress",
    agent: "running",
    description: `Tasks: ${tasks.join(", ")}\nIntegration branch: tcon/integration-1`,
    ...over,
  });
const board = (tasks: Task[]) => ({ tasks, board: { settings: { reviewRounds: 3 } } }) as unknown as BoardState;
const ids = (ts: Task[]) => ts.map((t) => t.id);

test("fresh Review tasks with a task branch are candidates", () => {
  const b = board([
    task("T-1"),
    task("T-2", { branch: "main" }),
    task("T-3", { agent: "running" }),
    task("T-4", { status: "todo" }),
  ]);
  assert.deepEqual(ids(reviewCandidates(b, { auto: true })), ["T-1"]);
});

test("tasks of an open review card are claimed", () => {
  const b = board([task("T-1"), task("T-2"), card("T-9", ["T-1"])]);
  assert.deepEqual(ids(reviewCandidates(b)), ["T-2"]);
  assert.equal(openReviewCard(b), true);
});

test("a card whose pull request is open keeps its tasks and blocks a parallel integration (T-78)", () => {
  const pr = card("T-9", ["T-1"], { status: "review", agent: "done", labels: ["review-agent", "verified", "pr-open"] });
  const b = board([task("T-1"), pr]);
  assert.equal(isPrOpen(pr), true);
  assert.deepEqual(ids(reviewCandidates(b, { auto: true })), []);
  assert.equal(openReviewCard(b), true);
});

test("auto mode never re-integrates tasks a verified card already landed", () => {
  // The recplus loop: the card closed after opening a PR while its tasks stayed in Review.
  const landed = card("T-9", ["T-1", "T-2"], { status: "done", agent: "done", labels: ["review-agent", "verified"] });
  const b = board([task("T-1"), task("T-2"), task("T-3"), landed]);
  assert.deepEqual(ids(reviewCandidates(b, { auto: true })), ["T-3"]);
  assert.equal(openReviewCard(b), false);
  // The Integrate button may still re-review them.
  assert.deepEqual(ids(reviewCandidates(b)), ["T-1", "T-2", "T-3"]);
});

test("loop guard: auto mode stops after reviewRounds unverified cards", () => {
  const failed = (id: string) => card(id, ["T-1"], { status: "done", agent: "failed" });
  const once = board([task("T-1"), failed("T-8")]);
  assert.deepEqual(ids(reviewCandidates(once, { auto: true })), ["T-1"]);
  assert.deepEqual(ids(reviewCapped(once)), []);
  const many = board([task("T-1"), ...Array.from({ length: 3 }, (_, i) => failed(`T-${10 + i}`))]);
  assert.deepEqual(ids(reviewCandidates(many, { auto: true })), []);
  assert.deepEqual(ids(reviewCapped(many)), ["T-1"]);
  assert.deepEqual(ids(reviewCandidates(many)), ["T-1"]);
});

test("a closed or merged pull request releases the card", () => {
  const closed = card("T-9", ["T-1"], { status: "done", agent: "failed", labels: ["review-agent", "verified"] });
  assert.equal(isPrOpen(closed), false);
  assert.equal(openReviewCard(board([closed])), false);
});

test("prState reads gh output", () => {
  assert.equal(prState("OPEN\n"), "open");
  assert.equal(prState("MERGED"), "merged");
  assert.equal(prState("closed"), "closed");
  assert.equal(prState(""), null);
});

test("reviewRound reads the frontmatter key", () => {
  assert.equal(reviewRound(task("T-1")), 0);
  assert.equal(reviewRound(task("T-1", { extra: [["reviewRound", "2"]] })), 2);
});

test("the ship agent waits until nothing is in progress, in review or being worked on", () => {
  const done = task("T-1", { status: "done" });
  assert.equal(shipReady(board([done, task("T-2", { status: "todo", agent: "idle" })])), true);
  assert.equal(shipReady(board([done, task("T-2")])), false);
  assert.equal(shipReady(board([done, task("T-2", { status: "todo", agent: "queued" })])), false);
  assert.equal(shipReady(board([done, card("T-9", ["T-1"])])), false);
});

const auto = (tasks: Task[], over: object = {}) =>
  ({
    tasks,
    board: { settings: { reviewRounds: 3, reviewMode: "auto", ...over } },
  }) as unknown as BoardState;

test("the final review waits for queued and running tasks, not for stuck ones", () => {
  const b = auto([
    task("T-1"),
    task("T-2", { status: "in-progress", agent: "running" }),
    task("T-3", { status: "todo", agent: "queued" }),
    task("T-4", { status: "in-progress", agent: "blocked" }),
    task("T-5", { status: "todo", agent: "queued", extra: [["schedule", "window"]] }),
  ]);
  assert.deepEqual(reviewWaitsFor(b), ["T-2", "T-3"]);
  assert.equal(reviewStage(b, b.tasks[0]), "Final review starts when T-2 and T-3 finish");
  assert.equal(reviewSummary(b), "Final review starts when T-2 and T-3 finish. Left out: T-4 (blocked)");
});

test("an open pull request reads as waiting for merge and names what it holds", () => {
  const b = auto([
    task("T-1"),
    task("T-3"),
    card("T-9", ["T-1"], { status: "review", agent: "waiting", extra: [["pr", "https://github.com/x/y/pull/7"]] }),
  ]);
  assert.equal(reviewStage(b, b.tasks[0]), "In PR #7 (T-9), waiting for merge");
  assert.equal(reviewStage(b, b.tasks[1]), "Held until T-9 closes (Waiting for PR #7 to merge)");
  assert.equal(reviewStage(b, b.tasks[2]), "Waiting for PR #7 to merge");
  assert.equal(reviewSummary(b), "T-9: Waiting for PR #7 to merge. The next review waits for it");
});

test("each other stage says why a Review card waits", () => {
  const stage = (b: BoardState) => reviewStage(b, b.tasks[0]);
  const waiting = card("T-9", ["T-1"], { agent: "waiting", depends: ["T-4"] });
  assert.equal(stage(auto([task("T-1"), waiting])), "T-9: Waiting for fixes (T-4)");
  assert.equal(stage(auto([task("T-1"), card("T-9", ["T-1"])])), "In review by T-9");
  assert.match(stage(auto([task("T-1", { branch: "main" })])), /No tcon\/ branch/);
  assert.match(stage(auto([task("T-1")], { reviewMode: "manual" })), /Integrate it/);
  assert.equal(stage(auto([task("T-1")], { reviewMode: "off" })), "Review agent is off");
  assert.equal(stage(auto([task("T-1")], { paused: true })), "Review is paused with the board");
  const old = card("T-9", ["T-1"], { status: "done" });
  assert.match(stage(auto([task("T-1"), old], { reviewRounds: 1 })), /limit reached/);
});
