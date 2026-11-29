// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { checkBudget, effectiveReserve, effectiveResume, resumeDelay } from "../src/usageBudget.ts";
import type { AccountUsageByWindow } from "../src/accountRotation.ts";

const NOW = 1_800_000_000_000;
const u = (percent: number | null, resetIn: number | null = 3_600_000) => ({
  percent,
  resetAt: resetIn === null ? null : NOW + resetIn,
  at: NOW,
  message: "",
});

test("no reserve or no usage data never blocks", () => {
  assert.equal(checkBudget({ session: 0, weekly: 0 }, { session: u(99) }, NOW).blocked, false);
  assert.equal(checkBudget({ session: 20, weekly: 20 }, undefined, NOW).blocked, false);
  assert.equal(checkBudget({ session: 20, weekly: 20 }, { session: u(null) }, NOW).blocked, false);
});

test("blocks once usage reaches 100 - reserve", () => {
  const usage: AccountUsageByWindow = { session: u(79) };
  assert.equal(checkBudget({ session: 20, weekly: 0 }, usage, NOW).blocked, false);
  usage.session = u(80);
  const r = checkBudget({ session: 20, weekly: 0 }, usage, NOW);
  assert.equal(r.blocked, true);
  assert.equal(r.window, "session");
  assert.equal(r.resetAt, NOW + 3_600_000);
});

test("outdated warnings are ignored", () => {
  assert.equal(checkBudget({ session: 20, weekly: 0 }, { session: u(95, -1000) }, NOW).blocked, false);
});

test("with two windows over budget it waits for the later reset", () => {
  const r = checkBudget({ session: 10, weekly: 10 }, { session: u(95, 1000), weekly: u(95, 9000) }, NOW);
  assert.equal(r.window, "weekly");
});

test("board values override the global ones", () => {
  assert.deepEqual(effectiveReserve({ session: -1, weekly: 5 }, { session: 20, weekly: 30 }), {
    session: 20,
    weekly: 5,
  });
  assert.equal(effectiveResume("global", true), true);
  assert.equal(effectiveResume("off", true), false);
  assert.equal(effectiveResume("on", false), true);
});

test("resume delay has a floor and a margin", () => {
  assert.equal(resumeDelay(NOW - 50_000, NOW), 30_000);
  assert.equal(resumeDelay(NOW + 100_000, NOW), 160_000);
});
