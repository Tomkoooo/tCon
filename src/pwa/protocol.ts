// Pairing and session signing of the host (crates/tcon-host/src/devices.rs + remote.rs), device side.
// Pure functions on bytes and strings so they run in the browser and in node tests.

const enc = new TextEncoder();
const PAIR_TAG = enc.encode("tcon-pair-v1");
/** What a device signs to open a session (`SESSION_BODY` in remote.rs). */
export const SESSION_BODY = "tcon-session-v1";
const REQ_TAG = enc.encode("tcon-req-v1");

export function b64url(bytes: Uint8Array): string {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function unb64url(s: string): Uint8Array {
  const pad = "=".repeat((4 - (s.length % 4)) % 4);
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + pad);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

function concat(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

export async function sha256(data: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", data as BufferSource));
}

/** Device id: first 16 bytes of SHA-256(public key), hex. */
export async function deviceId(pub: Uint8Array): Promise<string> {
  return hex((await sha256(pub)).slice(0, 16));
}

export interface PairingLink {
  hostPublic: Uint8Array;
  secret: Uint8Array;
}

/** `tcon-pair:v1:<host-pubkey>.<secret>`, both url-safe base64 of 32 bytes. */
export function parsePairingLink(text: string): PairingLink | null {
  const t = text.trim();
  const m = /^tcon-pair:v1:([A-Za-z0-9_-]{43})\.([A-Za-z0-9_-]{43})$/.exec(t);
  if (!m) return null;
  return { hostPublic: unb64url(m[1]), secret: unb64url(m[2]) };
}

/** The proof that ties the one-time secret to this device key. */
export async function pairProof(secret: Uint8Array, host: Uint8Array, device: Uint8Array): Promise<Uint8Array> {
  return sha256(concat(PAIR_TAG, secret, host, device));
}

/** What the device signs when pairing: the tag followed by the proof. */
export const pairSigned = (proof: Uint8Array) => concat(PAIR_TAG, proof);

function u32be(n: number): Uint8Array {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, n);
  return b;
}
function u64be(n: number): Uint8Array {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, BigInt(n));
  return b;
}
function i64be(n: number): Uint8Array {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigInt64(0, BigInt(n));
  return b;
}

/** The bytes a request signature covers (`request_bytes` in devices.rs). */
export async function requestBytes(
  host: Uint8Array,
  id: string,
  counter: number,
  ts: number,
  body: string,
): Promise<Uint8Array> {
  const idBytes = enc.encode(id);
  return concat(
    REQ_TAG,
    host,
    u32be(idBytes.length),
    idBytes,
    u64be(counter),
    i64be(ts),
    await sha256(enc.encode(body)),
  );
}
