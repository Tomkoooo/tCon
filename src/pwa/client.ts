// WebSocket client for the host (`/ws` on the page's own origin). It signs every request, matches
// replies to calls, fans events and terminal frames out to listeners and reconnects with backoff.
import type { Transport } from "../transport"; // type only: no Tauri code in the PWA bundle
import { loadPaired, makePairRequest, signRequest, type PairedHost } from "./device";
import { b64url, parseFrame, parsePairingLink } from "./protocol";

export type Scope = "view" | "tasks" | "terminal";
export type Link = "idle" | "connecting" | "online" | "offline" | "unauthorized";
export const SCOPE_RANK: Record<Scope, number> = { view: 0, tasks: 1, terminal: 2 };

export interface HostInfo { name: string; version: string; fingerprint: string; scope: Scope }
export interface PairProgress {
  state: "connecting" | "pending" | "approved" | "rejected" | "error";
  /** six digits to type on the host when the `terminal` scope is wanted */
  code?: string;
  hostFingerprint?: string;
  message?: string;
}

type Pending = { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> };
type EventCb = (payload: unknown) => void;
type FrameCb = (pane: string, data: Uint8Array) => void;

const CALL_TIMEOUT = 20_000;

export function wsUrl(loc: Location = location): string {
  return `${loc.protocol === "https:" ? "wss" : "ws"}://${loc.host}/ws`;
}

export class HostClient {
  link: Link = "idle";
  info: HostInfo | null = null;
  private ws: WebSocket | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private events = new Map<string, Set<EventCb>>();
  private frames = new Set<FrameCb>();
  private linkCbs = new Set<(l: Link) => void>();
  private retry = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private stopped = true;
  private opening: Promise<void> | null = null;

  constructor(private paired: PairedHost) {}

  get host(): PairedHost {
    return this.paired;
  }

  onLink(cb: (l: Link) => void): () => void {
    this.linkCbs.add(cb);
    return () => this.linkCbs.delete(cb);
  }
  private setLink(l: Link) {
    if (this.link === l) return;
    this.link = l;
    this.linkCbs.forEach((f) => f(l));
  }

  on(event: string, cb: EventCb): () => void {
    let set = this.events.get(event);
    if (!set) this.events.set(event, (set = new Set()));
    set.add(cb);
    return () => set!.delete(cb);
  }
  onFrame(cb: FrameCb): () => void {
    this.frames.add(cb);
    return () => this.frames.delete(cb);
  }

  start() {
    this.stopped = false;
    void this.open();
  }
  stop() {
    this.stopped = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.ws?.close();
    this.ws = null;
    this.failAll("disconnected");
    this.setLink("idle");
  }

  private open(): Promise<void> {
    if (this.opening) return this.opening;
    if (this.ws && this.ws.readyState <= WebSocket.OPEN) return Promise.resolve();
    this.setLink("connecting");
    this.opening = new Promise<void>((resolve) => {
      const ws = new WebSocket(wsUrl());
      ws.binaryType = "arraybuffer";
      this.ws = ws;
      ws.onopen = () => {
        this.opening = null;
        resolve();
        // The first signed request authenticates the socket and starts the event stream.
        this.call<HostInfo>("host.info")
          .then((i) => {
            this.info = i;
            this.retry = 0;
            this.setLink("online");
          })
          .catch((e: Error) => {
            if (/unauthorized|revoked|expired|unknown device/i.test(e.message)) this.setLink("unauthorized");
          });
      };
      ws.onmessage = (m) => this.message(m.data);
      ws.onclose = () => {
        this.opening = null;
        resolve();
        if (this.ws === ws) this.ws = null;
        this.failAll("connection lost");
        if (this.stopped) return;
        if (this.link !== "unauthorized") this.setLink("offline");
        this.schedule();
      };
      ws.onerror = () => {};
    });
    return this.opening;
  }

  private schedule() {
    if (this.link === "unauthorized") return;
    const wait = Math.min(15_000, 500 * 2 ** this.retry++);
    this.retryTimer = setTimeout(() => !this.stopped && void this.open(), wait);
  }

  /** Reconnect now (the app came back to the foreground). */
  nudge() {
    if (this.stopped || this.link === "online" || this.link === "unauthorized") return;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retry = 0;
    void this.open();
  }

  private failAll(msg: string) {
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(new Error(msg));
    }
    this.pending.clear();
  }

  private message(data: unknown) {
    if (data instanceof ArrayBuffer) {
      const f = parseFrame(data);
      if (f) this.frames.forEach((cb) => cb(f.pane, f.data));
      return;
    }
    if (typeof data !== "string") return;
    let v: { id?: number; ok?: unknown; err?: string; event?: string; payload?: unknown };
    try {
      v = JSON.parse(data);
    } catch {
      return;
    }
    if (typeof v.event === "string") {
      this.events.get(v.event)?.forEach((cb) => cb(v.payload));
      return;
    }
    if (typeof v.id === "number") {
      const p = this.pending.get(v.id);
      if (!p) return;
      this.pending.delete(v.id);
      clearTimeout(p.timer);
      if (v.err !== undefined) p.reject(new Error(v.err));
      else p.resolve(v.ok);
    }
  }

  async call<T = unknown>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    await this.open();
    const ws = this.ws;
    if (!ws || ws.readyState !== WebSocket.OPEN) throw new Error("not connected to the host");
    const id = this.nextId++;
    const body = JSON.stringify({ id, cmd, args });
    const env = await signRequest(this.paired, body);
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error("the host didn't answer"));
      }, CALL_TIMEOUT);
      this.pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
      ws.send(JSON.stringify(env));
    });
  }

  /** `Transport` for src/transport.ts, for code written against `invoke` / `listen`. */
  transport(): Transport {
    return {
      invoke: <T>(cmd: string, args?: Record<string, unknown>) => this.call<T>(cmd, args ?? {}),
      listen: async <T>(event: string, cb: (e: { event: string; id: number; payload: T }) => void) =>
        this.on(event, (payload) => cb({ event, id: 0, payload: payload as T })),
    };
  }
}

/** Pair this browser with the host that served the page. Resolves when the host user approves. */
export function pair(linkText: string, name: string, progress: (p: PairProgress) => void): Promise<PairedHost> {
  return new Promise((resolve, reject) => {
    const link = parsePairingLink(linkText);
    if (!link) return reject(new Error("That isn't a tCon pairing link (it starts with tcon-pair:v1:)."));
    progress({ state: "connecting" });
    const ws = new WebSocket(wsUrl());
    let done = false;
    const fail = (m: string) => {
      if (done) return;
      done = true;
      ws.close();
      progress({ state: "error", message: m });
      reject(new Error(m));
    };
    const timer = setTimeout(() => fail("The host didn't answer in time. Is the pairing offer still open (2 minutes)?"), 150_000);
    ws.onerror = () => fail("Can't reach the host.");
    ws.onclose = () => fail("The host closed the connection.");
    ws.onopen = () => {
      makePairRequest(link, name)
        .then(({ request, deviceId }) => {
          (ws as WebSocket & { _id?: string })._id = deviceId;
          ws.send(JSON.stringify({ pair: request }));
        })
        .catch((e: Error) => fail(e.message));
    };
    ws.onmessage = (m) => {
      if (typeof m.data !== "string") return;
      let v: { pairing?: string; code?: string; hostFingerprint?: string; err?: string; device?: string };
      try {
        v = JSON.parse(m.data);
      } catch {
        return;
      }
      if (v.pairing === "pending") progress({ state: "pending", code: v.code, hostFingerprint: v.hostFingerprint });
      else if (v.pairing === "approved") {
        done = true;
        clearTimeout(timer);
        ws.close();
        const paired: PairedHost = { hostPublic: toB64(link.hostPublic), deviceId: v.device ?? (ws as WebSocket & { _id?: string })._id ?? "", name };
        progress({ state: "approved" });
        resolve(paired);
      } else if (v.pairing === "rejected") fail("The host declined this device.");
      else if (v.pairing === "error") fail(v.err ?? "Pairing failed.");
    };
  });
}

const toB64 = b64url;

export function currentPaired(): PairedHost | null {
  return loadPaired();
}
