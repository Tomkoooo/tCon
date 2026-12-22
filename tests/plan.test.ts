// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  parsePlan,
  planStats,
  streamBranch,
  streamOfTask,
  planMarkdown,
  filesOverlap,
  planState,
} from "../src/tasks/plan.ts";

const plan = (over: Record<string, unknown> = {}) =>
  JSON.stringify({
    id: "p1",
    title: "Demo",
    status: "approved",
    phases: [
      {
        id: 1,
        streams: [
          { id: "a", title: "A", tasks: ["T-1", "T-2"], files: ["src/a"], land: "pr" },
          { id: "b", title: "B", tasks: ["T-3"], files: ["src/b"], land: "pr" },
        ],
      },
      { id: 2, streams: [{ id: "c", title: "C", tasks: ["T-4"], base: "a", files: ["src/a/x.ts"], land: "pr" }] },
    ],
    mergeOrder: ["a", "b", "c"],
    ...over,
  });

test("a valid plan parses and gets branch names and stats", () => {
  const c = parsePlan(plan());
  assert.deepEqual(c.errors, []);
  const p = c.plan!;
  assert.equal(streamBranch(p, p.phases[0].streams[0]), "tcon/p1-a");
  assert.deepEqual(planStats(p), { tasks: 4, phases: 2, branches: 3, parallel: 2, prs: 3, biggest: 2 });
  assert.equal(streamOfTask([p], "T-4")!.key, "p1-c");
  assert.equal(streamOfTask([{ ...p, status: "draft" }], "T-4"), null);
  assert.match(planMarkdown(p), /tcon\/p1-c/);
});

test("validation catches structural problems", () => {
  assert.match(parsePlan("{").errors[0], /JSON/);
  assert.match(parsePlan(plan({ id: "Bad Id" })).errors[0], /Plan id/);
  const dup = JSON.parse(plan());
  dup.phases[1].streams[0].tasks = ["T-1"];
  assert.ok(parsePlan(JSON.stringify(dup)).errors.some((e) => /two streams/.test(e)));
  const base = JSON.parse(plan());
  base.phases[0].streams[1].base = "a";
  assert.ok(parsePlan(JSON.stringify(base)).errors.some((e) => /earlier phase/.test(e)));
  const overlap = JSON.parse(plan());
  overlap.phases[0].streams[1].files = ["src/a/deep.ts"];
  assert.ok(parsePlan(JSON.stringify(overlap)).errors.some((e) => /both touch src\/a/.test(e)));
  const land = JSON.parse(plan());
  land.phases[0].streams[0].land = "with:zzz";
  assert.ok(parsePlan(JSON.stringify(land)).errors.some((e) => /land must be/.test(e)));
  assert.ok(parsePlan(plan({ mergeOrder: ["c", "a"] })).errors.some((e) => /before a/.test(e)));
  assert.ok(parsePlan(plan(), new Set(["T-1"])).errors.some((e) => /doesn't exist/.test(e)));
  assert.equal(filesOverlap(["src/a"], ["src/b"]), null);
});

test("dependencies must point backwards; cycles are found", () => {
  assert.deepEqual(parsePlan(plan(), undefined, { "T-4": ["T-1"] }).errors, []);
  // T-3 (phase 1, stream b) needs T-1 (phase 1, stream a): same phase, different stream.
  assert.ok(parsePlan(plan(), undefined, { "T-3": ["T-1"] }).errors.some((e) => /earlier phase/.test(e)));
  // Inside one stream the order must respect the dependency: T-1 can't need T-2, which comes after it.
  assert.ok(parsePlan(plan(), undefined, { "T-1": ["T-2"] }).errors.some((e) => /cycle/i.test(e)));
});

test("too-big streams only warn", () => {
  const big = JSON.parse(plan());
  big.phases[0].streams[0].tasks = ["T-1", "T-2", "T-5", "T-6", "T-7", "T-8"];
  const c = parsePlan(JSON.stringify(big));
  assert.deepEqual(c.errors, []);
  assert.ok(c.warnings.some((w) => /6 tasks/.test(w)));
});

// A recplus-like batch: 30 tasks over 4 components → grouped into few streams, no stream over the limits.
test("a 30-task fixture fits in ≤ 8 streams, none over the size limits", () => {
  const comps = ["auth", "billing", "ui", "api"];
  const ids = Array.from({ length: 30 }, (_, i) => `T-${i + 1}`);
  const phases = [1, 2].map((pid) => ({
    id: pid,
    streams: comps.flatMap((c, ci) => {
      const mine = ids.filter((_, i) => i % comps.length === ci).slice((pid - 1) * 4, pid === 1 ? 4 : 8);
      return mine.length ? [{ id: `${c}${pid}`, title: c, tasks: mine, files: [`src/${c}`], land: "pr" }] : [];
    }),
  }));
  const c = parsePlan(JSON.stringify({ id: "rec", title: "recplus", status: "draft", phases }));
  assert.deepEqual(c.errors, []);
  assert.deepEqual(c.warnings, []);
  const st = planStats(c.plan!);
  assert.equal(st.tasks, 30);
  assert.ok(st.branches <= 8 && st.biggest <= 5, JSON.stringify(st));
});

test("a plan is finished once every task is in Review or Done, or gone", () => {
  const p = parsePlan(plan()).plan!;
  const at = (s: Record<string, string>) => planState(p, new Map(Object.entries(s)));
  assert.equal(at({ "T-1": "review", "T-2": "done", "T-3": "done", "T-4": "review" }), "finished");
  assert.equal(at({ "T-1": "review", "T-2": "done", "T-3": "done", "T-4": "todo" }), "open");
  assert.equal(at({ "T-1": "done" }), "finished"); // the other cards were deleted
  assert.equal(at({ "T-1": "inbox" }), "open");
  assert.equal(planState({ ...p, status: "done" }, new Map([["T-1", "todo"]])), "finished");
});
