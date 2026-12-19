// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { absolutePath, baseFolders, pathsAt, type Row } from "../src/terminal/pathLinks.ts";

const rows = (...t: string[]): Row[] => t.map((text) => ({ text, wrapped: false }));
const pad = (s: string, cols: number) => s + " ".repeat(Math.max(0, cols - s.length));

test("finds absolute, home, relative paths with line and column", () => {
  const r = rows("see /tmp/x/a.ts:12:3, ~/notes/b.md and src/c.tsx:4.");
  const got = pathsAt(r, 0, 80).map((m) => [m.path, m.line, m.column]);
  assert.deepEqual(got, [
    ["/tmp/x/a.ts", 12, 3],
    ["~/notes/b.md", undefined, undefined],
    ["src/c.tsx", 4, undefined],
  ]);
});

test("URLs and plain words are not paths", () => {
  assert.deepEqual(pathsAt(rows("open https://example.com/a/b now"), 0, 80), []);
  assert.deepEqual(
    pathsAt(rows("just words, a/ nothing"), 0, 80).map((m) => m.path),
    [],
  );
});

test("a path broken over two rows is joined, from either row", () => {
  const cols = 30;
  const r = rows(pad("  file: /private/tmp/claude-5", cols), "    02/s/scratch/out.md is ready");
  for (const at of [0, 1]) {
    const m = pathsAt(r, at, cols);
    assert.equal(m.length, 1, `row ${at}`);
    assert.equal(m[0].path, "/private/tmp/claude-502/s/scratch/out.md");
    assert.deepEqual(m[0].segments, [
      { row: 0, start: 8, end: 29 },
      { row: 1, start: 4, end: 23 },
    ]);
  }
});

test("three rows, soft wraps, and no join when the row is not full", () => {
  const cols = 10;
  const r = rows("/aaaa/bbbb", "  /cccc/ddd", "  d/e.txt x");
  assert.equal(pathsAt(r, 2, cols)[0].path, "/aaaa/bbbb/cccc/dddd/e.txt");
  const soft: Row[] = [
    { text: "x /abc/def", wrapped: false },
    { text: "/ghi.txt", wrapped: true },
  ];
  assert.equal(pathsAt(soft, 1, 10)[0].path, "/abc/def/ghi.txt");
  assert.deepEqual(
    pathsAt(rows("short /a/b", "/c/d.txt"), 0, 80).map((m) => m.path),
    ["/a/b"],
  );
});

test("absolutePath expands ~ and resolves relative paths", () => {
  assert.equal(absolutePath("~/a/b.md", "/Users/me", "/x"), "/Users/me/a/b.md");
  assert.equal(absolutePath("src/../lib/c.ts", "/h", "/proj"), "/proj/lib/c.ts");
  assert.equal(absolutePath("./d.ts", "/h", "/proj/"), "/proj/d.ts");
  assert.equal(absolutePath("/abs/e", "/h", "/proj"), "/abs/e");
});

test("bare file names with a known extension are paths", () => {
  const got = (t: string) => pathsAt(rows(t), 0, 120).map((m) => [m.path, m.line]);
  assert.deepEqual(got("Updated README.md and App.tsx:12, see `index.test.ts`."), [
    ["README.md", undefined],
    ["App.tsx", 12],
    ["index.test.ts", undefined],
  ]);
  assert.deepEqual(got("⏺ Write(package.json)"), [["package.json", undefined]]);
  assert.deepEqual(got("e.g. v0.4.0 of example.com, a.md.bak, me@host.sh"), []);
  assert.deepEqual(got("next.js/dist/x.js"), [["next.js/dist/x.js", undefined]]);
});

test("relative paths try the pane's task worktree first", () => {
  const tasks = [
    { paneId: "p1", worktree: "/wt/a" },
    { paneId: "p1", worktree: "/wt/a" },
    { paneId: "p2", worktree: "/wt/b" },
    { paneId: "p1", worktree: "" },
  ];
  assert.deepEqual(baseFolders("p1", tasks, "/proj", "/proj"), ["/wt/a", "/proj"]);
  assert.deepEqual(baseFolders("p3", tasks, undefined, "/proj"), ["/proj"]);
});
