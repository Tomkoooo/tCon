// Connection to tcon-host: token storage, the HTTP transport and the project list.
import { create } from "zustand";
import { HostError, httpTransport, setTransport, TOKEN_KEY, type ConnState, type HttpTransport } from "../transport";
import type { HostProject } from "./hostApi";
import { renewSession } from "./pairing";

export function getToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}
export function setToken(token: string) {
  // A pasted host token may do everything; a pairing sets its scope again below (setSession).
  memScope = null;
  try {
    localStorage.removeItem(SCOPE_KEY);
    localStorage.setItem(TOKEN_KEY, token.trim());
  } catch {
    /* private mode: the token lives for this page load only */
    memToken = token.trim();
  }
}
let memToken: string | null = null;
export function forgetToken() {
  memToken = null;
  try {
    localStorage.removeItem(TOKEN_KEY);
  } catch {
    /* nothing stored */
  }
}
const token = () => getToken() ?? memToken;

const SCOPE_KEY = "tcon.pwa.scope";
let memScope: string | null = null;

/** A paired device's session token (see pairing.ts): stored like the host token, plus its scope. */
export function setSession(tok: string, scope: string) {
  setToken(tok);
  memScope = scope;
  try {
    localStorage.setItem(SCOPE_KEY, scope);
  } catch {
    /* private mode */
  }
  useHostUi.getState().setNeedToken(false);
}

/** What this browser may do: `terminal` for the host token, the approved scope for a paired device. */
export function getScope(): string {
  if (memScope) return memScope;
  try {
    return localStorage.getItem(SCOPE_KEY) ?? "terminal";
  } catch {
    return "terminal";
  }
}
export const canType = () => getScope() === "terminal";

/** The session ran out (or the host restarted): sign in again with the device key, once at a time. */
let renewing: Promise<boolean> | null = null;
export function renewOnce(): Promise<boolean> {
  renewing ??= renewSession().finally(() => {
    renewing = null;
  });
  return renewing;
}

export interface Toast {
  id: number;
  text: string;
  bad: boolean;
}

interface HostUi {
  conn: ConnState;
  /** when the live stream was lost (ms), null while it's open */
  lostAt: number | null;
  /** the token is missing or was rejected: show the setup screen */
  needToken: boolean;
  toasts: Toast[];
  setNeedToken: (v: boolean) => void;
  toast: (text: string, bad?: boolean) => void;
  dismiss: (id: number) => void;
}

let toastId = 0;
export const useHostUi = create<HostUi>((set, get) => ({
  conn: "connecting",
  lostAt: null,
  needToken: !token(),
  toasts: [],
  setNeedToken: (needToken) => set({ needToken }),
  toast: (text, bad = true) => {
    const id = ++toastId;
    set((s) => ({ toasts: [...s.toasts.slice(-2), { id, text, bad }] }));
    setTimeout(() => get().dismiss(id), 5000);
  },
  dismiss: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
}));

let http: HttpTransport | null = null;

export function initHost() {
  http = httpTransport({
    fetch: (...a) => fetch(...a),
    EventSource,
    token,
    onUnauthorized: () => {
      void renewOnce().then((ok) => {
        if (ok) location.reload();
        else useHostUi.getState().setNeedToken(true);
      });
    },
    onConn: (conn) =>
      useHostUi.setState((s) => ({
        conn,
        lostAt: conn === "open" ? null : conn === "lost" ? (s.lostAt ?? Date.now()) : s.lostAt,
      })),
  });
  setTransport(http);
  watchResume();
}

/** Reconnect the event stream now (it resumes after the last event, so nothing is missed). */
export const reconnect = () => http?.reconnect();

/** Back from the background (iOS PWA resume, laptop wake) or back online: a suspended stream can
 *  look open but be dead, so reconnect when we were away for a while or the stream isn't open. */
function watchResume() {
  let hiddenAt = 0;
  const back = () => {
    const away = hiddenAt ? Date.now() - hiddenAt : 0;
    hiddenAt = 0;
    if (away > 5000 || useHostUi.getState().conn !== "open") reconnect();
  };
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) hiddenAt = Date.now();
    else back();
  });
  window.addEventListener("pageshow", (e) => {
    if (e.persisted) reconnect();
  });
  window.addEventListener("online", () => reconnect());
}

export async function fetchProjects(): Promise<HostProject[]> {
  let res: Response;
  try {
    res = await fetch("/api/projects", { headers: { Authorization: `Bearer ${token() ?? ""}` } });
  } catch {
    throw new HostError(0, "Host unreachable");
  }
  if (res.status === 401) useHostUi.getState().setNeedToken(true);
  if (!res.ok) throw new HostError(res.status, res.status === 401 ? "Wrong token" : `Host error ${res.status}`);
  return (await res.json()) as HostProject[];
}

/** Message of any thrown value, for toasts. */
export const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
