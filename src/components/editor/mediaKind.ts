// Which viewer a file opens in (T-101): images and PDFs get viewers, SVG keeps its text editor
// with a preview, everything else the text editor (binary files show an info panel there).
export type MediaKind = "image" | "svg" | "pdf";

const IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "avif"]);

export function mediaKindOf(path: string): MediaKind | null {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return null; // no extension, or a dotfile like ".png"
  const ext = name.slice(dot + 1).toLowerCase();
  if (IMAGE.has(ext)) return "image";
  if (ext === "svg") return "svg";
  if (ext === "pdf") return "pdf";
  return null;
}

/** base64 → Blob (for a `blob:` URL the CSP allows in `img-src`). */
export function bytesBlob(base64: string, mime: string): Blob {
  return new Blob([base64Bytes(base64) as BlobPart], { type: mime });
}

export function base64Bytes(base64: string): Uint8Array {
  const bin = atob(base64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
