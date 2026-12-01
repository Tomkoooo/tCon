// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  attentionOf,
  buildOverview,
  DEFAULT_THRESHOLDS,
  fmtHours,
  parseLogTime,
  reviewTime,
  type OverviewTask,
  type ProjectOverview,
} from "../src/tasks/overview.ts";

const at = (y: number, mo: number, d: number, h = 12) => new Date(y, mo - 1, d, h, 0).getTime();
const NOW = at(2026, 11, 29);
const stamp = (ms: number) => {
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
};
const daysAgo = (n: number) => NOW - n * 86_400_000;

function task(over: Partial<OverviewTask> & { lastLogDaysAgo?: number }): OverviewTask {
  const { lastLogDaysAgo, ...rest } = over;
  return {
    id: "T-1",
    title: "t",
    status: "todo",
    priority: "none",
    labels: [],
    depends: [],
    agent: "idle",
    created: new Date(daysAgo(20)).toISOString(),
    updated: new Date(daysAgo(20)).toISOString(),
    log: lastLogDaysAgo === undefined ? [] : [{ at: stamp(daysAgo(lastLogDaysAgo)), msg: "Started" }],
    ...rest,
  };
}

const proj = (tasks: OverviewTask[], extra: Partial<ProjectOverview> = {}): ProjectOverview => ({
  root: "/p/a",
  initialized: true,
  tasks,
  maxAgents: 2,
  paused: false,
  queued: 0,
  columns: [],
  ...extra,
});

test("log timestamps are local time", () => {
  assert.equal(parseLogTime("2026-11-29 12:00"), NOW);
  assert.ok(Number.isNaN(parseLogTime("yesterday")));
});

test("stuck agents beat everything else and are ranked by severity", () => {
  const th = DEFAULT_THRESHOLDS;
  assert.equal(
    attentionOf(task({ status: "in-progress", agent: "blocked", lastLogDaysAgo: 0 }), th, NOW)?.severity,
    "high",
  );
  assert.equal(
    attentionOf(task({ status: "in-progress", agent: "failed", lastLogDaysAgo: 0 }), th, NOW)?.severity,
    "high",
  );
  assert.equal(
    attentionOf(task({ status: "in-progress", agent: "limited", lastLogDaysAgo: 0 }), th, NOW)?.severity,
    "medium",
  );
  assert.equal(
    attentionOf(task({ status: "in-progress", agent: "interrupted", lastLogDaysAgo: 9 }), th, NOW)?.kind,
    "stuck",
  );
});

test("stale = in progress with no log line for N days", () => {
  const th = DEFAULT_THRESHOLDS;
  assert.equal(attentionOf(task({ status: "in-progress", lastLogDaysAgo: 2 }), th, NOW), null);
  const a = attentionOf(task({ status: "in-progress", lastLogDaysAgo: 5 }), th, NOW);
  assert.equal(a?.kind, "stale");
  assert.match(a!.reason, /5 days/);
  // threshold comes from settings
  assert.equal(
    attentionOf(task({ status: "in-progress", lastLogDaysAgo: 2 }), { ...th, staleDays: 1 }, NOW)?.kind,
    "stale",
  );
  // todo tasks are never stale
  assert.equal(attentionOf(task({ status: "todo", lastLogDaysAgo: 30 }), th, NOW), null);
});

test("review and inbox wait times", () => {
  const th = DEFAULT_THRESHOLDS;
  const rev = task({
    status: "review",
    agent: "done",
    log: [{ at: stamp(daysAgo(4)), msg: "Done — ready for review" }],
  });
  assert.equal(attentionOf(rev, th, NOW)?.kind, "review");
  assert.equal(
    attentionOf({ ...rev, log: [{ at: stamp(daysAgo(1)), msg: "Done — ready for review" }] }, th, NOW),
    null,
  );
  assert.equal(
    attentionOf(task({ status: "inbox", created: new Date(daysAgo(8)).toISOString() }), th, NOW)?.kind,
    "inbox",
  );
  assert.equal(attentionOf(task({ status: "inbox", created: new Date(daysAgo(2)).toISOString() }), th, NOW), null);
  assert.equal(attentionOf(task({ status: "done", agent: "failed" }), th, NOW), null);
});

test("review time falls back to updated for tasks without a log line", () => {
  const t = task({ status: "review", updated: new Date(daysAgo(2)).toISOString() });
  assert.ok(Math.abs(reviewTime(t) - daysAgo(2)) < 1000);
  assert.ok(Number.isNaN(reviewTime(task({ status: "todo" }))));
});

test("overview: totals, attention order, wip, throughput, cycle time, paused", () => {
  const tasks = [
    task({ id: "T-1", status: "in-progress", agent: "blocked", lastLogDaysAgo: 1 }),
    task({ id: "T-2", status: "in-progress", agent: "running", lastLogDaysAgo: 6 }),
    task({
      id: "T-3",
      status: "review",
      agent: "done",
      created: new Date(daysAgo(3)).toISOString(),
      log: [{ at: stamp(daysAgo(1)), msg: "Done — ready for review" }],
    }),
    task({
      id: "T-4",
      status: "done",
      created: new Date(daysAgo(10)).toISOString(),
      log: [{ at: stamp(daysAgo(9)), msg: "Done — ready for review" }],
    }),
    task({ id: "T-5", status: "inbox", created: new Date(daysAgo(30)).toISOString() }),
    task({ id: "T-6", status: "limited-test", agent: "limited" }),
  ];
  const o = buildOverview(
    [proj(tasks, { paused: true }), proj([], { root: "/p/none", initialized: false })],
    [{ root: "/p/a", name: "Alpha", color: null, open: true }],
    DEFAULT_THRESHOLDS,
    NOW,
  );
  assert.equal(o.projects.length, 1);
  assert.equal(o.projects[0].name, "Alpha");
  assert.deepEqual(
    o.attention.map((a) => a.taskId),
    ["T-1", "T-6", "T-2", "T-5"],
  );
  assert.equal(o.totals.open, 5);
  assert.equal(o.totals.review, 1);
  assert.equal(o.totals.done, 1);
  assert.deepEqual(o.wip, { active: 2, capacity: 2 });
  assert.equal(o.throughput[7], 1); // T-3, this week
  assert.equal(o.throughput[6], 1); // T-4, last week
  assert.equal(
    o.throughput.reduce((a, b) => a + b, 0),
    2,
  );
  // T-3: 3 days - 1 day = 2 days = 48 h; T-4: 10 - 9 = 1 day = 24 h; median = 36 h
  assert.ok(Math.abs(o.cycleHours! - 36) < 0.1);
  assert.deepEqual(o.paused, [{ name: "Alpha", root: "/p/a", reason: "usage limit" }]);
  assert.equal(o.projects[0].pauseReason, "usage limit");
  assert.equal(o.projects[0].attention, 4);
});

test("paused without a limited agent is a plain stop; formatting", () => {
  const o = buildOverview([proj([task({ status: "todo" })], { paused: true })], [], DEFAULT_THRESHOLDS, NOW);
  assert.equal(o.paused[0].reason, "stopped");
  assert.equal(o.paused[0].name, "a"); // falls back to the folder name
  assert.equal(o.cycleHours, null);
  assert.equal(fmtHours(null), "–");
  assert.equal(fmtHours(0.5), "30 min");
  assert.equal(fmtHours(5), "5.0 h");
  assert.equal(fmtHours(72), "3.0 days");
});
