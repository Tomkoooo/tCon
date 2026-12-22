import { test } from "node:test";
import assert from "node:assert/strict";
import { activeElsewhere, describeRunner, runnerOf, runsHere } from "../src/tasks/runnerLogic.ts";
import type { Task } from "../src/tasks/types.ts";

const card = (runner: string, agent = "queued"): Task =>
  ({ agent, extra: runner ? [["runner", runner]] : [] }) as unknown as Task;

test("a card without a runner is anyone's", () => {
  assert.equal(runsHere(card(""), "mac-0000"), true);
  assert.equal(activeElsewhere(card(""), "mac-0000"), false);
});

test("another machine's queued or running card is left alone", () => {
  assert.equal(runnerOf(card('"host"')), "host");
  assert.equal(activeElsewhere(card("host"), "mac-0000"), true);
  assert.equal(activeElsewhere(card("host", "running"), "mac-0000"), true);
  // A finished one can be started again anywhere.
  assert.equal(activeElsewhere(card("host", "done"), "mac-0000"), false);
});

test("names a runner", () => {
  assert.equal(describeRunner("host"), "the host");
  assert.equal(describeRunner("toms-macbook-3f9a"), "toms-macbook");
});
