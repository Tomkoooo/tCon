// Typed wrappers for the per-project code graph (src-tauri/src/graphify.rs).
import { invoke } from "@tauri-apps/api/core";

/** Averages per Claude session, in tokens. */
export interface GraphUsage {
  sessions: number;
  input: number;
  newInput: number;
  output: number;
}

export interface GraphStatus {
  root: string;
  enabled: boolean;
  cli: string | null;
  graph: boolean;
  usage: { withGraph: GraphUsage; withoutGraph: GraphUsage };
}

export const graphifyApi = {
  status: (root: string) => invoke<GraphStatus>("graphify_status", { root }),
  set: (root: string, enabled: boolean) => invoke<GraphStatus>("graphify_set", { root, enabled }),
  build: (root: string) => invoke<GraphStatus>("graphify_build", { root }),
  install: (root: string) => invoke<GraphStatus>("graphify_install", { root }),
};
