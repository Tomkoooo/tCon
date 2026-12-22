// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  busyBranches,
  formatKb,
  groupByPr,
  landingOrder,
  pendingCount,
  prAction,
  prOf,
  unquoteYaml,
} from "../src/tasks/landingLogic.ts";

type Card = { id: string; status: string; agent: string; branch: string; labels: string[]; extra: [string, string][] };
const URL1 = "https://github.com/o/r/pull/1";
const card = (id: string, over: Partial<Card> = {}): Card => ({
  id,
  status: "review",
  agent: "done",
  branch: `tcon/${id}`,
  labels: [],
  extra: [],
  ...over,
});

test("prOf reads the quoted pr: key and ignores anything that isn't an https URL", () => {
  assert.equal(prOf(card("T-1", { extra: [["pr", `"${URL1}"`]] })), URL1);
  assert.equal(prOf(card("T-1", { extra: [["pr", URL1]] })), URL1);
  assert.equal(prOf(card("T-1", { extra: [["pr", "file:///etc/passwd"]] })), "");
  assert.equal(prOf(card("T-1")), "");
  assert.equal(unquoteYaml(`"a \\"b\\""`), `a "b"`);
});

test("groupByPr: one entry per open pull request, done cards left out", () => {
  const pr = (u: string): [string, string][] => [["pr", `"${u}"`]];
  const g = groupByPr([
    card("T-1", { extra: pr(URL1) }),
    card("T-2", { extra: pr(URL1) }),
    card("T-3", { extra: pr("https://github.com/o/r/pull/2") }),
    card("T-4", { extra: pr(URL1), status: "done" }),
    card("T-5"),
  ]);
  assert.deepEqual([...g.keys()], [URL1, "https://github.com/o/r/pull/2"]);
  assert.deepEqual(
    g.get(URL1)!.map((c) => c.id),
    ["T-1", "T-2"],
  );
});

test("prAction: merged lands, closed blocks once, reopened waits again", () => {
  const waiting = card("T-9", { agent: "waiting" });
  assert.equal(prAction(waiting, "OPEN"), "none");
  assert.equal(prAction(waiting, "MERGED"), "land");
  assert.equal(prAction(waiting, "merged"), "land");
  assert.equal(prAction(waiting, "CLOSED"), "block");
  const blocked = card("T-9", { agent: "blocked" });
  assert.equal(prAction(blocked, "CLOSED"), "none");
  assert.equal(prAction(blocked, "OPEN"), "wait");
  assert.equal(prAction(blocked, "MERGED"), "land");
  assert.equal(prAction(card("T-9", { status: "done" }), "MERGED"), "none");
  assert.equal(prAction(waiting, ""), "none");
});

test("landingOrder cleans the PR head branch last", () => {
  const cards = [card("T-9", { branch: "tcon/integration-1" }), card("T-1"), card("T-2")];
  assert.deepEqual(
    landingOrder(cards, "tcon/integration-1").map((c) => c.id),
    ["T-1", "T-2", "T-9"],
  );
});

test("busyBranches protects work in progress, not merged Review cards", () => {
  const busy = busyBranches([
    card("T-1"), // review, agent done: may be cleaned
    card("T-2", { status: "in-progress", agent: "running" }),
    card("T-3", { status: "todo", agent: "idle" }), // put back by the review agent
    card("T-4", { agent: "blocked" }),
    card("T-5", { extra: [["pr", URL1]] }), // waiting for its PR: landing handles it
    card("T-6", { status: "done" }),
    card("T-7", { branch: "main", status: "in-progress" }),
  ]);
  assert.deepEqual(busy, ["tcon/T-2", "tcon/T-3", "tcon/T-4", "tcon/T-5"]);
});

test("formatKb", () => {
  assert.equal(formatKb(512), "512 KB");
  assert.equal(formatKb(2048), "2 MB");
  assert.equal(formatKb(15 * 1024 * 1024), "15.0 GB");
});

test("pendingCount counts plan-stream and usage-limited cards, not finished ones", () => {
  const stream: [string, string][] = [
    ["plan", "p1"],
    ["stream", "a"],
  ];
  assert.equal(
    pendingCount([
      card("T-1", { status: "in-progress", agent: "queued", extra: stream }),
      card("T-2", { status: "in-progress", agent: "limited" }),
      card("T-3", { status: "review", agent: "queued" }),
      card("T-4", { status: "review", agent: "queued", extra: stream }),
      card("T-5", { status: "done", agent: "queued" }),
      card("T-6", { status: "in-progress", agent: "running" }),
    ]),
    3,
  );
});
