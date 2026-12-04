// Load a file's bytes for a viewer and reload them when the file changes on disk (T-101).
import { useCallback, useEffect, useState } from "react";
import { api } from "../../api";
import type { FileBytes } from "../../types";
import { useRefresh } from "../../refresh";
import { trimSlash, useFsChanged } from "./useFsChanged";

export type BytesState =
  | { kind: "loading" }
  | { kind: "error"; message: string }
  | { kind: "tooLarge"; size: number }
  | { kind: "ready"; file: FileBytes; rev: number };

export function useFileBytes(path: string, root: string): [BytesState, () => void] {
  const [state, setState] = useState<BytesState>({ kind: "loading" });
  const load = useCallback(() => {
    api
      .fsReadBytes(path)
      .then((file) =>
        setState((prev) =>
          file.tooLarge
            ? { kind: "tooLarge", size: file.size }
            : { kind: "ready", file, rev: prev.kind === "ready" ? prev.rev + 1 : 0 },
        ),
      )
      .catch((e) => setState({ kind: "error", message: String(e) }));
  }, [path]);
  useEffect(load, [load]);
  useFsChanged((ev) => {
    if (ev.paths.some((p) => trimSlash(p) === path)) load();
  });
  useRefresh(root, load);
  return [state, load];
}
