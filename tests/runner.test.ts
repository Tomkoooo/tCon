import { test } from "node:test";
import assert from "node:assert/strict";
import { activeElsewhere, describeRunner, runnerLabel, runnerOf, runsHere } from "../src/tasks/runnerLogic.ts";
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

test("labels a card with where it runs, and keeps it on finished cards", () => {
  const t = (runner: string, agent: string, status: string) => ({ ...card(runner, agent), status }) as Task;
  assert.equal(runnerLabel(t("host", "queued", "todo"), "mac-0000", "This Mac")?.text, "Queued for Host");
  assert.equal(runnerLabel(t("mac-0000", "running", "in-progress"), "mac-0000", "This Mac")?.text, "This Mac");
  assert.equal(runnerLabel(t("toms-pc-1a2b", "done", "done"), "mac-0000", "This Mac")?.text, "toms-pc");
  assert.equal(runnerLabel(t("host", "idle", "done"), "", "")?.text, "Host");
  // Taken out of the queue: nothing runs or ran there.
  assert.equal(runnerLabel(t("host", "idle", "todo"), "mac-0000", "This Mac"), null);
  assert.equal(runnerLabel(t("", "queued", "todo"), "mac-0000", "This Mac"), null);
});
