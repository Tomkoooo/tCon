// Pure helpers of the phone terminal (tests/pwaTerm.test.ts).

/** Bytes a terminal expects for the key-bar buttons. `S-Enter` is Alt+Enter (ESC CR), which Claude
 *  Code treats as "newline without sending". */
const KEYS: Record<string, string> = {
  Esc: "\x1b",
  Tab: "\t",
  Up: "\x1b[A",
  Down: "\x1b[B",
  Right: "\x1b[C",
  Left: "\x1b[D",
  "C-c": "\x03",
  "S-Enter": "\x1b\r",
};

export function keyBytes(name: string): string {
  return KEYS[name] ?? "";
}

/** WebSocket URL of a host terminal; `wss` on https. The token travels in the query because
 *  browsers can't set headers on a WebSocket. */
export function termUrl(
  loc: { protocol: string; host: string },
  id: string,
  token: string,
  cols: number,
  rows: number,
) {
  const scheme = loc.protocol === "https:" ? "wss" : "ws";
  const q = new URLSearchParams({ id, token, cols: String(cols), rows: String(rows) });
  return `${scheme}://${loc.host}/api/term/ws?${q}`;
}

/** Delay before the n-th reconnect: 0.5 s, 1 s, 2 s … capped at 10 s. */
export const nextBackoff = (attempt: number) => Math.min(10_000, 500 * 2 ** Math.max(0, attempt));

/** A finger moved `dy` px (down = back to older output) over rows `cell` px high: the whole lines
 *  to scroll, and the pixels carried to the next move. */
export function swipeLines(carry: number, dy: number, cell: number): { lines: number; carry: number } {
  const total = carry + dy;
  if (!(cell > 0)) return { lines: 0, carry: total };
  const lines = Math.trunc(total / cell) + 0; // no -0
  return { lines, carry: total - lines * cell };
}
