import test from "node:test";
import assert from "node:assert/strict";
import {
  agentLabel,
  blockedQuestion,
  canResume,
  canStart,
  canStop,
  columnCounts,
  groupBoard,
  lastLines,
  needsYou,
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
});

test("agent labels and which actions apply", () => {
  assert.equal(agentLabel("blocked").label, "Needs you");
  assert.equal(agentLabel("idle").label, "");
  assert.equal(agentLabel("limited").label, "Usage limit");
  assert.ok(agentLabel("failed").title.length > 0);
  assert.ok(agentLabel("running").busy);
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
