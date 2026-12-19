// The line under the editor: cursor position, indentation and language. It keeps its own state so
// moving the cursor doesn't re-render the editor (or its Markdown preview).
import { useEffect, useState } from "react";
import type { EditorState } from "@codemirror/state";
import type { Indent } from "./indent";

export interface CursorInfo {
  line: number;
  column: number;
  selected: number;
  cursors: number;
}

export function cursorInfo(state: EditorState): CursorInfo {
  const { main, ranges } = state.selection;
  const line = state.doc.lineAt(main.head);
  return {
    line: line.number,
    column: main.head - line.from + 1,
    selected: ranges.reduce((n, r) => n + r.to - r.from, 0),
    cursors: ranges.length,
  };
}

/** A tiny channel from the CodeMirror update listener to the status bar. */
export function createCursorChannel() {
  let current: CursorInfo = { line: 1, column: 1, selected: 0, cursors: 1 };
  let listener: ((c: CursorInfo) => void) | null = null;
  return {
    get: () => current,
    set(next: CursorInfo) {
      current = next;
      listener?.(next);
    },
    listen(fn: (c: CursorInfo) => void) {
      listener = fn;
      return () => {
        if (listener === fn) listener = null;
      };
    },
  };
}

export type CursorChannel = ReturnType<typeof createCursorChannel>;

export function StatusBar({ channel, indent, language }: { channel: CursorChannel; indent: Indent; language: string }) {
  const [at, setAt] = useState(channel.get);
  useEffect(() => {
    setAt(channel.get());
    return channel.listen(setAt);
  }, [channel]);
  return (
    <div className="ed-status">
      <span>
        Ln {at.line}, Col {at.column}
        {at.selected > 0 && ` (${at.selected} selected)`}
        {at.cursors > 1 && ` · ${at.cursors} cursors`}
      </span>
      <span>{indent.tabs ? `Tab Size: ${indent.size}` : `Spaces: ${indent.size}`}</span>
      <span>{language}</span>
    </div>
  );
}
