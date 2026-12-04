// PDFs in the editor area (T-101), rendered with pdf.js on canvas (works in WKWebView and
// WebKitGTK, no CSP change: the worker is a bundled 'self' script and pdf.js 6 never uses eval). Pages
// render when they scroll into view; text can be selected and copied. pdf.js loads only when a
// PDF opens.
import { useEffect, useRef, useState } from "react";
import type { PDFDocumentProxy } from "pdfjs-dist/legacy/build/pdf.mjs";
import { Breadcrumb } from "./Breadcrumb";
import { base64Bytes, formatSize } from "./mediaKind";
import { useFileBytes } from "./useFileBytes";
import "./media.css";

type Pdfjs = typeof import("pdfjs-dist/legacy/build/pdf.mjs");
let pdfjs: Promise<Pdfjs> | null = null;
function loadPdfjs(): Promise<Pdfjs> {
  return (pdfjs ??= Promise.all([
    import("pdfjs-dist/legacy/build/pdf.mjs"),
    import("pdfjs-dist/legacy/build/pdf.worker.min.mjs?url"),
  ]).then(([lib, worker]) => {
    lib.GlobalWorkerOptions.workerSrc = worker.default;
    return lib;
  }));
}

export function PdfViewer({ path, root }: { path: string; root: string }) {
  const [state] = useFileBytes(path, root);
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [zoom, setZoom] = useState<"fit" | number>("fit");
  const [width, setWidth] = useState(0);
  const [pageWidth, setPageWidth] = useState(612);
  const [current, setCurrent] = useState(1);
  const stage = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (state.kind !== "ready") return;
    let cancelled = false;
    let task: { destroy(): Promise<void> } | null = null;
    setError(null);
    void loadPdfjs()
      .then((lib) => {
        // pdf.js 6 has no eval path at all, so the strict CSP needs nothing extra.
        const t = lib.getDocument({ data: base64Bytes(state.file.base64) });
        task = t;
        return t.promise;
      })
      .then(async (d) => {
        if (cancelled) return;
        const first = await d.getPage(1);
        setPageWidth(first.getViewport({ scale: 1 }).width);
        setDoc(d);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        // pdf.js names the error of an encrypted file PasswordException.
        const locked = (e as { name?: string } | null)?.name === "PasswordException";
        setError(locked ? "This PDF is encrypted and can't be shown." : `Can't show this PDF: ${String(e)}`);
      });
    return () => {
      cancelled = true;
      void task?.destroy();
      setDoc(null);
    };
  }, [state]);

  useEffect(() => {
    const el = stage.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fitScale = width > 0 ? Math.max(0.2, (width - 32) / pageWidth) : 1;
  const scale = zoom === "fit" ? fitScale : zoom;
  const step = (f: number) => setZoom(Math.min(5, Math.max(0.25, Math.round(scale * f * 100) / 100)));

  return (
    <div className="ed-root">
      <Breadcrumb path={path} root={root}>
        {doc && (
          <span className="ed-dim">
            Page {current} of {doc.numPages}
          </span>
        )}
        {state.kind === "ready" && <span className="ed-dim">{formatSize(state.file.size)}</span>}
        <div className="ed-seg" role="group" aria-label="Zoom">
          <button className={`ed-seg-btn${zoom === "fit" ? " ed-seg-active" : ""}`} onClick={() => setZoom("fit")}>
            Fit width
          </button>
          <button className="ed-seg-btn" aria-label="Zoom out" onClick={() => step(1 / 1.25)}>
            −
          </button>
          <span className="ed-seg-btn ed-dim">{Math.round(scale * 100)}%</span>
          <button className="ed-seg-btn" aria-label="Zoom in" onClick={() => step(1.25)}>
            +
          </button>
        </div>
      </Breadcrumb>
      <div ref={stage} className="media-stage pdf-stage">
        {state.kind === "loading" && <div className="ed-message">Loading…</div>}
        {state.kind === "error" && <div className="ed-message ed-message-error">{state.message}</div>}
        {state.kind === "tooLarge" && (
          <div className="ed-message">PDF is too large to show ({formatSize(state.size)}).</div>
        )}
        {error && <div className="ed-message ed-message-error">{error}</div>}
        {doc &&
          Array.from({ length: doc.numPages }, (_, i) => (
            <PdfPage key={i} doc={doc} num={i + 1} scale={scale} guessWidth={pageWidth} onVisible={setCurrent} />
          ))}
      </div>
    </div>
  );
}

function PdfPage({
  doc,
  num,
  scale,
  guessWidth,
  onVisible,
}: {
  doc: PDFDocumentProxy;
  num: number;
  scale: number;
  guessWidth: number;
  onVisible(n: number): void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: guessWidth * scale, h: guessWidth * 1.294 * scale });
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const io = new IntersectionObserver(
      ([e]) => {
        setVisible(e.isIntersecting);
        if (e.isIntersecting && e.intersectionRatio > 0.3) onVisible(num);
      },
      { rootMargin: "400px 0px", threshold: [0, 0.3] },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [num, onVisible]);

  useEffect(() => {
    if (!visible) return;
    const el = box.current;
    if (!el) return;
    let cancelled = false;
    let task: { cancel(): void } | null = null;
    void (async () => {
      const lib = await loadPdfjs();
      const page = await doc.getPage(num);
      if (cancelled) return;
      const vp = page.getViewport({ scale });
      setSize({ w: vp.width, h: vp.height });
      const dpr = window.devicePixelRatio || 1;
      const canvas = document.createElement("canvas");
      canvas.width = Math.floor(vp.width * dpr);
      canvas.height = Math.floor(vp.height * dpr);
      canvas.style.width = `${vp.width}px`;
      canvas.style.height = `${vp.height}px`;
      const render = page.render({
        canvas,
        viewport: vp,
        transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined,
      });
      task = render;
      await render.promise;
      if (cancelled) return;
      const text = document.createElement("div");
      text.className = "textLayer";
      const layer = new lib.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport: vp });
      await layer.render();
      if (cancelled) return;
      el.style.setProperty("--total-scale-factor", String(scale));
      el.style.setProperty("--scale-factor", String(scale));
      el.replaceChildren(canvas, text);
    })().catch(() => {
      /* cancelled or a broken page: leave the placeholder */
    });
    return () => {
      cancelled = true;
      task?.cancel();
    };
  }, [doc, num, scale, visible]);

  return <div ref={box} className="pdf-page" style={{ width: size.w, height: size.h }} />;
}
