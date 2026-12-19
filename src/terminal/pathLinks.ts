// Find file paths in terminal rows (T-102). Claude Code breaks long paths with real newlines
// (not xterm soft wraps), so a path that runs to the end of a full row continues with the path
// characters at the start of the next row. Pure so it can be tested without xterm.

/** One terminal row as the link provider sees it. */
export interface Row {
  text: string;
  /** xterm soft-wrapped this row onto the previous one. */
  wrapped: boolean;
}

/** A piece of a path on one row (0-based row index into the given rows, columns [start, end)). */
export interface Segment {
  row: number;
  start: number;
  end: number;
}

export interface PathMatch {
  /** The path as written, joined across rows, without `:line:col`. */
  path: string;
  line?: number;
  column?: number;
  segments: Segment[];
}

const PATH_CHAR = /[\p{L}\p{N}._\-/~@+%#=,]/u;
// Bare file names (`README.md`) count only with a known extension, so prose is not looked up.
const EXT =
  "tsx?|jsx?|mjs|cjs|jsonc?|mdx?|txt|rs|toml|ya?ml|s?css|html|vue|svelte|svg|png|jpe?g|gif|webp|pdf|py|go|rb|php|java|kt|swift|c|h|cpp|hpp|sh|zsh|sql|xml|csv|log|lock";
// A path: absolute, home, ./ ../, relative with at least one slash, or a bare file name; then
// optional :line[:col].
const PATH_RE = new RegExp(
  String.raw`(?<![\p{L}\p{N}._\-/~@+%#=:])((?:~\/|\.{1,2}\/|\/)[\p{L}\p{N}._\-/~@+%#=,]+` +
    String.raw`|[\p{L}\p{N}._\-@+]+\/[\p{L}\p{N}._\-/~@+%#=,]*` +
    String.raw`|[\p{L}\p{N}_\-+]+(?:\.[\p{L}\p{N}_\-+]+)*\.(?:${EXT})(?![\p{L}\p{N}_\-/@]|\.[\p{L}\p{N}]))` +
    String.raw`(?::(\d+)(?::(\d+))?)?`,
  "gu",
);
const MAX_ROWS = 4;

/** Row `i` continues on row `i + 1`. */
function continues(rows: Row[], i: number, cols: number): boolean {
  const next = rows[i + 1];
  if (!next) return false;
  if (next.wrapped) return true;
  const cur = rows[i].text.replace(/\s+$/, "");
  if (cur.length < cols - 1 || !PATH_CHAR.test(cur.slice(-1))) return false;
  const lead = next.text.replace(/^\s+/, "");
  return lead.length > 0 && PATH_CHAR.test(lead[0]) && !lead.startsWith("//");
}

/** Paths that touch row `at` (rows around it are given so wrapped paths can be joined). */
export function pathsAt(rows: Row[], at: number, cols: number): PathMatch[] {
  let first = at;
  while (first > 0 && at - first < MAX_ROWS - 1 && continues(rows, first - 1, cols)) first--;
  // One logical string plus, for each of its characters, where it sits.
  let text = "";
  const where: { row: number; col: number }[] = [];
  for (let r = first; r < rows.length && r - first < MAX_ROWS; r++) {
    const raw = rows[r].text;
    let from = 0;
    if (r > first && !rows[r].wrapped) from = raw.length - raw.replace(/^\s+/, "").length;
    const to = r === first || continues(rows, r, cols) ? raw.replace(/\s+$/, "").length : raw.length;
    for (let c = from; c < to; c++) {
      text += raw[c];
      where.push({ row: r, col: c });
    }
    if (!continues(rows, r, cols)) break;
  }
  const out: PathMatch[] = [];
  for (const m of text.matchAll(PATH_RE)) {
    let path = m[1];
    // Trailing punctuation belongs to the sentence, not the path.
    path = path.replace(/[.,;:#=]+$/, "");
    if (path.length < 3 || /^\/+$/.test(path) || path.startsWith("//")) continue;
    const start = m.index!;
    const hasPos = m[2] && m[1] === path;
    const end = start + (hasPos ? m[0].length : path.length);
    const segments: Segment[] = [];
    for (let i = start; i < end; i++) {
      const w = where[i];
      const last = segments[segments.length - 1];
      if (last && last.row === w.row && last.end === w.col) last.end++;
      else segments.push({ row: w.row, start: w.col, end: w.col + 1 });
    }
    if (!segments.some((s) => s.row === at)) continue;
    out.push({
      path,
      line: hasPos ? Number(m[2]) : undefined,
      column: hasPos && m[3] ? Number(m[3]) : undefined,
      segments,
    });
  }
  return out;
}

/** The absolute path to check for a match: `~` from `home`, relative paths from `base`. */
export function absolutePath(path: string, home: string, base: string): string {
  let p = path;
  if (p.startsWith("~/")) p = home.replace(/\/$/, "") + p.slice(1);
  else if (!p.startsWith("/")) p = base.replace(/\/$/, "") + "/" + p;
  const parts: string[] = [];
  for (const s of p.split("/")) {
    if (s === "" || s === ".") continue;
    if (s === "..") parts.pop();
    else parts.push(s);
  }
  return "/" + parts.join("/");
}

/** Folders a relative path may be in, best first: an agent works in its task's worktree even
 *  though the pane was opened in the project. */
export function baseFolders(
  paneId: string,
  tasks: { paneId: string; worktree: string }[],
  ...rest: (string | undefined)[]
) {
  const worktrees = tasks.filter((t) => t.paneId === paneId).map((t) => t.worktree);
  return [...new Set([...worktrees, ...rest].filter((b): b is string => !!b))];
}
