// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { busyAgents, idleTodo, insertIntoQueue, moveInQueue, queueCandidates } from "../src/pwa/queueLogic.ts";
import { queueOrder } from "../src/tasks/queueOrder.ts";
import { hrefs, parseRoute } from "../src/pwa/route.ts";
import type { BoardState, Task } from "../src/tasks/types.ts";

const task = (id: string, agent: string, updated = "", extra: [string, string][] = []) =>
  ({ id, agent, updated, extra, status: "todo" }) as unknown as Task;
const state = (tasks: Task[], runQueue: string[]) =>
  ({
    tasks,
    board: { runQueue },
    columns: { todo: tasks.map((t) => t.id) },
  }) as unknown as BoardState;

test("moving in the queue swaps neighbours and stops at the ends", () => {
  assert.deepEqual(moveInQueue(["a", "b", "c"], "b", -1), ["b", "a", "c"]);
  assert.deepEqual(moveInQueue(["a", "b", "c"], "b", 1), ["a", "c", "b"]);
  assert.deepEqual(moveInQueue(["a", "b"], "a", -1), ["a", "b"]);
  assert.deepEqual(moveInQueue(["a", "b"], "b", 1), ["a", "b"]);
  assert.deepEqual(moveInQueue(["a"], "x", 1), ["a"]);
});

test("queue order: the board's list, then unlisted queued tasks by age, without plan streams", () => {
  const s = state(
    [
      task("T-1", "queued", "3"),
      task("T-2", "queued", "2"),
      task("T-3", "queued", "1"),
      task("T-4", "idle"),
      task("T-5", "queued", "0", [
        ["plan", "p1"],
        ["stream", "a"],
      ]),
    ],
    ["T-1", "T-4"],
  );
  assert.deepEqual(queueOrder(s), ["T-1", "T-3", "T-2"]);
});

test("cards of every column can be added, except done and resumable ones", () => {
  const card = (id: string, agent: string, status: string, session = "") =>
    ({ ...task(id, agent), status, session }) as Task;
  const s = {
    tasks: [
      card("T-1", "queued", "todo"),
      card("T-2", "idle", "todo"),
      card("T-3", "running", "in-progress"),
      card("T-4", "failed", "review"),
      card("T-5", "interrupted", "inbox", "abc"),
      card("T-6", "idle", "done"),
      card("T-7", "interrupted", "inbox"),
    ],
    board: {
      columns: ["inbox", "todo", "in-progress", "review", "done"].map((id) => ({ id, title: id })),
    },
    columns: {
      inbox: ["T-5", "T-7"],
      todo: ["T-1", "T-2"],
      "in-progress": ["T-3"],
      review: ["T-4"],
      done: ["T-6"],
    },
  } as unknown as BoardState;
  assert.deepEqual(
    queueCandidates(s).map((g) => [g.id, g.tasks.map((t) => t.id)]),
    [
      ["inbox", ["T-7"]],
      ["todo", ["T-2"]],
      ["review", ["T-4"]],
    ],
  );
  assert.deepEqual(idleTodo(s), ["T-2"]);
  assert.deepEqual(
    busyAgents(s).map((t) => t.id),
    ["T-3"],
  );
});

test("new tasks join at the end, the front or by priority", () => {
  const prio = (id: string, priority: string) => ({ ...task(id, "queued"), priority }) as Task;
  const s = state([prio("a", "high"), prio("b", "low"), prio("c", "urgent"), prio("d", "medium")], []);
  assert.deepEqual(insertIntoQueue(s, ["a", "b", "c"], ["c"], "end"), ["a", "b", "c"]);
  assert.deepEqual(insertIntoQueue(s, ["a", "b"], ["d"], "front"), ["d", "a", "b"]);
  assert.deepEqual(insertIntoQueue(s, ["a", "b"], ["d", "c"], "priority"), ["c", "a", "d", "b"]);
});

test("the queue route round-trips", () => {
  const root = "/work/my app";
  assert.deepEqual(parseRoute(hrefs.queue(root)), { page: "queue", root });
});
