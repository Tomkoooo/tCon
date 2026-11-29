// Shared bits of file-tree drag and drop: finding the folder under the pointer, and a tiny
// notice channel so both the tree (moves) and the native drop handler (imports) can report.
import type { FsOpResult } from "../../types";

/** The folder a drop at `el` would land in, and the element to highlight for it. */
export function treeTargetAt(el: Element | null): { dir: string; el: HTMLElement } | null {
  const t = el?.closest<HTMLElement>("[data-tree-dir]");
  if (!t?.dataset.treeDir) return null;
  const dir = t.dataset.treeDir;
  if (t.dataset.treeFile) {
    // Dropping on a file row means "into its folder": highlight that folder's row (or the list for the root).
    const list = t.closest<HTMLElement>(".sb-tree-list");
    const parentRow = list?.querySelector<HTMLElement>(`[data-path="${CSS.escape(dir)}"]`);
    return { dir, el: parentRow ?? list ?? t };
  }
  return { dir, el: t };
}

export interface TreeNotice {
  text: string;
  error?: boolean;
  /** Set for a move that can be reversed. */
  undo?: () => void;
}

const EVENT = "tcon:tree-notice";

export function announce(n: TreeNotice) {
  window.dispatchEvent(new CustomEvent<TreeNotice>(EVENT, { detail: n }));
}

export function onTreeNotice(fn: (n: TreeNotice) => void): () => void {
  const h = (e: Event) => fn((e as CustomEvent<TreeNotice>).detail);
  window.addEventListener(EVENT, h);
  return () => window.removeEventListener(EVENT, h);
}

const plural = (n: number) => `${n} item${n === 1 ? "" : "s"}`;

/** Turn an operation result into a notice. */
export function noticeFor(verb: "Moved" | "Copied" | "Added", r: FsOpResult, undo?: () => void): TreeNotice | null {
  if (r.errors.length) {
    const first = r.errors[0];
    const more = r.errors.length > 1 ? ` (+${r.errors.length - 1} more)` : "";
    const done = r.done.length ? `${verb} ${plural(r.done.length)}. ` : "";
    return { text: `${done}${first}${more}`, error: true, undo: r.done.length ? undo : undefined };
  }
  if (!r.done.length) return null;
  return { text: `${verb} ${plural(r.done.length)}`, undo };
}
