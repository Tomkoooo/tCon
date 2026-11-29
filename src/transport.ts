// The one seam between the UI and the backend.
//
// Every command call and every live event goes through `invoke` / `listen` here, never through
// `@tauri-apps/api` directly. Today the transport is Tauri IPC. A remote client (phone PWA,
// browser against a headless host, see docs/remote-architecture.md) swaps in a WebSocket
// transport with `setTransport`, and the rest of the UI doesn't change.
import { Channel as TauriChannel, invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type Event, type UnlistenFn } from "@tauri-apps/api/event";
import { hasRemotePath } from "./remote/paths";

export type { Event, UnlistenFn };

/** Streaming binary/JSON channel (terminal output). A remote transport provides its own. */
export const Channel = TauriChannel;
export type Channel<T = unknown> = TauriChannel<T>;

export interface Transport {
  invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T>;
  listen<T>(event: string, cb: (e: Event<T>) => void): Promise<UnlistenFn>;
}

/**
 * Desktop transport: Tauri IPC. A call that names a folder on another tCon (`tcon-remote://…`,
 * src/remote/paths.ts) goes to the Rust remote client, which runs it on that host (T-44).
 * The webview never opens a network connection itself.
 */
export const tauriTransport: Transport = {
  invoke: (cmd, args) => (args && hasRemotePath(args) ? tauriInvoke("remote_call", { cmd, args }) : tauriInvoke(cmd, args)),
  listen: (event, cb) => tauriListen(event, cb),
};

let current: Transport = tauriTransport;

/** Replace the active transport (remote clients call this once at startup). */
export function setTransport(t: Transport) {
  current = t;
}

export function invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return current.invoke<T>(cmd, args);
}

export function listen<T = unknown>(event: string, cb: (e: Event<T>) => void): Promise<UnlistenFn> {
  return current.listen<T>(event, cb);
}
