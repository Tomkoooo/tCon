// Other binary files (T-101): name, size and type, with Reveal in Finder and Copy path.
// tCon never asks the OS to open local files, so there is no "open in default app".
import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api } from "../../api";
import { FileIcon } from "../FileIcon";
import { formatSize } from "./mediaKind";

export function BinaryInfo({ path, size }: { path: string; size: number }) {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const [mime, setMime] = useState<string | null>(null);
  useEffect(() => {
    // The type comes from the first bytes; only worth a read for small files.
    if (size > 1024 * 1024) return;
    api
      .fsReadBytes(path)
      .then((f) => setMime(f.mime))
      .catch(() => setMime(null));
  }, [path, size]);
  return (
    <div className="media-info">
      <FileIcon name={name} size={32} />
      <div className="media-info-name">{name}</div>
      <div className="ed-dim">
        {formatSize(size)}
        {mime && mime !== "application/octet-stream" ? ` · ${mime}` : " · binary file"}
      </div>
      <div className="media-info-actions">
        <button className="btn small" onClick={() => void revealItemInDir(path).catch(() => {})}>
          Reveal in Finder
        </button>
        <button className="btn small" onClick={() => void navigator.clipboard.writeText(path)}>
          Copy path
        </button>
      </div>
    </div>
  );
}
