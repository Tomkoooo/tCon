// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { enforceWindow, scheduleOf, type WindowStep } from "../src/tasks/scheduled.ts";
import type { Task } from "../src/tasks/types.ts";

const task = (id: string, schedule?: string) =>
  ({ id, extra: schedule ? [["schedule", schedule]] : [] }) as unknown as Task;

test("scheduleOf reads the card key", () => {
  assert.equal(scheduleOf(task("T-1", '"paused"')), "paused");
  assert.equal(scheduleOf(task("T-2")), "");
});

test("enforceWindow warns, then closes and parks", async () => {
  const calls: string[] = [];
  const steps: WindowStep[] = [
    { action: "warn", id: "T-1" },
    { action: "stop", id: "T-2" },
    { action: "park", id: "T-3" },
  ];
  const deps = {
    live: ["T-1", "T-2"],
    steps: async () => steps,
    warn: async (id: string) => void calls.push(`warn ${id}`),
    close: (id: string) => void calls.push(`close ${id}`),
    park: async (id: string) => void calls.push(`park ${id}`),
  };
  assert.equal(await enforceWindow({ ...deps, tasks: [task("T-1", "window")] }), true);
  assert.deepEqual(calls, ["warn T-1", "close T-2", "park T-2", "park T-3"]);
  calls.length = 0;
  // Boards without scheduled cards don't even ask.
  assert.equal(await enforceWindow({ ...deps, tasks: [task("T-1")] }), false);
  assert.deepEqual(calls, []);
});
