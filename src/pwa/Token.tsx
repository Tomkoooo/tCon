import { useState } from "react";
import { setToken } from "./host";

/** First visit (or a rejected token): paste the host token once. T-41 replaces this with pairing. */
export function TokenSetup() {
  const [v, setV] = useState("");
  return (
    <main className="center">
      <form
        className="card-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!v.trim()) return;
          setToken(v);
          location.reload(); // restart with the token: opens the event stream
        }}
      >
        <h1>Connect to tCon host</h1>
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
