import { onRefresh, refreshWorkspace } from "../../refresh";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { listen } from "../../transport";
import { api } from "../../api";
import type { FsChangedEvent, FsEntry, GitStatus } from "../../types";
import { buildDecorIndex, lookupDecor, parentDir, trimSlash } from "./gitDecor";
import { announce, onTreeNotice } from "./treeDnd";
import type { TreeNotice } from "./treeDnd";
import { FileIcon } from "../FileIcon";
import { useContextMenu } from "../ContextMenu";
import { EMPTY, clickSelect, targetsFor } from "./treeSelection";
import type { Selection } from "./treeSelection";
import { treeMenu, trash } from "./treeActions";
import type { TreeEdit } from "./treeActions";
import { TreeNameInput } from "./TreeNameInput";
import { useTreeDrag } from "./useTreeDrag";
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

export function FileTree({ root: rawRoot, gitStatus, onOpenFile }: FileTreeProps) {
  const root = trimSlash(rawRoot);
  const [showHidden, setShowHidden] = useState(false);
  // Expanded directories, remembered per root for the lifetime of the component.
  const [expandedByRoot, setExpandedByRoot] = useState<Record<string, string[]>>({});
  const [children, setChildren] = useState<Map<string, FsEntry[]>>(() => new Map());
  const [errors, setErrors] = useState<Map<string, string>>(() => new Map());
  // `selected` is the keyboard cursor; `sel` the (multi-)selection actions and drags act on.
  const [selected, setSelected] = useState<string | null>(null);
  const [sel, setSel] = useState<Selection>(EMPTY);
  const selRef = useRef(sel);
  selRef.current = sel;
  const [edit, setEdit] = useState<TreeEdit | null>(null);
  const menu = useContextMenu();
  const selectOne = useCallback((path: string) => {
    setSelected(path);
    setSel({ paths: [path], anchor: path });
  }, []);
  const listRef = useRef<HTMLDivElement>(null);
  const [notice, setNotice] = useState<TreeNotice | null>(null);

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
      selectOne(entry.path);
      if (entry.isDir) setExpanded(entry.path, !expanded.has(entry.path));
      else onOpenFile(entry.path, preview);
    },
    [expanded, onOpenFile, setExpanded, selectOne],
  );

  // Moves, copies and imports report here (the native drop handler lives outside this component).
  useEffect(() => onTreeNotice(setNotice), []);
  useEffect(() => {
    if (!notice) return;
    const t = setTimeout(() => setNotice(null), notice.undo || notice.error ? 8000 : 3500);
    return () => clearTimeout(t);
  }, [notice]);

  const { startDrag, dragging, suppressClick } = useTreeDrag(root, selRef, expandedRef, setExpanded);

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
        selectOne(rows[Math.min(rows.length - 1, idx + 1)].entry.path);
        break;
      case "ArrowUp":
        e.preventDefault();
        selectOne(rows[Math.max(0, idx - 1)].entry.path);
        break;
      case "F2":
        e.preventDefault();
        if (cur) setEdit({ kind: "rename", path: cur.entry.path });
        break;
      case "Backspace":
      case "Delete":
        if (!cur || (e.key === "Backspace" && !e.metaKey)) break;
        e.preventDefault();
        trash(root, targetsFor(sel, cur.entry.path));
        break;
      case "ArrowRight":
        e.preventDefault();
        if (cur?.entry.isDir) {
          if (!expanded.has(cur.entry.path)) setExpanded(cur.entry.path, true);
          else if (rows[idx + 1]?.depth === cur.depth + 1) selectOne(rows[idx + 1].entry.path);
        }
        break;
      case "ArrowLeft":
        e.preventDefault();
        if (!cur) break;
        if (cur.entry.isDir && expanded.has(cur.entry.path)) setExpanded(cur.entry.path, false);
        else {
          const parent = parentDir(cur.entry.path);
          if (parent !== root) selectOne(parent);
        }
        break;
      case "Enter":
        e.preventDefault();
        if (cur) activate(cur.entry, false);
        break;
    }
  };

  const openMenu = (e: React.MouseEvent, entry: FsEntry | null) => {
    let cur = sel;
    if (entry && !sel.paths.includes(entry.path)) {
      cur = { paths: [entry.path], anchor: entry.path };
      setSel(cur);
      setSelected(entry.path);
    }
    menu.open(
      e,
      treeMenu({
        root,
        path: entry?.path ?? null,
        isDir: entry?.isDir ?? true,
        targets: entry ? targetsFor(cur, entry.path) : [],
        edit: (ed) => {
          if (ed.kind === "new" && ed.dir !== root) setExpanded(ed.dir, true);
          setEdit(ed);
        },
      }),
    );
  };

  const commitEdit = (name: string) => {
    const ed = edit;
    setEdit(null);
    if (!ed) return;
    const op = ed.kind === "new" ? api.fsCreate(ed.dir, name, ed.isDir) : api.fsRename(ed.path, name);
    op.then((path) => {
      selectOne(path);
      if (ed.kind === "new" && !ed.isDir) onOpenFile(path, false);
      refreshWorkspace(root);
    }).catch((err) => announce({ text: String(err), error: true }));
    listRef.current?.focus();
  };
  const cancelEdit = () => {
    setEdit(null);
    listRef.current?.focus();
  };
  const newRow = (depth: number) =>
    edit?.kind === "new" ? (
      <div className="sb-row" style={{ paddingLeft: 6 + depth * ROW_INDENT }}>
        <span className="sb-twisty" />
        <FileIcon name="" dir={edit.isDir} />
        <TreeNameInput initial="" onCommit={commitEdit} onCancel={cancelEdit} />
      </div>
    ) : null;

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
      <div
        className="sb-scroll sb-tree-list"
        ref={listRef}
        tabIndex={0}
        onKeyDown={onKeyDown}
        data-tree-dir={root}
        onContextMenu={(e) => openMenu(e, null)}
      >
        {edit?.kind === "new" && edit.dir === root && newRow(0)}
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
                className={`sb-row${sel.paths.includes(entry.path) ? " sb-selected" : ""}${dragging === entry.path ? " sb-dragged" : ""}${d ? ` sb-git-${d.kind}` : ""}`}
                data-path={entry.path}
                data-tree-dir={entry.isDir ? entry.path : parentDir(entry.path)}
                data-tree-file={entry.isDir ? undefined : "1"}
                onPointerDown={(e) => startDrag(e, entry)}
                style={{ paddingLeft: 6 + depth * ROW_INDENT }}
                title={entry.path}
                onClick={(e) => {
                  if (suppressClick.current) return;
                  if (e.metaKey || e.ctrlKey || e.shiftKey) {
                    const visible = rows.map((r) => r.entry.path);
                    setSel((cur) =>
                      clickSelect(cur, entry.path, visible, { toggle: e.metaKey || e.ctrlKey, range: e.shiftKey }),
                    );
                    setSelected(entry.path);
                    return;
                  }
                  activate(entry);
                }}
                onContextMenu={(e) => openMenu(e, entry)}
                onDoubleClick={() => !entry.isDir && onOpenFile(entry.path, false)}
              >
                <span className="sb-twisty">
                  {entry.isDir && <Icon name="chevronRight" size={14} className={isOpen ? "sb-open" : ""} />}
                </span>
                <FileIcon name={entry.name} dir={entry.isDir} open={isOpen} />
                {edit?.kind === "rename" && edit.path === entry.path ? (
                  <TreeNameInput initial={entry.name} onCommit={commitEdit} onCancel={cancelEdit} />
                ) : (
                  <span
                    className={`sb-name${entry.name.startsWith(".") ? " sb-dim" : ""}${entry.isSymlink ? " sb-symlink" : ""}`}
                  >
                    {entry.name}
                  </span>
                )}
                {d && <span className="sb-badge">{d.letter}</span>}
                {hasChanges && <span className="sb-dot" title="Contains changes" />}
              </div>
              {edit?.kind === "new" && edit.dir === entry.path && newRow(depth + 1)}
              {err && (
                <div className="sb-row sb-error" style={{ paddingLeft: 6 + (depth + 1) * ROW_INDENT + 14 }}>
                  {err}
                </div>
              )}
            </div>
          );
        })}
      </div>
      {menu.element}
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
