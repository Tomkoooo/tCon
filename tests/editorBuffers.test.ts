// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorState } from "@codemirror/state";
import type { Transaction } from "@codemirror/state";
import { history, undo } from "@codemirror/commands";
import { rewire, stashBuffer, takeBuffer } from "../src/components/editor/buffers.ts";

const edited = () => {
  const state = EditorState.create({ doc: "saved", extensions: [history()] });
  return { saved: state.doc, state: state.update({ changes: { from: 5, insert: " + edit" } }).state };
};

test("an unsaved buffer comes back with its undo history", () => {
  const { saved, state } = edited();
  stashBuffer("t1", { path: "/a", state, saved, scroll: null, mdMode: "split" });
  const b = takeBuffer("t1", "/a");
  assert.ok(b);
  let next = rewire(b.state, [history(), EditorState.tabSize.of(8)]);
  assert.equal(next.doc.toString(), "saved + edit");
  assert.equal(next.tabSize, 8);
  undo({ state: next, dispatch: (tr: Transaction) => (next = tr.state) });
  assert.equal(next.doc.toString(), "saved");
  assert.equal(takeBuffer("t1", "/a"), null);
});

test("a buffer of another file is not restored", () => {
  const { saved, state } = edited();
  stashBuffer("t2", { path: "/a", state, saved, scroll: null, mdMode: "split" });
  assert.equal(takeBuffer("t2", "/b"), null);
});
