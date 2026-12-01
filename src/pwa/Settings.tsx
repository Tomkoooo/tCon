// Settings screen of the phone web app: the theme for this device.
import type { CSSProperties } from "react";
import { Icon } from "../components/icons";
import { Header } from "./screens";
import { hrefs } from "./route";
import { usePwaTheme } from "./theme";
import { hostDefault, PWA_THEMES, resolveTheme, SYSTEM, themeVars, type ThemeChoice } from "./themes";

export function Settings() {
  const { choice, host, systemDark, setChoice } = usePwaTheme();
  const current = choice ?? hostDefault(host);
  const systemTheme = resolveTheme(SYSTEM, systemDark, host);
  const options: { id: ThemeChoice; label: string; hint?: string; vars: Record<string, string> }[] = [
    {
      id: SYSTEM,
      label: "System",
      hint: `Follows this device's light/dark mode (now ${systemTheme.name})`,
      vars: themeVars(systemTheme),
    },
    ...PWA_THEMES.map((t) => ({ id: t.name!, label: t.name!, vars: themeVars(t) })),
  ];
  return (
    <>
      <Header title="Settings" back={hrefs.projects} />
      <main>
        <h3 className="sect">Theme</h3>
        <ul className="list" role="radiogroup" aria-label="Theme">
          {options.map((o) => {
            const on = o.id === current;
            return (
              <li key={o.id}>
                <button
                  type="button"
                  role="radio"
                  aria-checked={on}
                  className={`row theme-opt${on ? " on" : ""}`}
                  onClick={() => setChoice(o.id)}
                >
                  <span className="theme-swatch" style={o.vars as CSSProperties} aria-hidden="true">
                    <span className="sw-bar" />
                    <span className="sw-line" />
                    <span className="sw-accent" />
                  </span>
                  <span className="grow">
                    <span className="title">{o.label}</span>
                    {o.hint ? <span className="meta">{o.hint}</span> : null}
                  </span>
                  {on ? <Icon name="check" size={20} /> : null}
                </button>
              </li>
            );
          })}
        </ul>
        <p className="dim theme-note">
          {choice === null
            ? "Using the host's theme. Your pick is saved on this device only."
            : "Saved on this device only; the desktop keeps its own theme."}
        </p>
        {choice !== null ? (
          <button type="button" className="btn wide" onClick={() => setChoice(null)}>
            Use the host's theme
          </button>
        ) : null}
      </main>
    </>
  );
}
