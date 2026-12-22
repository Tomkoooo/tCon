// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { pinHold, pinnedLaunch, pinProblem } from "../src/tasks/queueAccountLogic.ts";

const NOW = 1_800_000_000_000;

test("an unpinned board launches as before", () => {
  assert.deepEqual(pinnedLaunch(null, false), { prefix: "" });
});

test("a pinned account is set in the command and the pane env", () => {
  assert.deepEqual(pinnedLaunch("/h/.claude-b", false), {
    prefix: "CLAUDE_CONFIG_DIR='/h/.claude-b' ",
    env: { CLAUDE_CONFIG_DIR: "/h/.claude-b" },
  });
  // Pinned to the default account: an inherited config dir is dropped.
  assert.deepEqual(pinnedLaunch("default", false), {
    prefix: "env -u CLAUDE_CONFIG_DIR ",
    env: { CLAUDE_CONFIG_DIR: "" },
  });
  assert.match(pinnedLaunch("default", true).prefix, /^Remove-Item Env:CLAUDE_CONFIG_DIR/);
});

test("the queue of a pinned board waits instead of switching", () => {
  assert.equal(pinHold(null, undefined, NOW), null);
  assert.equal(pinHold(null, { limitedAt: NOW - 10, resetAt: NOW - 1 }, NOW), null);
  assert.equal(pinHold(null, { limitedAt: NOW, resetAt: NOW + 5000 }, NOW)?.resetAt, NOW + 5000);
  assert.match(pinProblem("b@x", true, undefined)!, /isn't set up/);
  assert.match(pinProblem("b@x", false, false)!, /logged out/);
  assert.equal(pinProblem("b@x", false, undefined), null);
  const missing = pinHold("gone", undefined, NOW);
  assert.deepEqual(missing, { reason: "gone", resetAt: null });
});
