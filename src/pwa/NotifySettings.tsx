// "Notifications" section of the menu: this device's switch, kinds and quiet hours.
import { useState } from "react";
import { Toggle } from "../components/ui";
import { DESKTOP_ONLY, notifyKinds } from "../notifyKinds";
import { errText, useHostUi } from "./host";
import {
  disableNotifications,
  enableNotifications,
  getPrefs,
  kindOnFor,
  needsInstall,
  notificationsSupported,
  permission,
  pushSupported,
  savePrefs,
  sendTest,
} from "./notify";
import { fromMinutes, toMinutes } from "./notifyLogic";

export function NotifySettings() {
  const [prefs, setPrefs] = useState(getPrefs);
  const [busy, setBusy] = useState(false);
  const toast = useHostUi.getState().toast;
  const update = (next: typeof prefs) => {
    setPrefs(next);
    savePrefs(next);
  };

  if (!notificationsSupported())
    return (
      <p className="muted">
        This browser can't show notifications{needsInstall() ? "; add tCon to the Home Screen first" : ""}.
      </p>
    );

  const denied = permission() === "denied";
  const quiet = prefs.quiet;
  return (
    <section className="notify-settings">
      <h3>Notifications</h3>
      <Toggle
        checked={prefs.enabled && !denied}
        disabled={busy || denied}
        label={prefs.enabled ? "On for this device" : "Notify me on this device"}
        onChange={async (on) => {
          setBusy(true);
          try {
            if (on) {
              const r = await enableNotifications();
              if (r === "denied") toast("Notifications are blocked for this site: allow them in the browser settings.");
              else if (r === "page")
                toast("Notifications work while the app is open; background push isn't available here.", false);
            } else await disableNotifications();
            setPrefs({ ...getPrefs() });
          } catch (e) {
            toast(errText(e));
          } finally {
            setBusy(false);
          }
        }}
      />
      {needsInstall() && (
        <p className="muted">On iPhone, pushes with the app closed need tCon added to the Home Screen (iOS 16.4+).</p>
      )}
      {!pushSupported() && (
        <p className="muted">Background push isn't supported here; you get notifications while the app is open.</p>
      )}
      {denied && <p className="muted">Blocked in the browser settings for this site.</p>}
      {prefs.enabled && !denied && (
        <>
          {notifyKinds
            .filter((k) => !DESKTOP_ONLY.includes(k.kind))
            .map((k) => (
              <Toggle
                key={k.kind}
                checked={kindOnFor(prefs, k.kind)}
                label={k.label}
                onChange={(v) => update({ ...prefs, kinds: { ...prefs.kinds, [k.kind]: v } })}
              />
            ))}
          <Toggle
            checked={!!quiet}
            label="Quiet hours"
            onChange={(v) =>
              update({
                ...prefs,
                quiet: v ? { start: 22 * 60, end: 7 * 60, tz: -new Date().getTimezoneOffset() } : null,
              })
            }
          />
          {quiet && (
            <div className="quiet-times">
              <input
                type="time"
                aria-label="Quiet from"
                value={fromMinutes(quiet.start)}
                onChange={(e) => update({ ...prefs, quiet: { ...quiet, start: toMinutes(e.target.value) } })}
              />
              <span>to</span>
              <input
                type="time"
                aria-label="Quiet until"
                value={fromMinutes(quiet.end)}
                onChange={(e) => update({ ...prefs, quiet: { ...quiet, end: toMinutes(e.target.value) } })}
              />
            </div>
          )}
          <button
            type="button"
            className="btn wide"
            onClick={() =>
              void sendTest().then(
                (r) => toast(r.pushed ? "Test sent" : "Test sent to open apps (no push device yet)", false),
                (e) => toast(errText(e)),
              )
            }
          >
            Send a test notification
          </button>
        </>
      )}
    </section>
  );
}
