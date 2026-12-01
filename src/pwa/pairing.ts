// Pairing and sessions over the host's HTTP API (`POST /api/pair`, `POST /api/session`).
// A paired device signs one session request and gets a bearer token that carries its scope;
// the rest of the app uses that token exactly like the host token.
import { loadPaired, makePairRequest, savePaired, signSession, type PairedHost } from "./device";
import { b64url, parsePairingLink } from "./protocol";
import { setSession } from "./host";

export type PairProgress = { state: "connecting" } | { state: "pending"; fingerprint: string } | { state: "approved" };

const POLL_MS = 2000;
/** How long the host keeps a pairing offer open for approval; stop polling after this. */
const GIVE_UP_MS = 5 * 60 * 1000;

async function postJson<T>(path: string, body: unknown): Promise<{ status: number; data: T | { error?: string } }> {
  let res: Response;
  try {
    res = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
  } catch {
    throw new Error("Host unreachable");
  }
  const data = (await res.json().catch(() => ({}))) as T;
  return { status: res.status, data };
}

const errMsg = (d: unknown, fallback: string) =>
  d && typeof d === "object" && "error" in d && typeof (d as { error: unknown }).error === "string"
    ? (d as { error: string }).error
    : fallback;

interface Grant {
  token: string;
  scope: string;
  expiresAt: number;
}

/** Open a session for the paired host. Returns false while the host has not approved the device yet. */
async function openSession(host: PairedHost): Promise<boolean> {
  const { status, data } = await postJson<Grant>("/api/session", await signSession(host));
  if (status === 200) {
    const g = data as Grant;
    setSession(g.token, g.scope);
    return true;
  }
  if (status === 403) return false; // not approved yet
  throw new Error(errMsg(data, `Host error ${status}`));
}

/** Pair this browser with the host from a pairing link and wait for the approval on the computer. */
export async function pairDevice(
  link: string,
  name: string,
  onProgress: (p: PairProgress) => void,
): Promise<PairedHost> {
  const parsed = parsePairingLink(link);
  if (!parsed) throw new Error("That isn't a tCon pairing link.");
  onProgress({ state: "connecting" });
  const { request, deviceId } = await makePairRequest(parsed, name);
  const { status, data } = await postJson<{ fingerprint: string }>("/api/pair", request);
  if (status !== 200) throw new Error(errMsg(data, `Pairing refused (${status})`));
  const host: PairedHost = { hostPublic: b64url(parsed.hostPublic), deviceId, name };
  onProgress({ state: "pending", fingerprint: (data as { fingerprint: string }).fingerprint });
  const end = Date.now() + GIVE_UP_MS;
  while (Date.now() < end) {
    if (await openSession(host)) {
      savePaired(host);
      onProgress({ state: "approved" });
      return host;
    }
    await new Promise((r) => setTimeout(r, POLL_MS));
  }
  throw new Error("The computer didn't approve this device in time. Start again.");
}

/** Sign in again with the stored device key. False when this browser isn't paired or the host forgot it. */
export async function renewSession(): Promise<boolean> {
  const host = loadPaired();
  if (!host) return false;
  try {
    return await openSession(host);
  } catch {
    return false;
  }
}
