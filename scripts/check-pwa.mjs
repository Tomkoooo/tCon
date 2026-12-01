// Fails if the phone web app bundle (dist-pwa/) contains Tauri code: the pwa must run in a plain
// browser and never ship the desktop bridge. Run by `npm run build:pwa`.
import { readdirSync, readFileSync, statSync, existsSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

const dir = process.argv[2] ?? "dist-pwa";
if (!existsSync(join(dir, "index.html"))) {
  console.error(`check-pwa: ${dir}/index.html is missing, build first`);
  process.exit(1);
}
const FORBIDDEN = [/@tauri-apps/, /__TAURI/, /tauri:\/\//, /plugin:[a-z]+\|/];
const walk = (d) =>
  readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? walk(join(d, f)) : [join(d, f)]));
const bad = [];
for (const f of walk(dir)) {
  if (!/\.(js|html|css|map|webmanifest)$/.test(f)) continue;
  const text = readFileSync(f, "utf8");
  for (const re of FORBIDDEN) if (re.test(text)) bad.push(`${f}: ${re}`);
}
if (bad.length) {
  console.error("check-pwa: Tauri code in the pwa bundle:\n" + bad.join("\n"));
  process.exit(1);
}
console.log(`check-pwa: ok (${walk(dir).length} files, no Tauri code)`);
