// Desktop transport: Tauri commands and events. Only imported by src/transport.ts.
//
// A call that names a folder on another tCon (`tcon-remote://…`, src/remote/paths.ts) goes to the
// Rust remote client (`remote_call`, src-tauri/src/remote/client.rs), which runs it on that host
// (T-44). The webview never opens a network connection itself.
import type { Transport } from "./transport.ts";
import { hasRemotePath } from "./remote/paths.ts";

export function tauriTransport(): Transport {
  return {
    invoke: async (cmd, args) => {
      const { invoke } = await import("@tauri-apps/api/core");
      return args && hasRemotePath(args) ? invoke("remote_call", { cmd, args }) : invoke(cmd, args);
    },
    listen: async (event, cb) => (await import("@tauri-apps/api/event")).listen(event, cb as never),
  };
}
