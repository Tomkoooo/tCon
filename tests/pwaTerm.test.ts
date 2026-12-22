// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { keyBytes, nextBackoff, swipeLines, termUrl } from "../src/pwa/termKeys.ts";
import { parseRoute, hrefs } from "../src/pwa/route.ts";

test("key bar buttons send the bytes a terminal expects", () => {
  assert.equal(keyBytes("Esc"), "\x1b");
  assert.equal(keyBytes("C-c"), "\x03");
  assert.equal(keyBytes("Up"), "\x1b[A");
  assert.equal(keyBytes("S-Enter"), "\x1b\r");
  assert.equal(keyBytes("nope"), "");
});

test("the terminal socket URL follows the page's scheme and carries the token", () => {
  const u = termUrl({ protocol: "https:", host: "box.ts.net" }, "tcon-app-term-1", "a b", 80, 24);
  assert.equal(u, "wss://box.ts.net/api/term/ws?id=tcon-app-term-1&token=a+b&cols=80&rows=24");
  assert.ok(termUrl({ protocol: "http:", host: "h:1" }, "x", "t", 1, 1).startsWith("ws://h:1/"));
});

test("reconnect delay doubles up to 10 s", () => {
  assert.deepEqual([0, 1, 2, 5, 9].map(nextBackoff), [500, 1000, 2000, 10000, 10000]);
});

test("terminal routes round-trip", () => {
  const root = "/work/my app";
  assert.deepEqual(parseRoute(hrefs.terms(root)), { page: "terms", root });
  assert.deepEqual(parseRoute(hrefs.term(root, "tcon-my_app-term-1")), {
    page: "term",
    root,
    id: "tcon-my_app-term-1",
  });
});

test("a swipe becomes whole lines and keeps the rest", () => {
  assert.deepEqual(swipeLines(0, 10, 16), { lines: 0, carry: 10 });
  assert.deepEqual(swipeLines(10, 10, 16), { lines: 1, carry: 4 });
  assert.deepEqual(swipeLines(0, -40, 16), { lines: -2, carry: -8 });
  assert.deepEqual(swipeLines(0, -5, 16), { lines: 0, carry: -5 });
  assert.equal(swipeLines(0, 50, 0).lines, 0);
});
