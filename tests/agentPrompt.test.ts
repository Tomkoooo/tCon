// Run: npm test
// The headless host (crates/tcon-core/src/agent/prompt.rs) sends the same agent prompts as the
// desktop app; both are checked against this fixture. Regenerate it when a prompt changes.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { planPrompt, resumePrompt, shipPrompt, workPrompt } from "../src/tasks/prompts.ts";
import { shipClause } from "../src/tasks/goalLogic.ts";

const cases = JSON.parse(
  readFileSync(new URL("../crates/tcon-core/src/agent/prompt_fixture.json", import.meta.url), "utf8"),
);

const ship = (c) => {
  const g = c.goal;
  const settings = g && { runGoal: g.goal, runMayMerge: g.mayMerge, runMayDeploy: g.mayDeploy, reviewRounds: g.rounds };
  return shipPrompt({
    cardId: "T-20",
    root: c.root,
    worktree: "/wt/ship",
    branch: "tcon/integration-1",
    base: "main",
    target: "push-main",
    goalClause: g ? shipClause(settings, g.checks) : "",
    mayMerge: !!g?.mayMerge,
  });
};

for (const c of cases) {
  test(`prompt fixture: ${c.name}`, () => {
    const got =
      c.kind === "work"
        ? workPrompt(c.tasks[0], c.root, c.wt)
        : c.kind === "plan"
          ? planPrompt(c.tasks, c.root)
          : c.kind === "ship"
            ? ship(c)
            : resumePrompt(c.tasks[0].id, c.root);
    assert.equal(got, c.expected);
  });
}
