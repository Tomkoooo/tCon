// Dragging Explorer rows (T-52, several at once since T-100).
import { useCallback, useRef, useState } from "react";
import type { MutableRefObject } from "react";
import { api } from "../../api";
import type { FsEntry } from "../../types";
import { refreshWorkspace } from "../../refresh";
import { pasteIntoPane } from "../../terminal/fileDrop";
import { pathsForTerminal } from "../../terminal/quotePath";
import { announce, noticeFor, treeTargetAt } from "./treeDnd";
import { parentDir } from "./gitDecor";
import { targetsFor } from "./treeSelection";
import type { Selection } from "./treeSelection";

const DRAG_THRESHOLD = 5;
const HOVER_EXPAND_MS = 600;

export function useTreeDrag(
  root: string,
  selRef: MutableRefObject<Selection>,
  expandedRef: MutableRefObject<Set<string>>,
  setExpanded: (path: string, open: boolean) => void,
) {
  const [dragging, setDragging] = useState<string | null>(null);
  // A drag that just ended must not also count as a click on the row it ended on.
  const suppressClick = useRef(false);

  // Drag a row: onto a folder = move (Option = copy), onto a terminal = paste its path, out of the
  // window = native OS drag (Finder, other apps). Pointer events instead of HTML5 drag and drop,
  // so it behaves the same whatever the native drag-drop handler does with the webview.
  const startDrag = useCallback(
    (e: React.PointerEvent, entry: FsEntry) => {
      if (e.button !== 0 || e.metaKey || e.shiftKey) return;
      const src = entry.path;
      // Dragging a selected row drags the whole selection.
      const srcs = targetsFor(selRef.current, src);
      const start = { x: e.clientX, y: e.clientY };
      let active = false;
      let hl: HTMLElement | null = null;
      let hoverDir: string | null = null;
      let hoverTimer: ReturnType<typeof setTimeout> | undefined;
      let ghost: HTMLElement | null = null;

      const valid = (dir: string, copy: boolean) =>
        srcs.every((s) => dir !== s && !dir.startsWith(`${s}/`)) && (copy || srcs.some((s) => parentDir(s) !== dir));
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
        api.fsDragOut(srcs).catch((err) => announce({ text: String(err), error: true }));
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
          ghost.textContent = srcs.length > 1 ? `${srcs.length} items` : entry.name;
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
          pasteIntoPane(pane.dataset.paneId, pathsForTerminal(srcs));
          return;
        }
        if (!t || !valid(t.dir, ev.altKey)) return;
        const copy = ev.altKey;
        const op = copy ? api.fsCopy(srcs, t.dir) : api.fsMove(srcs, t.dir);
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
    [root, setExpanded, selRef, expandedRef],
  );

  return { startDrag, dragging, suppressClick };
}
