// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { EMPTY, clickSelect, relativePath, targetsFor } from "../src/components/sidebar/treeSelection.ts";

const rows = ["/r/a", "/r/a/x", "/r/b", "/r/c", "/r/d"];
const plain = { toggle: false, range: false };

test("plain click selects one, cmd-click toggles", () => {
  let s = clickSelect(EMPTY, "/r/b", rows, plain);
  assert.deepEqual(s.paths, ["/r/b"]);
  s = clickSelect(s, "/r/d", rows, { toggle: true, range: false });
  assert.deepEqual(s.paths, ["/r/b", "/r/d"]);
  s = clickSelect(s, "/r/b", rows, { toggle: true, range: false });
  assert.deepEqual(s.paths, ["/r/d"]);
});

test("shift-click selects the visible range from the anchor, both directions", () => {
  const s = clickSelect(EMPTY, "/r/b", rows, plain);
  assert.deepEqual(clickSelect(s, "/r/d", rows, { toggle: false, range: true }).paths, ["/r/b", "/r/c", "/r/d"]);
  assert.deepEqual(clickSelect(s, "/r/a", rows, { toggle: false, range: true }).paths, ["/r/a", "/r/a/x", "/r/b"]);
});

test("actions use the selection only when the clicked row is in it, without nested items", () => {
  const s = { paths: ["/r/a", "/r/a/x", "/r/c"], anchor: "/r/c" };
  assert.deepEqual(targetsFor(s, "/r/c"), ["/r/a", "/r/c"]);
  assert.deepEqual(targetsFor(s, "/r/d"), ["/r/d"]);
  // "/r/ab" is not inside "/r/a"
  assert.deepEqual(targetsFor({ paths: ["/r/a", "/r/ab"], anchor: null }, "/r/a"), ["/r/a", "/r/ab"]);
});

test("relative paths", () => {
  assert.equal(relativePath("/r", "/r/src/a.ts"), "src/a.ts");
  assert.equal(relativePath("/r", "/r"), ".");
  assert.equal(relativePath("/r", "/other/x"), "/other/x");
});
