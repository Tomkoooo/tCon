// Explorer file actions (T-100): the context menu and what each entry does.
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api } from "../../api";
import type { MenuItem } from "../ContextMenu";
import { writeText } from "../workbench/clipboard";
import { refreshWorkspace } from "../../refresh";
import { announce } from "./treeDnd";
import { parentDir } from "./gitDecor";
import { relativePath } from "./treeSelection";

export type TreeEdit = { kind: "new"; dir: string; isDir: boolean } | { kind: "rename"; path: string };

const plural = (n: number) => `${n} item${n === 1 ? "" : "s"}`;
const report = (err: unknown) => announce({ text: String(err), error: true });

export function trash(root: string, paths: string[]) {
  if (!paths.length) return;
  api
    .fsTrash(paths)
    .then((r) => {
      const done = r.done.length ? `Moved ${plural(r.done.length)} to the Trash` : "";
      if (r.errors.length) announce({ text: [done, r.errors[0]].filter(Boolean).join(". "), error: true });
      else if (done) announce({ text: done });
    })
    .catch(report)
    .finally(() => refreshWorkspace(root));
}

/** "name copy.ext" next to each item (the same rule as ⌥-dragging onto its own folder). */
export function duplicate(root: string, paths: string[]) {
  Promise.all(paths.map((p) => api.fsCopy([p], parentDir(p))))
    .then((rs) => {
      const errors = rs.flatMap((r) => r.errors);
      const done = rs.reduce((n, r) => n + r.done.length, 0);
      announce(errors.length ? { text: errors[0], error: true } : { text: `Duplicated ${plural(done)}` });
    })
    .catch(report)
    .finally(() => refreshWorkspace(root));
}

export interface MenuCtx {
  root: string;
  /** The row the menu was opened on; null for the empty area (the project root). */
  path: string | null;
  isDir: boolean;
  /** What the actions act on (the selection, or just this row). */
  targets: string[];
  edit(e: TreeEdit): void;
}

export function treeMenu({ root, path, isDir, targets, edit }: MenuCtx): MenuItem[] {
  const dir = path === null ? root : isDir ? path : parentDir(path);
  const items: MenuItem[] = [
    { label: "New File…", action: () => edit({ kind: "new", dir, isDir: false }) },
    { label: "New Folder…", action: () => edit({ kind: "new", dir, isDir: true }) },
  ];
  if (path !== null) {
    const many = targets.length > 1;
    items.push(
      "sep",
      { label: "Rename…", hint: "F2", disabled: many, action: () => edit({ kind: "rename", path }) },
      { label: many ? `Duplicate ${targets.length} Items` : "Duplicate", action: () => duplicate(root, targets) },
      {
        label: many ? `Move ${targets.length} Items to Trash` : "Move to Trash",
        hint: "⌘⌫",
        danger: true,
        action: () => trash(root, targets),
      },
    );
  }
  const copyTargets = path === null ? [root] : targets;
  items.push(
    "sep",
    {
      label: copyTargets.length > 1 ? "Copy Paths" : "Copy Path",
      action: () => void writeText(copyTargets.join("\n")),
    },
    {
      label: copyTargets.length > 1 ? "Copy Relative Paths" : "Copy Relative Path",
      action: () => void writeText(copyTargets.map((p) => relativePath(root, p)).join("\n")),
    },
    { label: "Reveal in Finder", action: () => void revealItemInDir(copyTargets[0]).catch(report) },
  );
  return items;
}
