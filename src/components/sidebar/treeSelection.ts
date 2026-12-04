// Explorer multi-selection (T-100): plain click = one, ⌘-click toggles, ⇧-click = range from the anchor.
export interface Selection {
  /** Selected paths, in the order they were added. */
  paths: string[];
  /** The row ⇧-click ranges start from (the last plain or ⌘-click). */
  anchor: string | null;
}

export const EMPTY: Selection = { paths: [], anchor: null };

export function clickSelect(
  sel: Selection,
  path: string,
  visible: string[],
  mods: { toggle: boolean; range: boolean },
): Selection {
  if (mods.range && sel.anchor && visible.includes(sel.anchor)) {
    const a = visible.indexOf(sel.anchor);
    const b = visible.indexOf(path);
    if (b >= 0) {
      const [lo, hi] = a < b ? [a, b] : [b, a];
      return { paths: visible.slice(lo, hi + 1), anchor: sel.anchor };
    }
  }
  if (mods.toggle) {
    const has = sel.paths.includes(path);
    return { paths: has ? sel.paths.filter((p) => p !== path) : [...sel.paths, path], anchor: path };
  }
  return { paths: [path], anchor: path };
}

/**
 * What an action acts on: the selection if `path` is in it, otherwise just `path`. Nested items
 * are dropped when their folder is also included (moving or trashing the folder covers them).
 */
export function targetsFor(sel: Selection, path: string): string[] {
  const list = sel.paths.includes(path) ? sel.paths : [path];
  return list.filter((p) => !list.some((q) => q !== p && p.startsWith(`${q}/`)));
}

/** Path relative to the project root ("." for the root itself). */
export function relativePath(root: string, p: string): string {
  if (p === root) return ".";
  return p.startsWith(`${root}/`) ? p.slice(root.length + 1) : p;
}
