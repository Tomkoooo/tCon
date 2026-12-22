import { test } from "node:test";
import assert from "node:assert/strict";
import { runLiveTool, type ToolDeps } from "../src/tasks/toolBridgeLogic.ts";
import type { Task } from "../src/tasks/types.ts";

const task = (id: string, agent = "idle"): Task =>
  ({ id, title: id, status: "todo", agent, branch: "" }) as unknown as Task;

function deps(over: Partial<ToolDeps> = {}) {
  let queue: string[] = ["T-1"];
  const calls: string[] = [];
  const d: ToolDeps = {
    load: async () => {},
    tasks: () => [task("T-1", "queued"), task("T-2"), task("T-3")],
    queue: () => queue,
    hasProject: (r) => r === "/p",
    enqueue: async (_r, ids, pos) => {
      calls.push(`enqueue ${ids.join(",")} ${pos ?? ""}`);
      queue = [...queue, ...ids];
    },
    runner: async (_r, arg) => (arg === "this" ? "mac-0000" : arg || undefined),
    reorder: async (_r, order) => {
      queue = order;
    },
    stopAfterCurrent: async () => void calls.push("pause"),
    resumeQueue: async () => void calls.push("resume"),
    sendToHost: async () => "sent",
    stopAgent: async (_r, id) => {
      queue = queue.filter((x) => x !== id);
      calls.push(`stop ${id}`);
    },
    startAgent: async (_r, id) => void calls.push(`start ${id}`),
    resumeAgent: async () => true,
    plan: async (_r, ids) => ids.length,
    approvePlan: async (_r, id) => id === "a",
    skillStatus: async () => [],
    skillUpdate: async () => "ok",
    notifyTest: async () => {},
    ...over,
  };
  return { d, calls };
}

test("rejects projects that aren't open in tCon", async () => {
  await assert.rejects(runLiveTool("queue_pause", { root: "/other" }, deps().d), /isn't open/);
});

test("rejects unknown task ids", async () => {
  await assert.rejects(runLiveTool("queue_add", { root: "/p", ids: ["T-9"] }, deps().d), /no such task: T-9/);
});

test("queues tasks at a position", async () => {
  const { d, calls } = deps();
  const r = (await runLiveTool("queue_add", { root: "/p/", ids: ["T-2"], position: "front" }, d)) as {
    queue: string[];
  };
  assert.deepEqual(calls, ["enqueue T-2 front"]);
  assert.deepEqual(r.queue, ["T-1", "T-2"]);
});

test("reorders and keeps unlisted ids after the listed ones", async () => {
  const { d } = deps({ queue: () => ["T-1", "T-2", "T-3"] });
  let got: string[] = [];
  d.reorder = async (_r, o) => void (got = o);
  await runLiveTool("queue_reorder", { root: "/p", ids: ["T-3"] }, d);
  assert.deepEqual(got, ["T-3", "T-1", "T-2"]);
});

test("only removes queued tasks", async () => {
  const { d, calls } = deps();
  await assert.rejects(runLiveTool("queue_remove", { root: "/p", ids: ["T-2"] }, d), /not in the queue/);
  await runLiveTool("queue_remove", { root: "/p", ids: ["T-1"] }, d);
  assert.deepEqual(calls, ["stop T-1"]);
});

test("pauses, resumes, plans, approves and starts", async () => {
  const { d, calls } = deps();
  await runLiveTool("queue_stop_after_current", { root: "/p" }, d);
  await runLiveTool("queue_resume", { root: "/p" }, d);
  await runLiveTool("agent_start", { root: "/p", id: "T-2" }, d);
  assert.deepEqual(calls, ["pause", "resume", "start T-2"]);
  assert.deepEqual(await runLiveTool("plan_create", { root: "/p", ids: ["T-2", "T-3"] }, d), { started: 2 });
  assert.deepEqual(await runLiveTool("plan_approve", { root: "/p", id: "a" }, d), { approved: "a" });
  await assert.rejects(runLiveTool("plan_approve", { root: "/p", id: "b" }, d), /can't be approved/);
});

test("skill tools don't need a project", async () => {
  assert.deepEqual(await runLiveTool("skill_update", {}, deps().d), { result: "ok" });
});
