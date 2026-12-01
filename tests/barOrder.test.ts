// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { dashSlot, moveDash, movePinPastDash, pinPosition } from "../src/browser/barOrder.ts";

test("dashSlot clamps stored values to the visible pins", () => {
  assert.equal(dashSlot(undefined, 3), 0);
  assert.equal(dashSlot("2", 3), 0);
  assert.equal(dashSlot(2, 3), 2);
  assert.equal(dashSlot(9, 3), 3);
  assert.equal(dashSlot(-1, 3), 0);
  assert.equal(dashSlot(1.6, 0), 0);
});

test("moveDash stays inside the list", () => {
  assert.equal(moveDash(0, -1, 2), 0);
  assert.equal(moveDash(0, 1, 2), 1);
  assert.equal(moveDash(2, 1, 2), 2);
});

test("moving a pin next to the Dashboard moves the Dashboard instead", () => {
  // pins a b c with the Dashboard at slot 2: a b D c
  assert.deepEqual(
    [0, 1, 2].map((i) => pinPosition(i, 2)),
    [0, 1, 3],
  );
  assert.equal(movePinPastDash(1, 1, 2), 1); // b down → a D b c
  assert.equal(movePinPastDash(2, -1, 2), 3); // c up → a b c D
  assert.equal(movePinPastDash(0, 1, 2), null); // a down swaps with b
  assert.equal(movePinPastDash(0, -1, 0), 1); // D a b c: a up → a D b c
});
