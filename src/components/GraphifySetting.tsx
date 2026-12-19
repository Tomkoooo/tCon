// Project Settings → Code graph: the per-project graphify switch. Changes apply at once.
import { useEffect, useState } from "react";
import { graphifyApi, type GraphStatus, type GraphUsage } from "../graphifyApi";
import { Field, Toggle } from "./ui";

const tokens = (n: number) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : `${Math.round(n / 1000)}k`);
const arm = (label: string, a: GraphUsage) =>
  a.sessions
    ? `${label}: ${tokens(a.input)} read (${tokens(a.newInput)} uncached) per session, ${a.sessions} sessions`
    : `${label}: no sessions yet`;

export function GraphifySetting({ root }: { root: string }) {
  const [status, setStatus] = useState<GraphStatus | null>(null);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    graphifyApi.status(root).then(setStatus, (e) => setError(String(e)));
  }, [root]);

  const run = async (label: string, action: () => Promise<GraphStatus>) => {
    setBusy(label);
    setError("");
    try {
      let next = await action();
      setStatus(next);
      // Switching on or installing leads straight to the first build.
      if (next.enabled && next.cli && !next.graph) {
        setBusy("Building the graph…");
        next = await graphifyApi.build(root);
        setStatus(next);
      }
    } catch (e) {
      setError(String(e));
    }
    setBusy("");
  };

  if (!status) return error ? <div className="settings-error">{error}</div> : null;
  const { enabled, cli, graph, usage } = status;
  const compared = usage.withGraph.sessions + usage.withoutGraph.sessions > 0;
  return (
    <Field
      label="Code graph"
      hint="Claude looks code up in a local graph (graphify) instead of reading through the project. Built on this machine, no LLM. Applies to new Claude sessions."
    >
      <div className="stack">
        <div className="row">
          <Toggle
            checked={enabled}
            disabled={!!busy}
            onChange={(v) => void run("Saving…", () => graphifyApi.set(root, v))}
            label="Use a code graph in this project"
          />
          <span className="hint">
            {busy || (!enabled ? "Off" : !cli ? "graphify is not installed" : graph ? "Ready" : "No graph yet")}
          </span>
          <span className="spacer" />
          {enabled && !cli && (
            <button
              type="button"
              className="btn small"
              disabled={!!busy}
              onClick={() => void run("Installing graphify…", () => graphifyApi.install(root))}
            >
              Install graphify
            </button>
          )}
          {enabled && cli && (
            <button
              type="button"
              className="btn small ghost"
              disabled={!!busy}
              onClick={() => void run("Building the graph…", () => graphifyApi.build(root))}
            >
              Rebuild
            </button>
          )}
        </div>
        {compared && (
          <div className="hint">
            {arm("With graph", usage.withGraph)}
            <br />
            {arm("Without graph", usage.withoutGraph)}
          </div>
        )}
        {error && <div className="settings-error">{error}</div>}
      </div>
    </Field>
  );
}
