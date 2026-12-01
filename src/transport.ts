// The seam between the UI and the backend. The desktop app talks to Rust through Tauri
// (`invoke` / `listen`); the phone web app (`vite build --mode pwa`) talks to `tcon-host` over
// HTTP + Server-Sent Events (docs/host-api.md). Both expose the same two calls, so feature code
// (src/tasks/api.ts) doesn't care which one it runs on.
//
// Tauri lives in src/transportTauri.ts and is only reachable from the desktop branch of
// `transport()`, so the pwa bundle never contains it (scripts/check-pwa.mjs verifies that).

import { tauriTransport } from "./transportTauri.ts";

export interface TransportEvent<T> {
  payload: T;
}
export type Unlisten = () => void;

export interface Transport {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;
  listen<T>(event: string, cb: (e: TransportEvent<T>) => void): Promise<Unlisten>;
}

export type ConnState = "connecting" | "open" | "lost";

export const TOKEN_KEY = "tcon.host.token";

/** An error response from the host (`{"error": "…"}`) with its HTTP status. */
export class HostError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.name = "HostError";
    this.status = status;
  }
}

export interface HttpDeps {
  fetch: typeof fetch;
  EventSource: typeof EventSource;
  token: () => string | null;
  /** called on 401 so the UI can ask for the token again */
  onUnauthorized?: () => void;
  /** connection state of the event stream */
  onConn?: (s: ConnState) => void;
  base?: string;
  setTimeout?: (fn: () => void, ms: number) => unknown;
  clearTimeout?: (h: unknown) => void;
}

/** Reconnect delay after the n-th failed attempt: 1 s, 2 s, 4 s … capped at 30 s. */
export const backoff = (attempt: number) => Math.min(30_000, 1000 * 2 ** Math.max(0, attempt));

/** The HTTP transport also resumes its event stream on demand (app back from background). */
export interface HttpTransport extends Transport {
  /** Drop the event stream and reconnect now, resuming after the last event seen. */
  reconnect(): void;
}

export function httpTransport(d: HttpDeps): HttpTransport {
  const base = d.base ?? "";
  const later = d.setTimeout ?? ((fn, ms) => setTimeout(fn, ms));
  const cancel = d.clearTimeout ?? ((h) => clearTimeout(h as number));
  const handlers = new Map<string, Set<(e: TransportEvent<never>) => void>>();
  let es: EventSource | null = null;
  let attempt = 0;
  let timer: unknown = null;
  // Last event id seen: a new EventSource resumes after it (`?since=`), so the host replays what
  // happened while the stream was down (or sends `resync` when it can't).
  let lastId = "";

  const total = () => [...handlers.values()].reduce((n, s) => n + s.size, 0);

  function open() {
    const token = d.token();
    if (!token || es || total() === 0) return;
    d.onConn?.("connecting");
    const since = lastId ? `&since=${encodeURIComponent(lastId)}` : "";
    const src = new d.EventSource(`${base}/api/events?token=${encodeURIComponent(token)}${since}`);
    es = src;
    src.onopen = () => {
      attempt = 0;
      d.onConn?.("open");
    };
    src.onerror = () => {
      // EventSource retries on its own at a fixed pace and gives up on HTTP errors; use our own backoff.
      src.close();
      es = null;
      d.onConn?.("lost");
      if (total() > 0 && !timer) {
        timer = later(() => {
          timer = null;
          open();
        }, backoff(attempt++));
      }
    };
    // `hello` carries the stream's starting id; listen to it even if nobody else does.
    bind(src, "hello");
    for (const name of handlers.keys()) bind(src, name);
  }

  const bound = new WeakMap<EventSource, Set<string>>();
  function bind(src: EventSource, name: string) {
    const seen = bound.get(src) ?? new Set<string>();
    bound.set(src, seen);
    if (seen.has(name)) return;
    seen.add(name);
    src.addEventListener(name, (ev) => {
      const id = (ev as MessageEvent).lastEventId;
      if (id) lastId = id;
      let payload: unknown = null;
      try {
        payload = JSON.parse((ev as MessageEvent).data);
      } catch {
        /* keep-alives and malformed data carry no payload */
      }
      for (const cb of handlers.get(name) ?? []) cb({ payload } as never);
    });
  }

  return {
    reconnect() {
      if (timer) cancel(timer);
      timer = null;
      es?.close();
      es = null;
      attempt = 0;
      open();
    },
    async invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
      const token = d.token();
      let res: Response;
      try {
        res = await d.fetch(`${base}/api/rpc/${cmd}`, {
          method: "POST",
          headers: { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
          body: JSON.stringify(args),
        });
      } catch {
        throw new HostError(0, "Host unreachable");
      }
      if (res.status === 401) d.onUnauthorized?.();
      if (!res.ok) {
        let msg = `${res.status} ${res.statusText}`;
        try {
          const j = (await res.json()) as { error?: string };
          if (j.error) msg = j.error;
        } catch {
          /* not JSON */
        }
        throw new HostError(res.status, msg);
      }
      return (await res.json()) as T;
    },
    async listen<T>(event: string, cb: (e: TransportEvent<T>) => void): Promise<Unlisten> {
      let set = handlers.get(event);
      if (!set) handlers.set(event, (set = new Set()));
      set.add(cb as never);
      if (es) bind(es, event);
      else open();
      return () => {
        set!.delete(cb as never);
        if (total() === 0) {
          es?.close();
          es = null;
          if (timer) cancel(timer);
          timer = null;
        }
      };
    },
  };
}

/** `pwa` builds use the HTTP host, everything else Tauri. */
export function selectTransport(mode: string | undefined, http: () => Transport, tauri: () => Transport): Transport {
  return mode === "pwa" ? http() : tauri();
}

let current: Transport | null = null;

/** The transport of this build. The pwa entry calls `setTransport` with its configured HTTP one. */
export function transport(): Transport {
  if (!current) {
    // `import.meta.env.MODE` is replaced at build time, so the pwa bundle drops the Tauri branch.
    if (import.meta.env.MODE === "pwa") throw new Error("pwa transport not configured");
    current = tauriTransport();
  }
  return current;
}
export function setTransport(t: Transport) {
  current = t;
}

export const invoke = <T>(cmd: string, args?: Record<string, unknown>) => transport().invoke<T>(cmd, args);
export const listen = <T>(event: string, cb: (e: TransportEvent<T>) => void) => transport().listen<T>(event, cb);
