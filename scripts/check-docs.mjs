// Docs check (npm run check:docs, run in CI). Offline, no dependencies.
//  1. Relative links and #anchors in README.md, CONTRIBUTING.md and docs/**/*.md resolve.
//  2. docs/ has no local paths (/Users/, /home/<name>), no IPv4 addresses except loopback and 0.0.0.0,
//     and no real tailnet names (<name>.ts.net must use a <placeholder>).
//  3. Every `guide:` in src/components/help/helpContent.ts points to an existing page in docs/.
import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const errors = [];
const err = (file, line, msg) => errors.push(`${relative(root, file)}${line ? `:${line}` : ""}: ${msg}`);

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p));
    else if (name.endsWith(".md")) out.push(p);
  }
  return out;
}

const docsDir = join(root, "docs");
const files = [join(root, "README.md"), join(root, "CONTRIBUTING.md"), ...walk(docsDir)].filter(existsSync);

/** GitHub's heading anchor: lower case, drop punctuation, spaces to dashes. */
function slug(h) {
  return h
    .trim()
    .toLowerCase()
    .replace(/`/g, "")
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/g, "-");
}

const anchorCache = new Map();
function anchors(file) {
  if (anchorCache.has(file)) return anchorCache.get(file);
  const set = new Set();
  let fence = false;
  for (const line of readFileSync(file, "utf8").split("\n")) {
    if (/^\s*```/.test(line)) fence = !fence;
    const m = !fence && /^#{1,6}\s+(.*?)\s*#*\s*$/.exec(line);
    if (m) set.add(slug(m[1].replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")));
  }
  anchorCache.set(file, set);
  return set;
}

for (const file of files) {
  const text = readFileSync(file, "utf8");
  const lines = text.split("\n");
  let fence = false;
  lines.forEach((line, i) => {
    if (/^\s*```/.test(line)) fence = !fence;
    if (fence) return;
    const noCode = line.replace(/`[^`]*`/g, "");
    for (const m of noCode.matchAll(
      /!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)|<(?:img|a)\s[^>]*?(?:src|href)="([^"]+)"/g,
    )) {
      const target = m[1] ?? m[2];
      if (/^(https?:|mailto:|data:)/.test(target)) continue;
      const [path, hash] = target.split("#");
      const dest = path ? resolve(dirname(file), decodeURIComponent(path)) : file;
      if (!dest.startsWith(root + sep) && dest !== root) {
        err(file, i + 1, `link leaves the repository: ${target}`);
        continue;
      }
      if (!existsSync(dest)) {
        err(file, i + 1, `broken link: ${target}`);
        continue;
      }
      if (hash && dest.endsWith(".md") && !anchors(dest).has(hash.toLowerCase()))
        err(file, i + 1, `missing anchor: ${target}`);
    }
  });
}

// 2. Nothing private in docs/ (and the README)
const privateChecks = [
  [/\/Users\/[A-Za-z0-9._-]+/, "local path /Users/…"],
  [/\/home\/(?!tcon\b)[A-Za-z0-9._-]+/, "local path /home/<name>"],
  [/\b(?!127\.0\.0\.1\b|0\.0\.0\.0\b)\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b/, "IP address"],
  [/\b(?!<)[a-z0-9-]+\.ts\.net\b/i, "tailnet name (use <host>.<tailnet>.ts.net)"],
  [/\b[a-z0-9-]+\.tail[0-9a-f]+\.ts\.net\b/i, "tailnet name"],
];
for (const file of [...walk(docsDir), join(root, "README.md")]) {
  readFileSync(file, "utf8")
    .split("\n")
    .forEach((line, i) => {
      for (const [re, what] of privateChecks) {
        const hit = re.exec(line);
        if (hit && !/^\s*\|?\s*Version/i.test(line)) err(file, i + 1, `${what}: "${hit[0]}"`);
      }
    });
}

// 3. Help <-> guides
const help = readFileSync(join(root, "src/components/help/helpContent.ts"), "utf8");
const guides = [...help.matchAll(/guide:\s*"([^"]+)"/g)].map((m) => m[1]);
if (guides.length === 0) err(join(root, "src/components/help/helpContent.ts"), 0, "no section has a guide page");
for (const g of guides)
  if (!existsSync(join(docsDir, g)))
    err(join(root, "src/components/help/helpContent.ts"), 0, `guide page docs/${g} does not exist`);

// every page must be reachable from docs/README.md
const index = readFileSync(join(docsDir, "README.md"), "utf8");
for (const f of walk(docsDir)) {
  const rel = relative(docsDir, f).split(sep).join("/");
  if (rel === "README.md" || rel.startsWith("screenshots/")) continue;
  if (!index.includes(`](${rel})`)) err(join(docsDir, "README.md"), 0, `does not link to ${rel}`);
}

if (errors.length) {
  console.error(`check:docs found ${errors.length} problem(s):\n${errors.map((e) => "  " + e).join("\n")}`);
  process.exit(1);
}
console.log(`check:docs OK: ${files.length} files, ${guides.length} Help guide links.`);
