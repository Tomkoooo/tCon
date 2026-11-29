// Desktop transport: Tauri commands and events. Only imported by src/transport.ts.
import type { Transport } from "./transport.ts";

export function tauriTransport(): Transport {
  return {
    invoke: async (cmd, args) => (await import("@tauri-apps/api/core")).invoke(cmd, args),
    listen: async (event, cb) => (await import("@tauri-apps/api/event")).listen(event, cb as never),
  };
}

