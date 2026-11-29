// Key combos the terminal handles itself instead of passing to xterm.

type KeyLike = Pick<KeyboardEvent, "key" | "shiftKey" | "metaKey" | "ctrlKey" | "altKey">;

/** Shift+Enter: a newline in Claude Code's input (sent as ESC CR, the same as Meta+Enter). */
export const isShiftEnter = (ev: KeyLike) =>
  ev.key === "Enter" && ev.shiftKey && !ev.metaKey && !ev.ctrlKey && !ev.altKey;
