// SVG preview next to its text (T-101). Shown through <img> from a blob: URL, so scripts and
// external references inside the SVG never run or load.
import { useEffect, useMemo } from "react";
import "./media.css";

export function SvgPreview({ source }: { source: string }) {
  const url = useMemo(() => URL.createObjectURL(new Blob([source], { type: "image/svg+xml" })), [source]);
  useEffect(() => () => URL.revokeObjectURL(url), [url]);
  return (
    <div className="ed-preview media-stage fit">
      <img className="media-img checker" src={url} alt="SVG preview" />
    </div>
  );
}
