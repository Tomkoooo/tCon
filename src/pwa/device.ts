// The device's identity: an Ed25519 key that never leaves the browser (WebCrypto, non-extractable,
// kept in IndexedDB), plus what we know about the host we paired with.
import {
  b64url,
  deviceId,
  pairProof,
  pairSigned,
  requestBytes,
  SESSION_BODY,
  unb64url,
  type PairingLink,
} from "./protocol";

const DB = "tcon-pwa";
const STORE = "kv";
const HOST_KEY = "tcon.pwa.host";
const COUNTER_KEY = "tcon.pwa.counter";

export interface PairedHost {
  /** host public key, url-safe base64 */
  hostPublic: string;
  deviceId: string;
  name: string;
}

/** WebCrypto, Ed25519 and IndexedDB need a secure context (HTTPS or localhost). */
export function cryptoSupport(): string | null {
  if (!globalThis.isSecureContext) {
    return "This page isn't served over HTTPS, so the browser blocks the device key. Open it through `tailscale serve` (https://<machine>.<tailnet>.ts.net) or on localhost.";
  }
  if (!globalThis.crypto?.subtle) return "This browser has no WebCrypto.";
  return null;
}

function idb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function idbGet<T>(key: string): Promise<T | undefined> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const q = db.transaction(STORE).objectStore(STORE).get(key);
    q.onsuccess = () => resolve(q.result as T | undefined);
    q.onerror = () => reject(q.error);
  });
}
async function idbSet(key: string, value: unknown): Promise<void> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, "readwrite");
    tx.objectStore(STORE).put(value, key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}
async function idbDel(key: string): Promise<void> {
  const db = await idb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, "readwrite");
    tx.objectStore(STORE).delete(key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}

export function loadPaired(): PairedHost | null {
  try {
    const v = JSON.parse(localStorage.getItem(HOST_KEY) ?? "null");
    return v && typeof v.hostPublic === "string" && typeof v.deviceId === "string" ? (v as PairedHost) : null;
  } catch {
    return null;
  }
}
export function savePaired(p: PairedHost) {
  localStorage.setItem(HOST_KEY, JSON.stringify(p));
}
/** Forget the host and the key (the host still lists the device until it is revoked there). */
export async function forgetPairing() {
  localStorage.removeItem(HOST_KEY);
  localStorage.removeItem(COUNTER_KEY);
  await idbDel("keypair").catch(() => {});
}

async function keyPair(create: boolean): Promise<CryptoKeyPair | null> {
  const have = await idbGet<CryptoKeyPair>("keypair");
  if (have) return have;
  if (!create) return null;
  const kp = (await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"])) as CryptoKeyPair;
  await idbSet("keypair", kp);
  return kp;
}

async function publicBytes(kp: CryptoKeyPair): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.exportKey("raw", kp.publicKey));
}

/** Counters only ever grow, across reloads and tabs: time-based, never below the last one used. */
function nextCounter(): number {
  let last = 0;
  try {
    last = Number(localStorage.getItem(COUNTER_KEY)) || 0;
  } catch {
    /* private mode */
  }
  const n = Math.max(last + 1, Date.now() * 1000);
  try {
    localStorage.setItem(COUNTER_KEY, String(n));
  } catch {
    /* private mode */
  }
  return n;
}

/** The pairing message for a scanned link. Creates the device key on first use. */
export async function makePairRequest(link: PairingLink, name: string) {
  const kp = (await keyPair(true))!;
  const pub = await publicBytes(kp);
  const proof = await pairProof(link.secret, link.hostPublic, pub);
  const sig = new Uint8Array(
    await crypto.subtle.sign({ name: "Ed25519" }, kp.privateKey, pairSigned(proof) as BufferSource),
  );
  return {
    request: { device_public: b64url(pub), name, proof: b64url(proof), signature: b64url(sig) },
    deviceId: await deviceId(pub),
  };
}

/** Open a session: the body of , signed once (the host answers with a token). */
export async function signSession(host: PairedHost, nowSecs = Math.floor(Date.now() / 1000)) {
  const kp = await keyPair(false);
  if (!kp) throw new Error("device key missing: pair again");
  const counter = nextCounter();
  const msg = await requestBytes(unb64url(host.hostPublic), host.deviceId, counter, nowSecs, SESSION_BODY);
  const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, kp.privateKey, msg as BufferSource));
  return { deviceId: host.deviceId, counter, timestamp: nowSecs, signature: b64url(sig) };
}
