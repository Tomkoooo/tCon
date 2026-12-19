// Editor buffers that outlive their component. React unmounts a file editor when you switch
// project or move its tab to another group; the text, undo history, cursor and scroll position
// wait here (per editor tab id) until it mounts again.
import { StateEffect } from "@codemirror/state";
import type { EditorState, Extension, Text } from "@codemirror/state";

export interface EditorBuffer {
  path: string;
  state: EditorState;
  /** the document as last read from or written to disk */
  saved: Text;
  scroll: StateEffect<unknown> | null;
  mdMode: "edit" | "split" | "preview";
}

const buffers = new Map<string, EditorBuffer>();

export const stashBuffer = (tabId: string, buffer: EditorBuffer) => void buffers.set(tabId, buffer);
export const dropBuffer = (tabId: string) => void buffers.delete(tabId);
export const peekBuffer = (tabId: string) => buffers.get(tabId) ?? null;

/** Remove and return the tab's buffer; null if there is none for this file. */
export function takeBuffer(tabId: string, path: string): EditorBuffer | null {
  const b = buffers.get(tabId);
  buffers.delete(tabId);
  return b && b.path === path ? b : null;
}

/** The buffered state wired to a new editor's extensions; history and selection are kept. */
export function rewire(state: EditorState, extensions: Extension): EditorState {
  return state.update({ effects: StateEffect.reconfigure.of(extensions) }).state;
}
