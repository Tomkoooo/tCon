// Which notifications a device wants (pure, shared with tests): kinds on/off and quiet hours.
// Mirrors `wanted` in crates/tcon-host/src/notify.rs.
import { notifyKinds } from "../notifyKinds.ts";

export interface Quiet {
  /** minutes since midnight, device time */
  start: number;
  end: number;
  /** minutes east of UTC */
  tz: number;
}
export interface NotifyPrefs {
  /** this device asked for notifications (permission granted, push subscribed or in-page only) */
  enabled: boolean;
  kinds: Record<string, boolean>;
  quiet: Quiet | null;
}
export const defaultPrefs = (): NotifyPrefs => ({ enabled: false, kinds: {}, quiet: null });

export function quietCovers(q: Quiet, nowMin: number): boolean {
  if (q.start === q.end || q.start >= 1440 || q.end >= 1440) return false;
  const local = (((nowMin + q.tz) % 1440) + 1440) % 1440;
  return q.start < q.end ? local >= q.start && local < q.end : local >= q.start || local < q.end;
}

export function kindOn(prefs: NotifyPrefs, kind: string): boolean {
  const k = notifyKinds.find((x) => x.kind === kind);
  if (!k) return false;
  return prefs.kinds[kind] ?? k.default;
}

/** Should this device show `kind` at `nowMs`? */
export function wanted(prefs: NotifyPrefs, kind: string, nowMs: number): boolean {
  if (kind === "test") return prefs.enabled;
  if (!prefs.enabled || !kindOn(prefs, kind)) return false;
  return !(prefs.quiet && quietCovers(prefs.quiet, Math.floor(nowMs / 60_000)));
}

export const toMinutes = (hhmm: string): number => {
  const [h, m] = hhmm.split(":").map(Number);
  return (h || 0) * 60 + (m || 0);
};
export const fromMinutes = (n: number): string =>
  `${String(Math.floor(n / 60)).padStart(2, "0")}:${String(n % 60).padStart(2, "0")}`;

export interface NotifyPayload {
  kind: string;
  title: string;
  body: string;
  url: string;
  tag: string;
}

/** A `notify` event's data, checked: it comes from the network. */
export function parsePayload(v: unknown): NotifyPayload | null {
  if (!v || typeof v !== "object") return null;
  const o = v as Record<string, unknown>;
  if (typeof o.kind !== "string" || typeof o.title !== "string") return null;
  const url = typeof o.url === "string" && o.url.startsWith("/#/") ? o.url : "/#/";
  return {
    kind: o.kind,
    title: o.title.slice(0, 200),
    body: typeof o.body === "string" ? o.body.slice(0, 300) : "",
    url,
    tag: typeof o.tag === "string" ? o.tag : o.kind,
  };
}

/** Raw Uint8Array of a base64url string (the VAPID public key). */
export function b64urlToBytes(s: string): Uint8Array {
  const pad = "=".repeat((4 - (s.length % 4)) % 4);
  const bin = atob((s + pad).replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}
