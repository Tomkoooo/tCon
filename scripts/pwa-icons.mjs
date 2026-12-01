// Renders every icon of the phone/web app (pwa/public/) from one source, assets/icons/pwa/tcon_remote.svg:
// the tCon mark with a "remote" badge, so the installed web app can't be mistaken for the desktop app.
// Run `npm run icons:pwa` after editing the source and commit the outputs.
// PNGs are rendered by the Tauri CLI (`tauri icon -p`, resvg); the .ico is packed from PNGs here.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const SOURCE = "assets/icons/pwa/tcon_remote.svg";
const OUT = "pwa/public";
// opaque background for icons the OS crops or would fill with black (maskable, Apple touch)
const PLATE = "#F4F2FF";
const tauri = join("node_modules", ".bin", process.platform === "win32" ? "tauri.cmd" : "tauri");

const source = readFileSync(SOURCE, "utf8");
const inner = source.replace(/^[\s\S]*?<svg[^>]*>/, "").replace(/<\/svg>\s*$/, "");

/** The source mark scaled by `scale` around the center, on an opaque square plate. */
const onPlate = (scale) =>
  `<svg width="512" height="512" viewBox="0 0 512 512" fill="none" xmlns="http://www.w3.org/2000/svg">
<rect width="512" height="512" fill="${PLATE}"/>
<g transform="translate(256 256) scale(${scale}) translate(-256 -256)">${inner}</g>
</svg>
`;

const tmp = mkdtempSync(join(tmpdir(), "tcon-pwa-icons-"));
try {
  /** Renders `svgText` at the given sizes; returns the path of each size's PNG. */
  const render = (name, svgText, sizes) => {
    const svg = join(tmp, `${name}.svg`);
    const dir = join(tmp, name);
    writeFileSync(svg, svgText);
    execFileSync(tauri, ["icon", svg, "-o", dir, "-p", sizes.join(",")], { stdio: "ignore" });
    return Object.fromEntries(sizes.map((s) => [s, join(dir, `${s}x${s}.png`)]));
  };

  const any = render("any", source, [16, 32, 48, 192, 512]);
  // maskable: the mark must stay inside the central circle of radius 40% (the "safe zone")
  const maskable = render("maskable", onPlate(0.6), [512]);
  // iOS rounds the corners itself and shows transparency as black
  const touch = render("touch", onPlate(0.82), [180]);

  copyFileSync(SOURCE, join(OUT, "favicon.svg"));
  copyFileSync(any[192], join(OUT, "icon-192.png"));
  copyFileSync(any[512], join(OUT, "icon-512.png"));
  copyFileSync(maskable[512], join(OUT, "icon-maskable-512.png"));
  copyFileSync(touch[180], join(OUT, "apple-touch-icon.png"));
  writeFileSync(join(OUT, "favicon.ico"), packIco([16, 32, 48].map((s) => [s, readFileSync(any[s])])));
  console.log(
    `pwa-icons: wrote favicon.svg/.ico, apple-touch-icon.png, icon-192/512.png, icon-maskable-512.png to ${OUT}/`,
  );
} finally {
  rmSync(tmp, { recursive: true, force: true });
}

/** An .ico file with PNG-compressed images (supported since Windows Vista and by every browser). */
function packIco(images) {
  const header = Buffer.alloc(6 + 16 * images.length);
  header.writeUInt16LE(0, 0); // reserved
  header.writeUInt16LE(1, 2); // type: icon
  header.writeUInt16LE(images.length, 4);
  let offset = header.length;
  images.forEach(([size, png], i) => {
    const e = 6 + 16 * i;
    header.writeUInt8(size >= 256 ? 0 : size, e);
    header.writeUInt8(size >= 256 ? 0 : size, e + 1);
    header.writeUInt8(0, e + 2); // palette colors
    header.writeUInt8(0, e + 3); // reserved
    header.writeUInt16LE(1, e + 4); // color planes
    header.writeUInt16LE(32, e + 6); // bits per pixel
    header.writeUInt32LE(png.length, e + 8);
    header.writeUInt32LE(offset, e + 12);
    offset += png.length;
  });
  return Buffer.concat([header, ...images.map(([, png]) => png)]);
}
