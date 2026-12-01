// Virtual paths of folders that live on another tCon (docs/remote-client.md).
//
//   tcon-remote://<hostId>/Users/me/project
//
// The Rust client (src-tauri/src/remote/client.rs) turns these into the host's own paths and back,
// so UI code treats them like any other path string. This file has no imports on purpose:
// src/transport.ts needs it.
export const REMOTE_SCHEME = "tcon-remote://";

export function isRemotePath(p: string | null | undefined): p is string {
  return !!p && p.startsWith(REMOTE_SCHEME);
}

/** `tcon-remote://abc/Users/me/p` → `{ hostId: "abc", path: "/Users/me/p" }`. */
export function splitRemotePath(p: string): { hostId: string; path: string } | null {
  if (!isRemotePath(p)) return null;
  const rest = p.slice(REMOTE_SCHEME.length);
  const i = rest.indexOf("/");
  const hostId = i < 0 ? rest : rest.slice(0, i);
  return hostId ? { hostId, path: i < 0 ? "/" : rest.slice(i) } : null;
}

export function remoteHostOf(p: string | null | undefined): string | null {
  return isRemotePath(p) ? (splitRemotePath(p)?.hostId ?? null) : null;
}

/** Argument keys never looked at (file contents may contain anything). Same list in Rust. */
const OPAQUE_KEYS = new Set(["content"]);

/** Does any string inside `v` (arguments of a call) name a remote folder? */
export function hasRemotePath(v: unknown, depth = 0): boolean {
  if (typeof v === "string") return v.startsWith(REMOTE_SCHEME);
  if (depth > 6 || v === null || typeof v !== "object") return false;
  if (Array.isArray(v)) return v.some((x) => hasRemotePath(x, depth + 1));
  return Object.entries(v as Record<string, unknown>).some(
    ([k, x]) => !OPAQUE_KEYS.has(k) && hasRemotePath(x, depth + 1),
  );
}
