// Order of the built-in Dashboard item among the pinned web apps in the activity bar.
// Pure (no app imports), unit-tested in tests/barOrder.test.ts.

/** settings.json key: show the Dashboard item in the activity bar (default true). */
export const DASH_BAR_SETTING = "dashboard.activityBar";
/** settings.json key: the Dashboard item's position among the pins (0 = above the first pin). */
export const DASH_SLOT_SETTING = "dashboard.activityBarSlot";

/** The Dashboard's position for `pins` visible pins (a stored slot may be out of range). */
export function dashSlot(raw: unknown, pins: number): number {
  const n = typeof raw === "number" && Number.isFinite(raw) ? Math.round(raw) : 0;
  return Math.min(Math.max(n, 0), pins);
}

/** The Dashboard moved up (-1) or down (1) past one pin. */
export function moveDash(slot: number, delta: -1 | 1, pins: number): number {
  return dashSlot(slot + delta, pins);
}

/** Where pin `i` sits in the combined list (pins with the Dashboard at `slot`). */
export const pinPosition = (i: number, slot: number) => i + (i >= slot ? 1 : 0);

/**
 * Moving pin `i` by `delta` with the Dashboard at `slot`: when the Dashboard is the neighbour the
 * Dashboard moves the other way (returns its new slot); otherwise the pins swap (returns null).
 */
export function movePinPastDash(i: number, delta: -1 | 1, slot: number): number | null {
  return pinPosition(i, slot) + delta === slot ? slot - delta : null;
}
