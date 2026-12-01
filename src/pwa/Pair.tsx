// Pair this browser with the host: camera QR scan (bundled jsQR, since BarcodeDetector is missing on
// iOS Safari) or paste the link. Needs a secure context for the device key (HTTPS or localhost).
import jsQR from "jsqr";
import { useEffect, useRef, useState } from "react";
import { cryptoSupport } from "./device";
import { pairDevice, type PairProgress } from "./pairing";
import { parsePairingLink } from "./protocol";

function deviceName(): string {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua)) return "iPad";
  if (/Android/.test(ua)) return "Android phone";
  return /Mac/.test(ua) ? "Mac browser" : "Browser";
}

export function Pair() {
  const [link, setLink] = useState("");
  const [name, setName] = useState(deviceName());
  const [progress, setProgress] = useState<PairProgress | null>(null);
  const [scanning, setScanning] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const blocked = cryptoSupport();
  const busy = progress !== null;

  async function go(text: string) {
    setErr(null);
    if (!parsePairingLink(text)) {
      setErr("That isn't a tCon pairing link (it starts with tcon-pair:v1:).");
      return;
    }
    try {
      await pairDevice(text, name.trim() || "Phone", setProgress);
      location.reload(); // restart with the session: opens the event stream
    } catch (e) {
      setErr((e as Error).message);
      setProgress(null);
    }
  }

  return (
    <section aria-label="Pair this device">
      <h2>Pair this device</h2>
      <p className="dim">
        On the computer: Settings → Remote → Pair a device. Then scan the QR code or paste the link.
      </p>
      {blocked && (
        <p className="error" role="alert">
          {blocked}
        </p>
      )}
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
            <button type="button" className="btn primary wide" onClick={() => setScanning(true)}>
              Scan QR code
            </button>
          )}
          <label className="lbl" htmlFor="pair-link">
            Pairing link
          </label>
          <textarea
            id="pair-link"
            value={link}
            onChange={(e) => setLink(e.target.value)}
            rows={3}
            placeholder="tcon-pair:v1:…"
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
          />
          <label className="lbl" htmlFor="pair-name">
            Name of this device
          </label>
          <input id="pair-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={40} />
          <button type="button" className="btn wide" disabled={!link.trim()} onClick={() => void go(link)}>
            Pair
          </button>
        </>
      )}
      {progress && <Progress p={progress} />}
      {err && (
        <p className="error" role="alert">
          {err}
        </p>
      )}
    </section>
  );
}

function Progress({ p }: { p: PairProgress }) {
  return (
    <div aria-live="polite">
      {p.state === "connecting" && <p>Connecting to the host…</p>}
      {p.state === "pending" && (
        <>
          <p>
            <b>Waiting for approval on the computer.</b>
          </p>
          <p className="dim">
            Check that the device on the computer shows this fingerprint: <code>{p.fingerprint}</code>
          </p>
        </>
      )}
      {p.state === "approved" && <p>Approved. Opening…</p>}
    </div>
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
      <button className="btn wide" onClick={onClose}>
        Cancel
      </button>
    </div>
  );
}
