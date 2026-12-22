// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { busyAgents, moveInQueue, queueCandidates } from "../src/pwa/queueLogic.ts";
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

test("only cards without an agent can be added; working agents are counted", () => {
  const s = state([task("T-1", "queued"), task("T-2", "idle"), task("T-3", "running"), task("T-4", "failed")], []);
  assert.deepEqual(
    queueCandidates(s).map((t) => t.id),
    ["T-2", "T-4"],
  );
  assert.deepEqual(
    busyAgents(s).map((t) => t.id),
    ["T-3"],
  );
});

test("the queue route round-trips", () => {
  const root = "/work/my app";
  assert.deepEqual(parseRoute(hrefs.queue(root)), { page: "queue", root });
});
