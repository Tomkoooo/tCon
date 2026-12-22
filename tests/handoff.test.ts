import assert from "node:assert/strict";
import { test } from "node:test";
import { canSend, handoffStep, sendableIds, streamMates } from "../src/tasks/handoffLogic.ts";
import type { Task } from "../src/tasks/types";

const card = (id: string, over: Partial<Task> & { runner?: string; stream?: string } = {}) => {
  const { runner, stream, ...rest } = over;
  const extra: [string, string][] = [];
  if (runner) extra.push(["runner", runner]);
  if (stream) extra.push(["plan", "p1"], ["stream", stream]);
  return { id, status: "todo", agent: "queued", extra, ...rest } as Task;
};

test("a stream moves as a whole, without its finished cards", () => {
  const tasks = [
    card("T-1", { stream: "a" }),
    card("T-2", { stream: "a" }),
    card("T-3", { stream: "a", status: "done" }),
    card("T-4", { stream: "b" }),
  ];
  assert.deepEqual(
    streamMates(tasks, ["T-2"], "me").map((t) => t.id),
    ["T-1", "T-2"],
  );
});

test("sends the queued cards of this computer only", () => {
  const tasks = [
    card("T-1", { runner: "me" }),
    card("T-2"),
    card("T-3", { runner: "host" }),
    card("T-4", { runner: "other-1a2b" }),
    card("T-5", { runner: "me", agent: "running" }),
  ];
  assert.deepEqual(sendableIds(tasks, "me"), ["T-1", "T-2"]);
  assert.equal(canSend(tasks[4], "me"), true);
  assert.equal(canSend(tasks[2], "me"), false);
  assert.equal(canSend(tasks[3], "me"), false);
});

test("waits for the asked agents to stop", () => {
  const running = card("T-1", { agent: "running", status: "in-progress" });
  assert.equal(handoffStep([running], false), "wait");
  assert.equal(handoffStep([card("T-1", { agent: "idle" })], false), "send");
  assert.equal(handoffStep([running], true), "send");
  assert.equal(handoffStep([card("T-1", { agent: "done", status: "review" })], false), "finished");
});

test("a card waiting for review is not sent back to work", () => {
  assert.equal(canSend(card("T-1", { status: "review", agent: "done", runner: "me" }), "me"), false);
  assert.equal(canSend(card("T-1", { status: "review", agent: "idle" }), "me"), false);
  assert.equal(canSend(card("T-1", { status: "todo", agent: "idle" }), "me"), true);
});
