// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { answerEffect } from "../src/terminal/promptAnswer.ts";

test("Enter answers any prompt", () => {
  for (const k of ["permission", "question", null]) assert.equal(answerEffect(k, "\r"), "working");
});

test("Esc cancels", () => {
  assert.equal(answerEffect("question", "\x1b"), "idle");
});

test("digits pick a permission option only", () => {
  assert.equal(answerEffect("permission", "1"), "working");
  assert.equal(answerEffect("question", "1"), null);
  assert.equal(answerEffect("permission", "0"), null);
});

test("arrows, typing and pastes are still choosing", () => {
  for (const d of ["\x1b[A", "\x1b[B", "y", "hello", "\x1b[200~a\rb\x1b[201~"])
    assert.equal(answerEffect("permission", d), null, JSON.stringify(d));
});
