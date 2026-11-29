// Connection to tcon-host: token storage, the HTTP transport and the project list.
import { create } from "zustand";
import { HostError, httpTransport, setTransport, TOKEN_KEY, type ConnState } from "../transport";
import type { HostProject } from "./hostApi";

export function getToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}
export function setToken(token: string) {
  try {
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

export interface Toast {
  id: number;
  text: string;
  bad: boolean;
}

interface HostUi {
  conn: ConnState;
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

export function initHost() {
  setTransport(
    httpTransport({
      fetch: (...a) => fetch(...a),
      EventSource,
      token,
      onUnauthorized: () => useHostUi.getState().setNeedToken(true),
      onConn: (conn) => useHostUi.setState({ conn }),
    }),
  );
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
