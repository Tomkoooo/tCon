// Dropping files from Finder onto a terminal pastes their paths into it (Claude Code turns a
// pasted image path into an attachment). Tauri's native drag-drop handler receives file drops
// for the whole window, so the HTML drop event never sees them: we map the drop position to
// the terminal pane under it, or to the file-tree folder under it (the files are copied there).
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api } from "../api";
import { announce, noticeFor, treeTargetAt } from "../components/sidebar/treeDnd";
import { useWorkspace } from "../store/workspace";
import { pathsForTerminal } from "./quotePath";
import { terminals } from "./registry";

type Target = { kind: "pane"; el: HTMLElement; paneId: string } | { kind: "dir"; el: HTMLElement; dir: string };

function targetAt(pos: { x: number; y: number }): Target | null {
  // Positions are physical pixels.
  const r = window.devicePixelRatio || 1;
  const under = document.elementFromPoint(pos.x / r, pos.y / r);
  const pane = under?.closest<HTMLElement>("[data-pane-id]");
  if (pane?.dataset.paneId) return { kind: "pane", el: pane, paneId: pane.dataset.paneId };
  const t = treeTargetAt(under);
  return t ? { kind: "dir", ...t } : null;
}

/** Paste text into a terminal pane and focus it (used by file drops and tree-row drags). */
export function pasteIntoPane(paneId: string, text: string): boolean {
  if (!text || !terminals.paste(paneId, text)) return false;
  const ws = useWorkspace.getState();
  const project = Object.values(ws.projects).find((p) => p.panes[paneId]);
  if (project) ws.focusPane(project.id, paneId);
  terminals.focus(paneId);
  return true;
}

let current: HTMLElement | null = null;
function highlight(el: HTMLElement | null) {
  if (current === el) return;
  current?.classList.remove("file-drop");
  current = el;
  current?.classList.add("file-drop");
}

/** Install once (App). Returns a cleanup function. */
export function installFileDrop(): () => void {
  let unlisten: (() => void) | null = null;
  let disposed = false;
  getCurrentWebview()
    .onDragDropEvent(({ payload }) => {
      if (payload.type === "leave") return highlight(null);
      if (payload.type === "enter" || payload.type === "over") return highlight(targetAt(payload.position)?.el ?? null);
      if (payload.type !== "drop") return;
      const target = targetAt(payload.position);
      highlight(null);
      if (!target || payload.paths.length === 0) return;
      if (target.kind === "pane") {
        pasteIntoPane(target.paneId, pathsForTerminal(payload.paths));
        return;
      }
      // Dropped on the file tree: copy in, never move, so nothing is lost from the source.
      api
        .fsImport(payload.paths, target.dir)
        .then((r) => {
          const n = noticeFor("Added", r);
          if (n) announce(n);
        })
        .catch((e) => announce({ text: String(e), error: true }));
    })
    .then((f) => {
      if (disposed) f();
      else unlisten = f;
    })
    .catch(() => {});
  return () => {
    disposed = true;
    unlisten?.();
    highlight(null);
  };
}
