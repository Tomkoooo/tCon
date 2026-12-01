import { useState } from "react";
import { Pair } from "./Pair";
import { setSession } from "./host";

/** First visit (or a rejected session): pair this device, or paste the host token once. */
export function TokenSetup() {
  const [v, setV] = useState("");
  return (
    <main className="center">
      <Pair />
      <form
        className="card-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!v.trim()) return;
          setSession(v.trim(), "terminal");
          location.reload(); // restart with the token: opens the event stream
        }}
      >
        <h2>Or use the host token</h2>
        <p className="dim">
          Paste the token printed by <code>tcon-host token</code>. It is stored only on this device.
        </p>
        <label htmlFor="tok" className="lbl">
          Host token
        </label>
        <input
          id="tok"
          type="password"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          value={v}
          onChange={(e) => setV(e.target.value)}
        />
        <button type="submit" className="btn primary wide" disabled={!v.trim()}>
          Connect
        </button>
      </form>
    </main>
  );
}
