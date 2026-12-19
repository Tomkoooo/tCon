// Which language a file is, by name. The common web/tCon languages ship with the editor; every other
// one comes from `@codemirror/language-data` and is downloaded as its own chunk when first opened.
import type { Extension } from "@codemirror/state";
import { LanguageDescription, StreamLanguage } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { tags } from "@lezer/highlight";
import { javascript } from "@codemirror/lang-javascript";
import { markdown } from "@codemirror/lang-markdown";
import { rust } from "@codemirror/lang-rust";
import { python } from "@codemirror/lang-python";
import { json } from "@codemirror/lang-json";
import { css } from "@codemirror/lang-css";
import { html } from "@codemirror/lang-html";

export interface FileLanguage {
  /** Shown in the editor's status bar. */
  name: string;
  /** Ready immediately. */
  extension?: Extension;
  /** Loaded on demand. */
  load?: () => Promise<Extension>;
}

const baseName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

export function extOf(path: string): string {
  const name = baseName(path);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

export function isMarkdownPath(path: string): boolean {
  const e = extOf(path);
  return e === "md" || e === "markdown" || e === "mdx";
}

/** JSON that allows comments (highlighted as comments, not as errors). */
const isJsonc = (name: string) =>
  /\.(jsonc|code-workspace)$|^([tj]sconfig.*|devcontainer)\.json$|^(settings|keybindings|launch|tasks)\.json$/i.test(
    name,
  );

// File names language-data doesn't know, mapped to the closest language it has.
const ALIASES: [RegExp, string][] = [
  [/\.(zsh|fish)$|^\.(bashrc|bash_profile|bash_aliases|zshrc|zshenv|zprofile|profile)$/i, "Shell"],
  [/^\.env(\..+)?$|^\.(git|docker|npm)ignore$|^(GNU)?[Mm]akefile$|\.mk$/, "Shell"],
  [/^Dockerfile\..+$/, "Dockerfile"],
  [/\.conf$|^\.(gitconfig|gitmodules|editorconfig|npmrc)$/i, "Properties files"],
  [/^(Cargo|poetry|uv)\.lock$/, "TOML"],
  [/\.(plist|xsd|xsl|csproj)$/i, "XML"],
  [/\.(svelte|astro)$/i, "HTML"],
];

function builtin(name: string): FileLanguage | null {
  if (isJsonc(name)) {
    return {
      name: "JSON with Comments",
      load: () =>
        import("@codemirror/legacy-modes/mode/javascript").then((m) =>
          // The mode calls keys "property", which CodeMirror only colors when told what that is.
          StreamLanguage.define({ ...m.json, tokenTable: { property: tags.propertyName } }),
        ),
    };
  }
  switch (extOf(name)) {
    case "js":
    case "mjs":
    case "cjs":
      return { name: "JavaScript", extension: javascript() };
    case "jsx":
      return { name: "JavaScript JSX", extension: javascript({ jsx: true }) };
    case "ts":
    case "mts":
    case "cts":
      return { name: "TypeScript", extension: javascript({ typescript: true }) };
    case "tsx":
      return { name: "TypeScript JSX", extension: javascript({ jsx: true, typescript: true }) };
    case "md":
    case "markdown":
    case "mdx":
      // Fenced code blocks are highlighted in their own language.
      return { name: "Markdown", extension: markdown({ codeLanguages: languages }) };
    case "rs":
      return { name: "Rust", extension: rust() };
    case "py":
      return { name: "Python", extension: python() };
    case "json":
      return { name: "JSON", extension: json() };
    case "css":
      return { name: "CSS", extension: css() };
    case "html":
    case "htm":
      return { name: "HTML", extension: html() };
    default:
      return null;
  }
}

export function languageFor(path: string): FileLanguage {
  const name = baseName(path);
  const known = builtin(name);
  if (known) return known;
  const alias = ALIASES.find(([re]) => re.test(name))?.[1];
  const found = alias
    ? LanguageDescription.matchLanguageName(languages, alias, false)
    : LanguageDescription.matchFilename(languages, name);
  return found ? { name: found.name, load: () => found.load() } : { name: "Plain Text", extension: [] };
}
