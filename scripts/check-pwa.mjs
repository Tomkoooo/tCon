// Fails if the phone web app bundle (dist-pwa/) contains Tauri code: the pwa must run in a plain
// browser and never ship the desktop bridge. Also checks that its own icons (scripts/pwa-icons.mjs)
// are there and referenced by the page and the manifest. Run by `npm run build:pwa`.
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
// The build stamps its version everywhere an installed copy could look: cache name, meta tag, version.json.
const version = JSON.parse(readFileSync("package.json", "utf8")).version;
const stamp = [];
const sw = readFileSync(join(dir, "sw.js"), "utf8");
if (sw.includes("__TCON_VERSION__")) stamp.push("sw.js still has the __TCON_VERSION__ placeholder");
if (!sw.includes(`"tcon-shell-${version}"`)) stamp.push(`sw.js: cache name is not "tcon-shell-${version}"`);
if (!readFileSync(join(dir, "index.html"), "utf8").includes(`<meta name="tcon-version" content="${version}"`))
  stamp.push(`index.html: no <meta name="tcon-version" content="${version}">`);
try {
  if (JSON.parse(readFileSync(join(dir, "version.json"), "utf8")).version !== version)
    stamp.push("version.json: wrong version");
} catch {
  stamp.push("version.json is missing");
}
// the minifier may use any quote style
const stamped = new RegExp("[\"'`]" + version.replaceAll(".", "\\.") + "[\"'`]");
if (!walk(dir).some((f) => f.includes("assets") && f.endsWith(".js") && stamped.test(readFileSync(f, "utf8"))))
  stamp.push("no bundle contains the stamped version");
if (stamp.length) {
  console.error("check-pwa: version stamp:\n" + stamp.join("\n"));
  process.exit(1);
}

// icons: every referenced file exists, and the variant set is complete
const ICONS = [
  "favicon.svg",
  "favicon.ico",
  "apple-touch-icon.png",
  "icon-192.png",
  "icon-512.png",
  "icon-maskable-512.png",
];
const problems = ICONS.filter((f) => !existsSync(join(dir, f))).map((f) => `${f} is missing (npm run icons:pwa)`);
const manifest = JSON.parse(readFileSync(join(dir, "manifest.webmanifest"), "utf8"));
for (const icon of manifest.icons ?? [])
  if (!existsSync(join(dir, icon.src.replace(/^\//, "")))) problems.push(`manifest icon ${icon.src} is missing`);
if (!manifest.icons?.some((i) => i.purpose?.split(" ").includes("maskable") && i.sizes === "512x512"))
  problems.push("manifest has no maskable 512x512 icon");
if (!manifest.theme_color || !manifest.background_color)
  problems.push("manifest needs theme_color and background_color");
const html = readFileSync(join(dir, "index.html"), "utf8");
for (const ref of ["/favicon.svg", "/favicon.ico", "/apple-touch-icon.png", "/manifest.webmanifest"])
  if (!html.includes(`"${ref}"`)) problems.push(`index.html does not reference ${ref}`);
if (problems.length) {
  console.error("check-pwa: icons:\n" + problems.join("\n"));
  process.exit(1);
}
console.log(`check-pwa: ok (${walk(dir).length} files, no Tauri code, icons ok)`);
