// First run: pair this browser with the host. Camera QR scan (bundled jsQR: BarcodeDetector is
// missing on iOS Safari) or paste the link.
import jsQR from "jsqr";
import { useEffect, useRef, useState } from "react";
import { pair, type PairProgress } from "./client";
import { cryptoSupport, savePaired } from "./device";
import { parsePairingLink } from "./protocol";
import { connect } from "./store";

function deviceName(): string {
  const ua = navigator.userAgent;
  const os = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) ? "iPad" : /Android/.test(ua) ? "Android phone" : /Mac/.test(ua) ? "Mac browser" : "Browser";
  return `${os}`;
}

export function Pair() {
  const [link, setLink] = useState("");
  const [name, setName] = useState(deviceName());
  const [progress, setProgress] = useState<PairProgress | null>(null);
  const [scanning, setScanning] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const blocked = cryptoSupport();
  const busy = progress && progress.state !== "error";

  async function go(text: string) {
    setErr(null);
    if (!parsePairingLink(text)) {
      setErr("That isn't a tCon pairing link (it starts with tcon-pair:v1:).");
      return;
    }
    try {
      const paired = await pair(text, name.trim() || "Phone", setProgress);
      savePaired(paired);
      connect(paired);
    } catch (e) {
      setErr((e as Error).message);
      setProgress(null);
    }
  }

  return (
    <main className="screen-pad">
      <h1>Pair with tCon</h1>
      <p className="hint">On the computer: Settings → Remote access → Pair a device. Then scan the QR code or paste the link.</p>
      {blocked && <p className="error" role="alert">{blocked}</p>}
      {!busy && !blocked && (
        <>
          {scanning ? (
            <Scanner
              onResult={(t) => {
                setScanning(false);
                setLink(t);
                void go(t);
              }}
              onClose={() => setScanning(false)}
            />
          ) : (
            <button className="btn primary wide" onClick={() => setScanning(true)}>Scan QR code</button>
          )}
          <label className="field">
            <span>Pairing link</span>
            <textarea value={link} onChange={(e) => setLink(e.target.value)} rows={3} placeholder="tcon-pair:v1:…" autoCapitalize="off" autoCorrect="off" spellCheck={false} />
          </label>
          <label className="field">
            <span>Name of this device</span>
            <input value={name} onChange={(e) => setName(e.target.value)} maxLength={40} />
          </label>
          <button className="btn wide" disabled={!link.trim()} onClick={() => go(link)}>Pair</button>
        </>
      )}
      {busy && <Progress p={progress!} />}
      {err && <p className="error" role="alert">{err}</p>}
    </main>
  );
}

function Progress({ p }: { p: PairProgress }) {
  return (
    <section className="card" aria-live="polite">
      {p.state === "connecting" && <p>Connecting to the host…</p>}
      {p.state === "pending" && (
        <>
          <p><b>Waiting for approval on the computer.</b></p>
          {p.hostFingerprint && <p className="hint">Host fingerprint: <code>{p.hostFingerprint}</code>. Check that it matches the one on the computer.</p>}
          {p.code && (
            <p className="hint">
              For terminal access the computer asks for this code: <b className="code">{p.code}</b>
            </p>
          )}
        </>
      )}
      {p.state === "approved" && <p>Approved. Opening…</p>}
    </section>
  );
}

function Scanner({ onResult, onClose }: { onResult: (t: string) => void; onClose: () => void }) {
  const video = useRef<HTMLVideoElement>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let stream: MediaStream | null = null;
    let raf = 0;
    let dead = false;
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    (async () => {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" }, audio: false });
        if (dead) return stream.getTracks().forEach((t) => t.stop());
        const v = video.current!;
        v.srcObject = stream;
        await v.play();
        const tick = () => {
          if (dead) return;
          if (v.readyState === v.HAVE_ENOUGH_DATA && ctx) {
            canvas.width = v.videoWidth;
            canvas.height = v.videoHeight;
            ctx.drawImage(v, 0, 0);
            const img = ctx.getImageData(0, 0, canvas.width, canvas.height);
            const hit = jsQR(img.data, img.width, img.height, { inversionAttempts: "dontInvert" });
            if (hit && parsePairingLink(hit.data)) return onResult(hit.data);
          }
          raf = requestAnimationFrame(tick);
        };
        tick();
      } catch (e) {
        setErr(`Can't use the camera: ${(e as Error).message}. Paste the link instead.`);
      }
    })();
    return () => {
      dead = true;
      cancelAnimationFrame(raf);
      stream?.getTracks().forEach((t) => t.stop());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div className="scanner">
      <video ref={video} playsInline muted />
      {err && <p className="error">{err}</p>}
      <button className="btn wide" onClick={onClose}>Cancel</button>
    </div>
  );
}
