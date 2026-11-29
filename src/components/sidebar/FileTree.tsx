import { onRefresh, refreshWorkspace } from "../../refresh";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { listen } from "../../transport";
import { api } from "../../api";
import type { FsChangedEvent, FsEntry, GitStatus } from "../../types";
import { buildDecorIndex, lookupDecor, parentDir, trimSlash } from "./gitDecor";
import { announce, noticeFor, onTreeNotice, treeTargetAt } from "./treeDnd";
import type { TreeNotice } from "./treeDnd";
import { pasteIntoPane } from "../../terminal/fileDrop";
import { pathsForTerminal } from "../../terminal/quotePath";
import { FileIcon } from "../FileIcon";
import { Icon } from "../icons";
import "./sidebar.css";

export interface FileTreeProps {
  root: string;
  gitStatus?: GitStatus | null;
  /** preview = single click (VS Code preview tab); false = pinned open */
  onOpenFile(path: string, preview: boolean): void;
}

interface Row {
  entry: FsEntry;
  depth: number;
}

const ROW_INDENT = 10;
const DRAG_THRESHOLD = 5;
const HOVER_EXPAND_MS = 600;

export function FileTree({ root: rawRoot, gitStatus, onOpenFile }: FileTreeProps) {
  const root = trimSlash(rawRoot);
  const [showHidden, setShowHidden] = useState(false);
  // Expanded directories, remembered per root for the lifetime of the component.
  const [expandedByRoot, setExpandedByRoot] = useState<Record<string, string[]>>({});
  const [children, setChildren] = useState<Map<string, FsEntry[]>>(() => new Map());
  const [errors, setErrors] = useState<Map<string, string>>(() => new Map());
  const [selected, setSelected] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [notice, setNotice] = useState<TreeNotice | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  // A drag that just ended must not also count as a click on the row it ended on.
  const suppressClick = useRef(false);

  const expanded = useMemo(() => new Set(expandedByRoot[root] ?? []), [expandedByRoot, root]);
  const expandedRef = useRef(expanded);
  expandedRef.current = expanded;
  const showHiddenRef = useRef(showHidden);
  showHiddenRef.current = showHidden;
  // Track in-flight loads to avoid duplicate requests.
  const loading = useRef(new Set<string>());
  // Bumped whenever the cache is reset so stale in-flight results are dropped.
  const generation = useRef(0);

  const loadDir = useCallback(async (dir: string) => {
    if (loading.current.has(dir)) return;
    loading.current.add(dir);
    const gen = generation.current;
    try {
      const entries = await api.fsListDir(dir, showHiddenRef.current);
      if (gen !== generation.current) return;
      entries.sort((a, b) => (a.isDir === b.isDir ? a.name.localeCompare(b.name) : a.isDir ? -1 : 1));
      setChildren((prev) => {
        const next = new Map(prev);
        next.set(dir, entries);
        return next;
      });
      setErrors((prev) => {
        if (!prev.has(dir)) return prev;
        const next = new Map(prev);
        next.delete(dir);
        return next;
      });
    } catch (e) {
      if (gen !== generation.current) return;
      setErrors((prev) => new Map(prev).set(dir, String(e)));
    } finally {
      if (gen === generation.current) loading.current.delete(dir);
    }
  }, []);

  // Reset cache when hidden-file visibility changes; (re)load root.
  const resetCache = useCallback(() => {
    generation.current++;
    loading.current = new Set();
    setChildren(new Map());
    setErrors(new Map());
  }, []);
  const firstRun = useRef(true);
  useEffect(() => {
    if (firstRun.current) {
      firstRun.current = false;
      return;
    }
    resetCache();
  }, [showHidden, resetCache]);

  // Load root + any expanded dirs that aren't cached yet.
  useEffect(() => {
    if (!children.has(root) && !errors.has(root)) void loadDir(root);
    for (const d of expanded) {
      if (!children.has(d) && !errors.has(d)) void loadDir(d);
    }
  }, [root, expanded, children, errors, loadDir]);

  // Refresh on file system changes.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let pending = new Set<string>();
    let refreshAll = false;

    const flush = () => {
      timer = undefined;
      const dirs = new Set<string>();
      const exp = expandedRef.current;
      const loaded = (d: string) => d === root || exp.has(d);
      if (refreshAll) {
        dirs.add(root);
        exp.forEach((d) => dirs.add(d));
      } else {
        for (const p of pending) {
          const t = trimSlash(p);
          const parent = parentDir(t);
          if (loaded(parent)) dirs.add(parent);
          // A directory itself changed (e.g. renamed/recreated) — refresh it if expanded.
          if (exp.has(t)) dirs.add(t);
        }
      }
      pending = new Set();
      refreshAll = false;
      dirs.forEach((d) => void loadDir(d));
    };

    const offRefresh = onRefresh(root, () => {
      refreshAll = true;
      if (timer) clearTimeout(timer);
      timer = setTimeout(flush, 0);
    });

    listen<FsChangedEvent>("fs-changed", (ev) => {
      if (trimSlash(ev.payload.root) !== root) return;
      if (ev.payload.paths.length === 0) refreshAll = true;
      for (const p of ev.payload.paths) pending.add(p);
      if (timer) clearTimeout(timer);
      timer = setTimeout(flush, 120);
    })
      .then((u) => {
        if (disposed) u();
        else unlisten = u;
      })
      .catch(() => {
        /* not running inside Tauri */
      });

    return () => {
      disposed = true;
      if (timer) clearTimeout(timer);
      unlisten?.();
      offRefresh();
    };
  }, [root, loadDir]);

  const decor = useMemo(() => buildDecorIndex(gitStatus), [gitStatus]);

  const rows = useMemo(() => {
    const out: Row[] = [];
    const walk = (dir: string, depth: number) => {
      const list = children.get(dir);
      if (!list) return;
      for (const entry of list) {
        out.push({ entry, depth });
        if (entry.isDir && expanded.has(entry.path)) walk(entry.path, depth + 1);
      }
    };
    walk(root, 0);
    return out;
  }, [children, expanded, root]);

  const setExpanded = useCallback(
    (path: string, open: boolean) => {
      setExpandedByRoot((prev) => {
        const cur = new Set(prev[root] ?? []);
        if (open) cur.add(path);
        else cur.delete(path);
        return { ...prev, [root]: [...cur] };
      });
    },
    [root],
  );

  const activate = useCallback(
    (entry: FsEntry, preview = true) => {
      setSelected(entry.path);
      if (entry.isDir) setExpanded(entry.path, !expanded.has(entry.path));
      else onOpenFile(entry.path, preview);
    },
    [expanded, onOpenFile, setExpanded],
  );

  // Moves, copies and imports report here (the native drop handler lives outside this component).
  useEffect(() => onTreeNotice(setNotice), []);
  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => setNotice(null), notice.undo || notice.error ? 8000 : 3500);
    return () => clearTimeout(t);
  }, [notice]);

  // Drag a row: onto a folder = move (Option = copy), onto a terminal = paste its path, out of the
  // window = native OS drag (Finder, other apps). Pointer events instead of HTML5 drag and drop,
  // so it behaves the same whatever the native drag-drop handler does with the webview.
  const startDrag = useCallback(
    (e: React.PointerEvent, entry: FsEntry) => {
      if (e.button !== 0) return;
      const src = entry.path;
      const start = { x: e.clientX, y: e.clientY };
      let active = false;
      let hl: HTMLElement | null = null;
      let hoverDir: string | null = null;
      let hoverTimer: ReturnType<typeof setTimeout> | undefined;
      let ghost: HTMLElement | null = null;

      const valid = (dir: string, copy: boolean) =>
        dir !== src && !dir.startsWith(`${src}/`) && (copy || parentDir(src) !== dir);
      const highlight = (el: HTMLElement | null) => {
        if (hl === el) return;
        hl?.classList.remove("file-drop");
        hl = el;
        hl?.classList.add("file-drop");
      };
      const cleanup = () => {
        clearTimeout(hoverTimer);
        highlight(null);
        ghost?.remove();
        window.removeEventListener("pointermove", onMove, true);
        window.removeEventListener("pointerup", onUp, true);
        window.removeEventListener("keydown", onKey, true);
        document.documentElement.removeEventListener("pointerleave", onLeave);
        document.body.classList.remove("sb-dragging");
        setDragging(null);
      };
      const nativeOut = () => {
        cleanup();
        api.fsDragOut([src]).catch((err) => announce({ text: String(err), error: true }));
      };
      const onLeave = () => {
        if (active) nativeOut();
      };
      const onKey = (ev: KeyboardEvent) => {
        if (ev.key === "Escape") {
          ev.stopPropagation();
          cleanup();
        }
      };
      const onMove = (ev: PointerEvent) => {
        if (!active) {
          if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < DRAG_THRESHOLD) return;
          active = true;
          setDragging(src);
          document.body.classList.add("sb-dragging");
          ghost = document.createElement("div");
          ghost.className = "sb-drag-ghost";
          ghost.textContent = entry.name;
          document.body.appendChild(ghost);
        }
        if (ghost) {
          ghost.style.left = `${ev.clientX + 12}px`;
          ghost.style.top = `${ev.clientY + 12}px`;
        }
        if (
          ev.clientX <= 0 ||
          ev.clientY <= 0 ||
          ev.clientX >= window.innerWidth - 1 ||
          ev.clientY >= window.innerHeight - 1
        ) {
          nativeOut();
          return;
        }
        const under = document.elementFromPoint(ev.clientX, ev.clientY);
        const pane = under?.closest<HTMLElement>("[data-pane-id]");
        if (pane) {
          highlight(pane);
          hoverDir = null;
          clearTimeout(hoverTimer);
          return;
        }
        const t = treeTargetAt(under);
        if (!t || !valid(t.dir, ev.altKey)) {
          highlight(null);
          hoverDir = null;
          clearTimeout(hoverTimer);
          return;
        }
        highlight(t.el);
        if (hoverDir !== t.dir) {
          hoverDir = t.dir;
          clearTimeout(hoverTimer);
          if (t.dir !== root && !expandedRef.current.has(t.dir)) {
            hoverTimer = setTimeout(() => setExpanded(t.dir, true), HOVER_EXPAND_MS);
          }
        }
      };
      const onUp = (ev: PointerEvent) => {
        if (!active) return cleanup();
        suppressClick.current = true;
        setTimeout(() => {
          suppressClick.current = false;
        }, 0);
        const under = document.elementFromPoint(ev.clientX, ev.clientY);
        const pane = under?.closest<HTMLElement>("[data-pane-id]");
        const t = treeTargetAt(under);
        cleanup();
        if (pane?.dataset.paneId) {
          pasteIntoPane(pane.dataset.paneId, pathsForTerminal([src]));
          return;
        }
        if (!t || !valid(t.dir, ev.altKey)) return;
        const copy = ev.altKey;
        const op = copy ? api.fsCopy([src], t.dir) : api.fsMove([src], t.dir);
        op.then((r) => {
          const undo =
            !copy && r.done.length
              ? () => {
                  api
                    .fsUndoMove(r.done)
                    .then((u) =>
                      announce(
                        u.errors.length ? { text: `Undo: ${u.errors[0]}`, error: true } : { text: "Move undone" },
                      ),
                    )
                    .catch((err) => announce({ text: String(err), error: true }))
                    .finally(() => refreshWorkspace(root));
                }
              : undefined;
          const n = noticeFor(copy ? "Copied" : "Moved", r, undo);
          if (n) announce(n);
          refreshWorkspace(root);
        }).catch((err) => announce({ text: String(err), error: true }));
      };
      window.addEventListener("pointermove", onMove, true);
      window.addEventListener("pointerup", onUp, true);
      window.addEventListener("keydown", onKey, true);
      document.documentElement.addEventListener("pointerleave", onLeave);
    },
    [root, setExpanded],
  );

  const collapseAll = () => setExpandedByRoot((prev) => ({ ...prev, [root]: [] }));
  const refresh = () => refreshWorkspace(root);

  // Keep the selected row visible.
  useEffect(() => {
    if (!selected || !listRef.current) return;
    const el = listRef.current.querySelector<HTMLElement>(`[data-path="${CSS.escape(selected)}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (rows.length === 0) return;
    const idx = selected ? rows.findIndex((r) => r.entry.path === selected) : -1;
    const cur = idx >= 0 ? rows[idx] : undefined;
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        setSelected(rows[Math.min(rows.length - 1, idx + 1)].entry.path);
        break;
      case "ArrowUp":
        e.preventDefault();
        setSelected(rows[Math.max(0, idx - 1)].entry.path);
        break;
      case "ArrowRight":
        e.preventDefault();
        if (cur?.entry.isDir) {
          if (!expanded.has(cur.entry.path)) setExpanded(cur.entry.path, true);
          else if (rows[idx + 1]?.depth === cur.depth + 1) setSelected(rows[idx + 1].entry.path);
        }
        break;
      case "ArrowLeft":
        e.preventDefault();
        if (!cur) break;
        if (cur.entry.isDir && expanded.has(cur.entry.path)) setExpanded(cur.entry.path, false);
        else {
          const parent = parentDir(cur.entry.path);
          if (parent !== root) setSelected(parent);
        }
        break;
      case "Enter":
        e.preventDefault();
        if (cur) activate(cur.entry, false);
        break;
    }
  };

  const rootError = errors.get(root);

  return (
    <div className="sb-tree">
      <div className="sb-toolbar">
        <span className="sb-toolbar-title" title={root}>
          {root.slice(root.lastIndexOf("/") + 1) || root}
        </span>
        <button
          className={`sb-icon-btn${showHidden ? " sb-active" : ""}`}
          title={showHidden ? "Hide hidden files" : "Show hidden files"}
          aria-pressed={showHidden}
          onClick={() => setShowHidden((v) => !v)}
        >
          <Icon name={showHidden ? "eye" : "eyeOff"} />
        </button>
        <button className="sb-icon-btn" title="Refresh" aria-label="Refresh" onClick={refresh}>
          <Icon name="refresh" />
        </button>
        <button className="sb-icon-btn" title="Collapse folders" aria-label="Collapse folders" onClick={collapseAll}>
          <Icon name="collapse" />
        </button>
      </div>
      <div className="sb-scroll sb-tree-list" ref={listRef} tabIndex={0} onKeyDown={onKeyDown} data-tree-dir={root}>
        {rootError && <div className="sb-empty sb-error">{rootError}</div>}
        {!rootError && !children.has(root) && <div className="sb-empty">Loading…</div>}
        {!rootError && children.get(root)?.length === 0 && <div className="sb-empty">Empty folder</div>}
        {rows.map(({ entry, depth }) => {
          const isOpen = entry.isDir && expanded.has(entry.path);
          const d = lookupDecor(decor, entry.path);
          const hasChanges = entry.isDir && !d && decor.dirs.has(entry.path);
          const err = entry.isDir && isOpen ? errors.get(entry.path) : undefined;
          return (
            <div key={entry.path}>
              <div
                className={`sb-row${selected === entry.path ? " sb-selected" : ""}${dragging === entry.path ? " sb-dragged" : ""}${d ? ` sb-git-${d.kind}` : ""}`}
                data-path={entry.path}
                data-tree-dir={entry.isDir ? entry.path : parentDir(entry.path)}
                data-tree-file={entry.isDir ? undefined : "1"}
                onPointerDown={(e) => startDrag(e, entry)}
                style={{ paddingLeft: 6 + depth * ROW_INDENT }}
                title={entry.path}
                onClick={() => {
                  if (!suppressClick.current) activate(entry);
                }}
                onDoubleClick={() => !entry.isDir && onOpenFile(entry.path, false)}
              >
                <span className="sb-twisty">
                  {entry.isDir && <Icon name="chevronRight" size={14} className={isOpen ? "sb-open" : ""} />}
                </span>
                <FileIcon name={entry.name} dir={entry.isDir} open={isOpen} />
                <span
                  className={`sb-name${entry.name.startsWith(".") ? " sb-dim" : ""}${entry.isSymlink ? " sb-symlink" : ""}`}
                >
                  {entry.name}
                </span>
                {d && <span className="sb-badge">{d.letter}</span>}
                {hasChanges && <span className="sb-dot" title="Contains changes" />}
              </div>
              {err && (
                <div className="sb-row sb-error" style={{ paddingLeft: 6 + (depth + 1) * ROW_INDENT + 14 }}>
                  {err}
                </div>
              )}
            </div>
          );
        })}
      </div>
      {notice && (
        <div className={`sb-notice${notice.error ? " sb-error" : ""}`} role="status">
          <span className="sb-notice-text">{notice.text}</span>
          {notice.undo && (
            <button
              className="sb-notice-btn"
              onClick={() => {
                const u = notice.undo;
                setNotice(null);
                u?.();
              }}
            >
              Undo
            </button>
          )}
          <button className="sb-icon-btn" aria-label="Dismiss" onClick={() => setNotice(null)}>
            <Icon name="close" size={12} />
          </button>
        </div>
      )}
    </div>
  );
}
