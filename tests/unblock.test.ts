// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { unblockStep } from "../src/tasks/unblock.ts";

test("a blocked agent that is still mid-turn is not unblocked", () => {
  assert.equal(unblockStep("blocked", true, "working", false), "track");
});

test("waiting for the user is remembered", () => {
  for (const s of ["blocked", "idle", "done"]) assert.equal(unblockStep("blocked", true, s, false), "seen");
});

test("working again after waiting unblocks", () => {
  assert.equal(unblockStep("blocked", true, "working", true), "unblock");
});

test("no live pane or not blocked: forget", () => {
  assert.equal(unblockStep("blocked", false, "working", true), "forget");
  assert.equal(unblockStep("running", true, "working", true), "forget");
});
