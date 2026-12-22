import test from "node:test";
import assert from "node:assert/strict";
import {
  addTask,
  agentLabel,
  agentSince,
  applyMove,
  applyPatch,
  blockedQuestion,
  elapsed,
  extraKey,
  isPending,
  pendingTask,
  canResume,
  canStart,
  canStop,
  columnCounts,
  groupBoard,
  lastLines,
  needsYou,
  needsYouCount,
  sectionText,
  tmuxSession,
} from "../src/pwa/board.ts";
import type { BoardState, Task } from "../src/tasks/types.ts";

const mk = (id: string, o: Partial<Task> = {}): Task => ({
  id,
  title: id,
  status: "todo",
  priority: "none",
  labels: [],
  created: "",
  updated: "",
  agent: "idle",
  branch: "",
  commits: [],
  paneId: "",
  depends: [],
  worktree: "",
  session: "",
  extra: [],
  description: "",
  sections: "",
  ...o,
});
const COLS = ["inbox", "todo", "in-progress", "review", "done"].map((id) => ({ id, title: id }));
const state = (tasks: Task[], order: Record<string, string[]> = {}): BoardState => ({
  board: { columns: COLS } as never,
  tasks,
  columns: order,
  initialized: true,
  errors: [],
});

test("lanes follow the saved order, then priority, then id", () => {
  const ts = [
    mk("T-1"),
    mk("T-2", { priority: "high" }),
    mk("T-3"),
    mk("T-10", { priority: "high" }),
    mk("T-4", { status: "review" }),
  ];
  const lanes = groupBoard(state(ts, { todo: ["T-3", "T-1"] }));
  assert.deepEqual(
    lanes.map((l) => l.id),
    COLS.map((c) => c.id),
  );
  assert.deepEqual(
    lanes[1].tasks.map((t) => t.id),
    ["T-3", "T-1", "T-2", "T-10"],
  );
  assert.deepEqual(
    lanes[3].tasks.map((t) => t.id),
    ["T-4"],
  );
});

test("stale ids in the saved order are skipped and not duplicated", () => {
  const lanes = groupBoard(state([mk("T-1"), mk("T-2", { status: "done" })], { todo: ["T-9", "T-1", "T-1", "T-2"] }));
  assert.deepEqual(
    lanes[1].tasks.map((t) => t.id),
    ["T-1"],
  );
  assert.deepEqual(
    lanes[4].tasks.map((t) => t.id),
    ["T-2"],
  );
});

test("counts and needs-you", () => {
  const ts = [
    mk("T-1", { agent: "blocked", status: "in-progress" }),
    mk("T-2", { status: "review" }),
    mk("T-3", { status: "review", agent: "blocked" }),
    mk("T-4"),
  ];
  const c = columnCounts(state(ts));
  assert.equal(c.review, 2);
  assert.equal(c.todo, 1);
  const n = needsYou(ts);
  assert.deepEqual(
    n.blocked.map((t) => t.id),
    ["T-1", "T-3"],
  );
  assert.deepEqual(
    n.review.map((t) => t.id),
    ["T-2"],
  );
  // a card in Review is not someone waiting for you; a failed agent is
  assert.equal(needsYouCount(ts), 2);
  assert.equal(needsYouCount([mk("T-5", { agent: "failed" }), mk("T-6", { status: "review" })]), 1);
});

test("agent labels and which actions apply", () => {
  assert.equal(agentLabel({ agent: "blocked", extra: [] }).label, "Needs you");
  assert.equal(agentLabel({ agent: "idle", extra: [] }).label, "");
  assert.equal(agentLabel({ agent: "limited", extra: [] }).label, "Usage limit");
  assert.ok(agentLabel({ agent: "failed", extra: [] }).title.length > 0);
  assert.ok(agentLabel({ agent: "running", extra: [] }).busy);
  // Waiting with a pull request is waiting for the merge, not for fixes.
  assert.equal(agentLabel({ agent: "waiting", extra: [] }).label, "Waiting for fixes");
  assert.equal(agentLabel({ agent: "waiting", extra: [["pr", "https://x/pull/1"]] }).label, "Waiting for merge");
  assert.ok(canStop(mk("T-1", { agent: "running" })));
  assert.ok(!canStop(mk("T-1")));
  assert.ok(canStart(mk("T-1")));
  assert.ok(!canStart(mk("T-1", { agent: "running" })));
  assert.ok(!canStart(mk("T-1", { status: "done" })));
  assert.ok(canResume(mk("T-1", { agent: "interrupted", session: "s" })));
  assert.ok(!canResume(mk("T-1", { agent: "interrupted" })));
});

test("sections, blocked question, terminal text", () => {
  const sec =
    "## Plan\n1. a\n\n## Progress log\n- 2026-11-29 10:00 — Started\n- 2026-11-29 10:05 — Blocked — Which db?\n\n## Verification\nok";
  assert.equal(sectionText(sec, "Plan"), "1. a");
  assert.equal(sectionText(sec, "Verification"), "ok");
  assert.equal(sectionText(sec, "Nope"), "");
  assert.equal(blockedQuestion(sec), "Which db?");
  assert.equal(blockedQuestion("## Progress log\n- 2026-11-29 10:00 — Started"), "");
  assert.deepEqual(lastLines("a\n\nb  \nc\n", 2), ["b", "c"]);
  assert.equal(tmuxSession("tmux:tcon-x-T-1"), "tcon-x-T-1");
  assert.equal(tmuxSession("abc"), "");
});

const laneIds = (s: BoardState) => Object.fromEntries(groupBoard(s).map((l) => [l.id, l.tasks.map((t) => t.id)]));

test("optimistic move puts the card where the host will", () => {
  const before = state([mk("T-1"), mk("T-2"), mk("T-3", { status: "review" })], { todo: ["T-2", "T-1"] });
  const after = applyMove(before, "T-1", "review", 0);
  assert.deepEqual(laneIds(after).todo, ["T-2"]);
  assert.deepEqual(laneIds(after).review, ["T-1", "T-3"]);
  assert.equal(after.tasks.find((t) => t.id === "T-1")!.status, "review");
  // index past the end appends; the input is untouched (rollback = keep the old object)
  assert.deepEqual(laneIds(applyMove(before, "T-2", "review", 99)).review, ["T-3", "T-2"]);
  assert.deepEqual(laneIds(before).todo, ["T-2", "T-1"]);
  assert.equal(before.tasks[0].status, "todo");
  // reorder inside a column
  assert.deepEqual(laneIds(applyMove(before, "T-1", "todo", 0)).todo, ["T-1", "T-2"]);
  assert.equal(applyMove(before, "T-9", "done", 0), before);
});

test("optimistic edit and create", () => {
  const before = state([mk("T-1"), mk("T-2")]);
  const edited = applyPatch(before, "T-1", { title: "New", priority: "high" });
  assert.equal(edited.tasks[0].title, "New");
  assert.equal(edited.tasks[0].priority, "high");
  assert.equal(before.tasks[0].title, "T-1");
  const moved = applyPatch(before, "T-2", { status: "done" });
  assert.deepEqual(laneIds(moved).done, ["T-2"]);

  const p = pendingTask(1, "Draft", "d", "inbox");
  assert.ok(isPending(p) && !isPending(mk("T-1")));
  const added = addTask(before, p);
  assert.deepEqual(laneIds(added).inbox, ["~1"]);
  assert.equal(before.tasks.length, 2);
});

test("agent run start and elapsed time", () => {
  const log = (lines: string[]) => `## Plan\nx\n\n## Progress log\n${lines.join("\n")}\n`;
  const s = agentSince(
    log(["- 2026-12-01 10:00 — Started", "- 2026-12-01 10:30 — Plan written", "- 2026-12-01 11:05 — Resumed"]),
  );
  assert.deepEqual(s, new Date(2026, 11, 1, 11, 5));
  assert.equal(agentSince(log(["- 2026-12-01 10:00 — Plan written"])), null);
  assert.equal(agentSince(""), null);
  assert.equal(elapsed(45_000), "45 s");
  assert.equal(elapsed(12 * 60_000 + 5000), "12 min");
  assert.equal(elapsed(125 * 60_000), "2 h 5 min");
  assert.equal(elapsed(-5), "0 s");
  assert.equal(extraKey(mk("T-1", { extra: [["phase", "2"]] }), "phase"), "2");
  assert.equal(extraKey(mk("T-1"), "phase"), "");
});

test("routes: the dashboard is home; filters ride in the query", async () => {
  const { parseRoute, hrefs } = await import("../src/pwa/route.ts");
  assert.deepEqual(parseRoute(""), { page: "home" });
  assert.deepEqual(parseRoute("#/projects"), { page: "projects" });
  assert.deepEqual(parseRoute(hrefs.needs()), { page: "needs", root: undefined });
  assert.deepEqual(parseRoute(hrefs.needs("/w/a b")), { page: "needs", root: "/w/a b" });
  assert.deepEqual(parseRoute(hrefs.board("/w/a", "review")), { page: "board", root: "/w/a", col: "review" });
  assert.deepEqual(parseRoute(hrefs.board("/w/a")), { page: "board", root: "/w/a", col: undefined });
  assert.deepEqual(parseRoute(hrefs.list("running")), { page: "list", kind: "running" });
});
