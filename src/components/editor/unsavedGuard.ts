// Tells the backend how many editors have unsaved changes, so quitting can ask first.
import { useEffect } from "react";
import { api } from "../../api";
import { useWorkspace } from "../../store/workspace";

export const unsavedCount = (dirty: Record<string, boolean>) => Object.values(dirty).filter(Boolean).length;

export function useUnsavedGuard() {
  const count = useWorkspace((s) => unsavedCount(s.dirtyEditors));
  useEffect(() => {
    api.appSetUnsaved(count).catch(() => {});
  }, [count]);
}
