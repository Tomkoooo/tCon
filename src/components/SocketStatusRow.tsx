// Settings → Claude integration: the app's CLI socket (what `tcon` and the MCP server talk to),
// with a manual restart. It also repairs itself (tcon_core::tools::ipc).
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";
import type { SocketStatus } from "../types";
import { SettingRow } from "./settingsKit";
import { Badge } from "./ui";

function badge(s: SocketStatus) {
  if (s.state === "listening") return <Badge tone="ok">✓ listening</Badge>;
  if (s.state === "otherOwner") return <Badge tone="warn">⚠ another tCon has it</Badge>;
  return <Badge tone="warn">✗ not running</Badge>;
}

export function SocketStatusRow() {
  const [status, setStatus] = useState<SocketStatus | null>(null);
  const load = useCallback((call: () => Promise<SocketStatus>) => {
    call().then(setStatus, (e) => setStatus({ state: "error", message: String(e) }));
  }, []);
  useEffect(() => load(api.integrationSocketStatus), [load]);

  return (
    <SettingRow
      label="CLI socket"
      stacked
      modified={false}
      keywords="socket cli mcp connection restart service tcon not running refused"
      description="The tcon command and the MCP server reach the open app through this socket. It repairs itself within a few seconds; Restart does it now."
    >
      <div className="account-cards">
        {status?.state === "unsupported" ? (
          <div className="hint">Not available on this system yet.</div>
        ) : (
          <>
            {status && <div className="account-card-sub">{badge(status)}</div>}
            {status?.state === "otherOwner" && (
              <div className="hint">A second tCon is open. This one takes over when that one quits.</div>
            )}
            {status?.message && <div className="settings-error">{status.message}</div>}
            <div className="row wrap account-actions">
              <button className="btn small" onClick={() => load(api.integrationRestartSocket)}>
                Restart socket
              </button>
              <button className="btn small ghost" onClick={() => load(api.integrationSocketStatus)}>
                Check now
              </button>
            </div>
          </>
        )}
      </div>
    </SettingRow>
  );
}
