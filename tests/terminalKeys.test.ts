// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { isShiftEnter } from "../src/terminal/keys.ts";

const ev = (key: string, mods: Partial<Record<"shiftKey" | "metaKey" | "ctrlKey" | "altKey", boolean>> = {}) => ({
  key,
  shiftKey: false,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  ...mods,
});

test("only plain Shift+Enter counts", () => {
  assert.equal(isShiftEnter(ev("Enter", { shiftKey: true })), true);
  assert.equal(isShiftEnter(ev("Enter")), false);
  assert.equal(isShiftEnter(ev("a", { shiftKey: true })), false);
  assert.equal(isShiftEnter(ev("Enter", { shiftKey: true, metaKey: true })), false);
  assert.equal(isShiftEnter(ev("Enter", { shiftKey: true, ctrlKey: true })), false);
  assert.equal(isShiftEnter(ev("Enter", { shiftKey: true, altKey: true })), false);
});
