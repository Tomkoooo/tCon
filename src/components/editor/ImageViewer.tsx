// Images in the editor area (T-101): fit or zoom (⌘-scroll too), on a checkerboard so
// transparency shows; reloads when the file changes on disk.
import { useEffect, useMemo, useState } from "react";
import { Breadcrumb } from "./Breadcrumb";
import { bytesBlob, formatSize } from "./mediaKind";
import { useFileBytes } from "./useFileBytes";
import "./media.css";

const STEPS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 8];

export function ImageViewer({ path, root }: { path: string; root: string }) {
  const [state] = useFileBytes(path, root);
  const [zoom, setZoom] = useState<"fit" | number>("fit");
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const url = useMemo(
    () => (state.kind === "ready" ? URL.createObjectURL(bytesBlob(state.file.base64, state.file.mime)) : null),
    [state],
  );
  useEffect(() => () => void (url && URL.revokeObjectURL(url)), [url]);

  const step = (dir: 1 | -1) =>
    setZoom((z) => {
      const cur = z === "fit" ? 1 : z;
      const next = dir > 0 ? STEPS.find((s) => s > cur + 1e-6) : [...STEPS].reverse().find((s) => s < cur - 1e-6);
      return next ?? cur;
    });

  return (
    <div className="ed-root">
      <Breadcrumb path={path} root={root}>
        {natural && (
          <span className="ed-dim">
            {natural.w} × {natural.h}
          </span>
        )}
        {state.kind === "ready" && <span className="ed-dim">{formatSize(state.file.size)}</span>}
        <div className="ed-seg" role="group" aria-label="Zoom">
          <button className={`ed-seg-btn${zoom === "fit" ? " ed-seg-active" : ""}`} onClick={() => setZoom("fit")}>
            Fit
          </button>
          <button className={`ed-seg-btn${zoom === 1 ? " ed-seg-active" : ""}`} onClick={() => setZoom(1)}>
            100%
          </button>
          <button className="ed-seg-btn" aria-label="Zoom out" onClick={() => step(-1)}>
            −
          </button>
          <button className="ed-seg-btn" aria-label="Zoom in" onClick={() => step(1)}>
            +
          </button>
        </div>
      </Breadcrumb>
      <div
        className={`media-stage${zoom === "fit" ? " fit" : ""}`}
        onWheel={(e) => {
          if (!e.metaKey && !e.ctrlKey) return;
          e.preventDefault();
          step(e.deltaY < 0 ? 1 : -1);
        }}
      >
        {state.kind === "loading" && <div className="ed-message">Loading…</div>}
        {state.kind === "error" && <div className="ed-message ed-message-error">{state.message}</div>}
        {state.kind === "tooLarge" && (
          <div className="ed-message">Image is too large to show ({formatSize(state.size)}).</div>
        )}
        {url && (
          <img
            className="media-img checker"
            src={url}
            alt={path.slice(path.lastIndexOf("/") + 1)}
            style={zoom === "fit" || !natural ? undefined : { width: natural.w * zoom, height: natural.h * zoom }}
            onLoad={(e) => setNatural({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          />
        )}
      </div>
    </div>
  );
}
