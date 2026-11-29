// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  allStreams,
  parsePlan,
  planStats,
  streamBranch,
  streamOfTask,
  planMarkdown,
  filesOverlap,
} from "../src/tasks/plan.ts";
import { nextStreamTask, scheduleStreams, type StreamInput, type StreamSched } from "../src/tasks/scheduler.ts";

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

// ---- scheduling ----

const sched = (p: ReturnType<typeof parsePlan>["plan"]): StreamSched[] =>
  allStreams(p!).map((r) => ({ key: r.key, phase: r.phase.id, tasks: r.stream.tasks, files: r.stream.files }));
const states = (m: Record<string, [string, string]>) =>
  new Map(Object.entries(m).map(([id, [status, agent]]) => [id, { status, agent }]));
const todo = (...ids: string[]) => Object.fromEntries(ids.map((id) => [id, ["todo", "queued"] as [string, string]]));
const si = (over: Partial<StreamInput>): StreamInput => ({
  streams: sched(parsePlan(plan()).plan),
  tasks: states(todo("T-1", "T-2", "T-3", "T-4")),
  running: [],
  maxAgents: 2,
  paused: false,
  ...over,
});

test("streams start in phase order, up to maxAgents", () => {
  assert.deepEqual(scheduleStreams(si({})).start, ["p1-a", "p1-b"]);
  assert.deepEqual(scheduleStreams(si({ maxAgents: 1 })).start, ["p1-a"]);
  assert.deepEqual(scheduleStreams(si({ running: ["p1-a"] })).start, ["p1-b"]);
  const r = scheduleStreams(si({}));
  assert.match(r.waiting.get("p1-c")!, /phase 1/);
  assert.deepEqual(scheduleStreams(si({ paused: true })).start, []);
  assert.deepEqual(scheduleStreams(si({ paused: true, oneShot: true })).start, ["p1-a"]);
});

test("phase 2 starts once phase 1 is in review/done", () => {
  const t = states({
    "T-1": ["review", "done"],
    "T-2": ["review", "done"],
    "T-3": ["done", "done"],
    "T-4": ["todo", "queued"],
  });
  assert.deepEqual(scheduleStreams(si({ tasks: t })).start, ["p1-c"]);
  const half = states({
    ...todo("T-4"),
    "T-1": ["review", "done"],
    "T-2": ["in-progress", "running"],
    "T-3": ["review", "done"],
  });
  assert.deepEqual(scheduleStreams(si({ tasks: half, running: ["p1-a"] })).start, []);
});

test("a stream with a resumable or failed session isn't started fresh; shared files never run together", () => {
  const t = states({ ...todo("T-3", "T-4"), "T-1": ["in-progress", "interrupted"], "T-2": ["todo", "queued"] });
  const r = scheduleStreams(si({ tasks: t }));
  assert.deepEqual(r.start, ["p1-b"]);
  assert.match(r.waiting.get("p1-a")!, /resume/);
  const failed = states({ ...todo("T-2", "T-3", "T-4"), "T-1": ["in-progress", "failed"] });
  assert.match(scheduleStreams(si({ tasks: failed })).waiting.get("p1-a")!, /failed/);
  const shared = [
    { key: "x-a", phase: 1, tasks: ["T-1"], files: ["src/a"] },
    { key: "x-b", phase: 1, tasks: ["T-2"], files: ["src/a/f.ts"] },
  ];
  const r2 = scheduleStreams({
    streams: shared,
    tasks: states(todo("T-1", "T-2")),
    running: [],
    maxAgents: 3,
    paused: false,
  });
  assert.deepEqual(r2.start, ["x-a"]);
  assert.match(r2.waiting.get("x-b")!, /same files/);
});

test("only queued streams start", () => {
  const t = states({ ...todo("T-3", "T-4"), "T-1": ["todo", "idle"], "T-2": ["todo", "idle"] });
  const r = scheduleStreams(si({ tasks: t }));
  assert.deepEqual(r.start, ["p1-b"]);
  assert.match(r.waiting.get("p1-a")!, /Not queued/);
});

test("a stream continues with its next task", () => {
  const s = sched(parsePlan(plan()).plan)[0];
  assert.equal(nextStreamTask(s, states(todo("T-1", "T-2"))), "T-1");
  assert.equal(nextStreamTask(s, states({ "T-1": ["review", "done"], "T-2": ["todo", "idle"] })), "T-2");
  assert.equal(nextStreamTask(s, states({ "T-1": ["review", "done"], "T-2": ["done", "done"] })), null);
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
