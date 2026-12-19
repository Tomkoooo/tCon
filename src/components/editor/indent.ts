// VS Code-like indentation: detect what a file uses, and draw guides at each level.
import { indentUnit } from "@codemirror/language";
import { EditorState, RangeSetBuilder } from "@codemirror/state";
import type { Extension } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin } from "@codemirror/view";
import type { DecorationSet, ViewUpdate } from "@codemirror/view";

export interface Indent {
  tabs: boolean;
  size: number;
}

const DEFAULT_TAB_SIZE = 4;

/** Guess from the content; `language` decides for files with no indented line. */
export function detectIndent(content: string, language: string): Indent {
  let tabbed = 0;
  let spaced = 0;
  let previous = 0;
  const steps = new Map<number, number>();
  for (const line of content.split("\n", 2000)) {
    if (!line.trim()) continue;
    if (line.startsWith("\t")) {
      tabbed++;
      continue;
    }
    const width = line.length - line.replace(/^ +/, "").length;
    // " * …" continuation lines of block comments are aligned, not indented.
    if (line[width] === "*") continue;
    if (width > 0) spaced++;
    const step = width - previous;
    if (step >= 2 && step <= 8) steps.set(step, (steps.get(step) ?? 0) + 1);
    previous = width;
  }
  if (tabbed > spaced) return { tabs: true, size: DEFAULT_TAB_SIZE };
  const best = [...steps].sort((a, b) => b[1] - a[1] || a[0] - b[0])[0]?.[0];
  if (best) return { tabs: false, size: best };
  if (language === "Go") return { tabs: true, size: DEFAULT_TAB_SIZE };
  return { tabs: false, size: ["Python", "Rust", "Java", "C#", "PHP", "Swift", "Kotlin"].includes(language) ? 4 : 2 };
}

const guide = Decoration.mark({ class: "cm-indent-guide" });

function guides(view: EditorView, { tabs, size }: Indent): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const step = tabs ? 1 : size;
  const char = tabs ? "\t" : " ";
  for (const { from, to } of view.visibleRanges) {
    for (let pos = from; pos <= to;) {
      const line = view.state.doc.lineAt(pos);
      let width = 0;
      while (line.text[width] === char) width++;
      for (let at = 0; at + step <= width; at += step) builder.add(line.from + at, line.from + at + step, guide);
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

export function indentation(indent: Indent): Extension {
  return [
    indentUnit.of(indent.tabs ? "\t" : " ".repeat(indent.size)),
    EditorState.tabSize.of(indent.size),
    ViewPlugin.fromClass(
      class {
        decorations: DecorationSet;
        constructor(view: EditorView) {
          this.decorations = guides(view, indent);
        }
        update(u: ViewUpdate) {
          if (u.docChanged || u.viewportChanged) this.decorations = guides(u.view, indent);
        }
      },
      { decorations: (v) => v.decorations },
    ),
  ];
}
