// When does the phone app reload into a new version? Pure logic, so it's testable without a browser.

/** What the host says about itself (`host_info`, `GET /api/info`). */
export interface HostInfo {
  version: string;
  /** version of the web app the host serves now; null when it doesn't serve one */
  webVersion: string | null;
  latest?: string;
  updateState?: string;
  updateAvailable?: boolean;
}

/** `built` is the version stamped into this page at build time ("dev" in `vite dev`). */
export function webIsStale(info: Pick<HostInfo, "webVersion">, built: string): boolean {
  return !!info.webVersion && built !== "dev" && info.webVersion !== built;
}

/** Something is open that a reload would throw away: a dialog, or text being typed. */
export interface PageState {
  dialogOpen: boolean;
  /** a text field or textarea has the focus */
  typing: boolean;
  /** a form field holds text the person entered */
  dirty: boolean;
}

export function safeToReload(p: PageState): boolean {
  return !p.dialogOpen && !p.typing && !p.dirty;
}

export type UpdateStep = "none" | "reload" | "offer";

/** Stale and safe → reload by itself; stale but busy → offer a "Reload" button instead. */
export function updateStep(info: HostInfo, built: string, page: PageState): UpdateStep {
  if (!webIsStale(info, built)) return "none";
  return safeToReload(page) ? "reload" : "offer";
}
