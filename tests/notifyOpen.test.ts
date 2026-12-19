import { test } from "node:test";
import assert from "node:assert/strict";
import { notifyStep } from "../src/notifyOpenLogic.ts";

const open =
  (...ids: string[]) =>
  (id: string) =>
    ids.includes(id);
const none = () => null;

test("goes to the terminal that raised the notification", () => {
  const step = notifyStep({ root: "/p", paneId: "a", taskId: "T-1" }, open("a", "b"), () => "b");
  assert.deepEqual(step, { kind: "pane", paneId: "a" });
});

test("goes to the task's current terminal when the first one is gone", () => {
  const step = notifyStep({ root: "/p", paneId: "a", taskId: "T-1" }, open("b"), () => "b");
  assert.deepEqual(step, { kind: "pane", paneId: "b" });
});

test("opens the project and the card without a terminal", () => {
  assert.deepEqual(notifyStep({ root: "/p", paneId: "a", taskId: "T-1" }, open(), none), {
    kind: "project",
    root: "/p",
    taskId: "T-1",
  });
  assert.deepEqual(notifyStep({ root: "/p" }, open(), none), { kind: "project", root: "/p", taskId: null });
});

test("does nothing for a closed terminal with no project", () => {
  assert.deepEqual(notifyStep({ paneId: "a" }, open(), none), { kind: "none" });
});
