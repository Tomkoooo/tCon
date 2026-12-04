// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { isTerminalReply, answerEffect } from "../src/terminal/promptAnswer.ts";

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

test("xterm's own replies are not keys you pressed", () => {
  for (const r of ["\x1b[I", "\x1b[O", "\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b[12;40R", "\x1b]11;rgb:0000/0000/0000\x07"])
    assert.equal(isTerminalReply(r), true, JSON.stringify(r));
  for (const k of ["a", "\r", "\x1b", "\x1b[A", "\x1b[200~text\x1b[201~", "1"])
    assert.equal(isTerminalReply(k), false, JSON.stringify(k));
});
