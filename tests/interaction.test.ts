// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { INACTIVE_AFTER_MS, gitActed, isProjectIdle, isUserTyping, sessionActed } from "../src/store/interaction.ts";

test("keys and pastes are typing; terminal replies and the mouse are not", () => {
  for (const d of ["a", "\r", "\x1b", "\x1b[A", "\x1b[200~text\x1b[201~"]) assert.equal(isUserTyping(d), true);
  for (const d of ["\x1b[I", "\x1b[O", "\x1b[12;4R", "\x1b[<64;10;5M", "\x1b[M !!"])
    assert.equal(isUserTyping(d), false);
});

test("a session starting or finishing counts, its first status does not", () => {
  assert.equal(sessionActed("idle", "working"), true);
  assert.equal(sessionActed("working", "done"), true);
  assert.equal(sessionActed("working", "working"), false);
  assert.equal(sessionActed("done", "idle"), false);
  assert.equal(sessionActed(undefined, "working"), false);
});

test("git: a new head or changed files count, the first look does not", () => {
  const a = { isRepo: true, head: "a1", files: [{ path: "x", status: "M" }] };
  assert.equal(gitActed(undefined, a), false);
  assert.equal(gitActed(null, a), false);
  assert.equal(gitActed(a, { ...a, files: [...a.files] }), false);
  assert.equal(gitActed(a, { ...a, head: "b2" }), true);
  assert.equal(gitActed(a, { ...a, files: [] }), true);
});

test("idle projects age out, unless a session is working or waiting for you", () => {
  const now = 10 * INACTIVE_AFTER_MS;
  const old = now - INACTIVE_AFTER_MS - 1;
  assert.equal(isProjectIdle(old, undefined, now), true);
  assert.equal(isProjectIdle(old, "done", now), true);
  assert.equal(isProjectIdle(old, "working", now), false);
  assert.equal(isProjectIdle(old, "blocked", now), false);
  assert.equal(isProjectIdle(now - 1000, "idle", now), false);
});
