// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { fixesBackPrompt, planPrompt, reviewPrompt, resumePrompt, workPrompt } from "../src/tasks/prompts.ts";

const root = "/home/u/proj";
const task = { id: "T-12", title: "Fix the login\n redirect loop" };
const wt = { path: "/home/u/.tcon/worktrees/proj/T-12", branch: "tcon/T-12", base: "main" };

test("work prompt: short, has the facts, points at work.md", () => {
  const p = workPrompt(task, root, wt);
  assert.ok(p.length < 650, `work prompt is ${p.length} chars`);
  for (const s of ["T-12", root, wt.path, wt.branch, wt.base, ".tcon/protocol/work.md", '"T-12:"', "tcon-tasks"])
    assert.ok(p.includes(s), s);
  assert.ok(!p.includes("\n"));
  assert.ok(workPrompt(task, root).length < 450);
  assert.ok(!workPrompt(task, root).includes("worktree"));
});

test("plan prompt: single and several tasks stay small", () => {
  const one = planPrompt([task], root);
  const many = planPrompt([task, { id: "T-13", title: "B" }, { id: "T-14", title: "C" }], root);
  assert.ok(one.length < 500 && many.length < 650, `${one.length} / ${many.length}`);
  assert.ok(one.includes("triage.md") && one.includes("T-12") && one.includes(root));
  assert.ok(many.includes("T-14") && many.includes("batch") && !one.includes("batch"));
});

test("review prompt: facts, flags and a length budget", () => {
  const input = {
    cardId: "T-30",
    root,
    worktree: "/w/int",
    branch: "tcon/integration-1",
    base: "main",
    tasks: [
      { id: "T-1", title: "a", branch: "tcon/T-1" },
      { id: "T-2", title: "b", branch: "tcon/T-2" },
    ],
    conflicts: [["tcon/T-2", "CONFLICT in a.ts"]] as [string, string][],
    rounds: 3,
    autoFix: true,
    target: "push-main",
    fixLabel: "review-fix",
    verifiedLabel: "verified",
  };
  const p = reviewPrompt(input);
  assert.ok(p.length < 1100, `review prompt is ${p.length} chars`);
  for (const s of [
    "T-30",
    "tcon/T-1",
    "tcon/T-2",
    "/w/int",
    "tcon/integration-1",
    "main",
    "CONFLICT in a.ts",
    "review-agent.md",
    "automatically",
    "push to base",
  ])
    assert.ok(p.includes(s), s);
  assert.ok(
    reviewPrompt({ ...input, rounds: 3, autoFix: false, target: "pr", conflicts: [] }).includes("pull request"),
  );
});

test("resume prompts are one short line", () => {
  assert.ok(resumePrompt("T-12", root).length < 260);
  const f = fixesBackPrompt("T-30", root, ["T-31"], ["tcon/T-31"], "verified");
  assert.ok(f.length < 480 && f.includes("T-31") && f.includes("tcon/T-31"));
});
