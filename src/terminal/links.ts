// Links in terminals (T-102):
// - OSC 8 hyperlinks (Claude Code prints URLs and files this way). xterm's default handler asks
//   "are you sure" and then calls window.open, which the webview blocks, so nothing opened.
//   http(s)/mailto go to the browser without a prompt, file:// opens in the editor, other
//   schemes are ignored (tCon never asks the OS to open local files).
// - File paths in plain text, also when Claude broke a long path over several rows: ⌘-click
//   opens the file in the editor (at :line:col), a folder in Finder.
import type { ILink, ILinkHandler, ILinkProvider, Terminal } from "@xterm/xterm";
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import { findPane, useWorkspace } from "../store/workspace";
import { useTasks } from "../tasks/store";
import { requestReveal } from "../components/editor/reveal";
import { absolutePath, baseFolders, pathsAt, type PathMatch, type Row } from "./pathLinks";

let home: Promise<string> | null = null;
const homeDir = () => (home ??= api.homeDir().catch(() => ""));

type Found = { path: string; isDir: boolean } | null;
const cache = new Map<string, { at: number; found: Found }>();
const CACHE_MS = 10_000;

async function resolveAll(paths: string[]): Promise<Map<string, Found>> {
  const now = Date.now();
  const out = new Map<string, Found>();
  const ask = paths.filter((p) => {
    const c = cache.get(p);
    if (c && now - c.at < CACHE_MS) {
      out.set(p, c.found);
      return false;
    }
    return true;
  });
  if (ask.length) {
    const got = await api.fsResolvePaths(ask).catch(() => ask.map(() => null));
    ask.forEach((p, i) => {
      out.set(p, got[i] ?? null);
      cache.set(p, { at: now, found: got[i] ?? null });
    });
  }
  return out;
}

/** Open a file in this pane's project editor (or reveal a folder). */
export async function openPathLink(paneId: string, abs: string, isDir: boolean, line?: number, column?: number) {
  const found = findPane(useWorkspace.getState(), paneId);
  if (!found) return;
  if (isDir) {
    await revealItemInDir(abs).catch(() => {});
    return;
  }
  useWorkspace.getState().openEditor(found[0].id, abs);
  if (line) requestReveal(abs, line, column ?? 1);
}

export function osc8Handler(paneId: string): ILinkHandler {
  return {
    allowNonHttpProtocols: true,
    activate(_e, uri) {
      let u: URL;
      try {
        u = new URL(uri);
      } catch {
        return;
      }
      if (u.protocol === "http:" || u.protocol === "https:" || u.protocol === "mailto:") void openUrl(uri);
      else if (u.protocol === "file:") {
        const abs = decodeURIComponent(u.pathname);
        void resolveAll([abs]).then((m) => {
          const f = m.get(abs);
          if (f) void openPathLink(paneId, f.path, f.isDir);
        });
      }
    },
  };
}

/** Underline existing file paths; ⌘-click (Ctrl-click) opens them. */
export function filePathLinks(term: Terminal, paneId: string): ILinkProvider {
  return {
    provideLinks(y, callback) {
      const buf = term.buffer.active;
      const at = y - 1;
      const from = Math.max(0, at - 3);
      const to = Math.min(buf.length - 1, at + 3);
      const rows: Row[] = [];
      for (let i = from; i <= to; i++) {
        const l = buf.getLine(i);
        rows.push({ text: l?.translateToString(false) ?? "", wrapped: !!l?.isWrapped });
      }
      const matches = pathsAt(rows, at - from, term.cols);
      if (!matches.length) return callback(undefined);
      void links(paneId, matches, at - from, y).then((ls) => callback(ls.length ? ls : undefined));
    },
  };
}

async function links(paneId: string, matches: PathMatch[], row: number, y: number): Promise<ILink[]> {
  const found = findPane(useWorkspace.getState(), paneId);
  const tasks = Object.values(useTasks.getState().boards).flatMap((b) => b.state?.tasks ?? []);
  const bases = baseFolders(paneId, tasks, found?.[1].cwd, found?.[0].rootPath);
  const h = await homeDir();
  const options = matches.map((m) =>
    m.path.startsWith("/") || m.path.startsWith("~/") || !bases.length
      ? [absolutePath(m.path, h, "/")]
      : bases.map((b) => absolutePath(m.path, h, b)),
  );
  const resolved = await resolveAll([...new Set(options.flat())]);
  const out: ILink[] = [];
  matches.forEach((m, i) => {
    const hit = options[i].map((p) => resolved.get(p)).find((f) => !!f);
    if (!hit) return;
    for (const s of m.segments) {
      if (s.row !== row) continue;
      out.push({
        range: { start: { x: s.start + 1, y }, end: { x: s.end, y } },
        text: m.path,
        decorations: { underline: true, pointerCursor: true },
        activate: (e) => {
          if (e.metaKey || e.ctrlKey) void openPathLink(paneId, hit.path, hit.isDir, m.line, m.column);
        },
      });
    }
  });
  return out;
}
