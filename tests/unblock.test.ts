// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { unblockStep, type UnblockMemo } from "../src/tasks/unblock.ts";

const seen = (workedSince = false): UnblockMemo => ({ seenAt: 1000, workedSince });

test("a blocked agent that is still mid-turn is not unblocked", () => {
  assert.equal(unblockStep("blocked", true, "working", undefined, 0), "track");
});

test("waiting for the user is remembered", () => {
  for (const s of ["blocked", "idle", "done", "error"])
    assert.equal(unblockStep("blocked", true, s, undefined, 0), "seen");
});

test("working again after waiting unblocks", () => {
  assert.equal(unblockStep("blocked", true, "working", seen(), 0), "unblock");
});

test("a working state tCon only assumed from your Enter does not unblock (multi-question prompts)", () => {
  assert.equal(unblockStep("blocked", true, "working", seen(), 0, true), "track");
  assert.equal(unblockStep("blocked", true, "working", seen(), 0, false), "unblock");
});

test("worked after the wait, then idle again before the check: still unblocks", () => {
  assert.equal(unblockStep("blocked", true, "idle", seen(true), 0), "unblock");
  assert.equal(unblockStep("blocked", true, "idle", seen(false), 0), "seen");
});

test("failed and limited cards need your input in that pane", () => {
  for (const a of ["failed", "limited"]) {
    assert.equal(unblockStep(a, true, "working", seen(), 500), "track", `${a}: no input since seen`);
    assert.equal(unblockStep(a, true, "working", seen(), 2000), "unblock", `${a}: typed after seen`);
    assert.equal(unblockStep(a, true, "idle", seen(true), 500), "seen");
    assert.equal(unblockStep(a, true, "idle", seen(true), 2000), "unblock");
  }
});

test("no live pane or not stuck: forget", () => {
  assert.equal(unblockStep("blocked", false, "working", seen(), 0), "forget");
  assert.equal(unblockStep("running", true, "working", seen(), 0), "forget");
  assert.equal(unblockStep("interrupted", true, "working", seen(), 9999), "forget");
});
