import assert from "node:assert/strict";
import { test } from "node:test";
import { detectIndent } from "../src/components/editor/indent.ts";
import { languageFor } from "../src/components/editor/languages.ts";

test("files get their language by name", () => {
  const cases = {
    "/p/a.go": "Go",
    "/p/a.tsx": "TypeScript JSX",
    "/p/tsconfig.json": "JSON with Comments",
    "/p/package.json": "JSON",
    "/p/Dockerfile.dev": "Dockerfile",
    "/p/.zshrc": "Shell",
    "/p/.env.local": "Shell",
    "/p/Cargo.lock": "TOML",
    "/p/a.yml": "YAML",
    "/p/LICENSE": "Plain Text",
  };
  for (const [path, name] of Object.entries(cases)) assert.equal(languageFor(path).name, name, path);
});

test("on-demand languages load", async () => {
  for (const path of ["a.go", "a.sh", "tsconfig.json", "a.svelte"]) assert.ok(await languageFor(path).load?.(), path);
});

test("indentation is detected from the content", () => {
  assert.deepEqual(detectIndent("a {\n    b {\n        c\n    }\n}\n", "CSS"), { tabs: false, size: 4 });
  assert.deepEqual(detectIndent("a\n\tb\n\tc\n", "Plain Text"), { tabs: true, size: 4 });
  assert.deepEqual(detectIndent("/**\n * doc\n */\nx {\n  y\n}\n", "CSS"), { tabs: false, size: 2 });
  assert.deepEqual(detectIndent("", "Go"), { tabs: true, size: 4 });
  assert.deepEqual(detectIndent("", "Python"), { tabs: false, size: 4 });
});
