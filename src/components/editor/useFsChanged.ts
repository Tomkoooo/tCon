import { useEffect, useRef } from "react";
import { listen } from "../../transport";
import type { FsChangedEvent } from "../../types";

/** Subscribe to "fs-changed"; handler gets the payload. Safe outside Tauri. */
export function useFsChanged(handler: (ev: FsChangedEvent) => void) {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<FsChangedEvent>("fs-changed", (ev) => ref.current(ev.payload))
      .then((u) => {
        if (disposed) u();
        else unlisten = u;
      })
      .catch(() => {
        /* not running inside Tauri */
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}

/** Remove trailing slashes (fs events may report folders with one). */
export const trimSlash = (p: string) => (p.length > 1 && p.endsWith("/") ? p.replace(/\/+$/, "") : p);
