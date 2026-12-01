// Run: npm test
// The dashboard numbers are computed in Rust (crates/tcon-core/src/tasks/dashboard.rs, with its own
// tests); this covers the formatting the desktop and the web app share.
import { test } from "node:test";
import assert from "node:assert/strict";
import { fmtHours } from "../src/tasks/overview.ts";

test("hours are formatted for humans", () => {
  assert.equal(fmtHours(null), "–");
  assert.equal(fmtHours(0.5), "30 min");
  assert.equal(fmtHours(5), "5.0 h");
  assert.equal(fmtHours(36), "36 h");
  assert.equal(fmtHours(72), "3.0 days");
});
