// Settings → Sync: encrypted export/import of settings, keybindings, project list and profile names.
// Never includes Claude sessions or credentials, profile env values or terminal state (see docs/sync.md).
import { useEffect, useState } from "react";
import { api } from "../api";
import { SettingRow, SettingsSection } from "./settingsKit";
import { HostSyncGroup } from "../sync/HostSyncSettings";

export function SyncSection() {
  const [pass, setPass] = useState("");
  const [text, setText] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [missing, setMissing] = useState<{ path: string; name: string; remote: string }[]>([]);
  const [parent, setParent] = useState("");
  useEffect(() => {
    void api.homeDir().then((h) => setParent((p) => p || `${h}/projects`));
  }, []);

  const run = async (f: () => Promise<string>) => {
    setBusy(true);
    setMsg(null);
    try {
      setMsg(await f());
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  };
  const doExport = () =>
    run(async () => {
      setText(await api.syncExport(pass));
      return "Encrypted. Copy the text to your other device, then import it there.";
    });
  const doImport = () =>
    run(async () => {
      const r = await api.syncImport(text, pass);
      setMissing(r.missing);
      return `Imported: ${r.settings ? "settings, " : ""}${r.keybindings ? "keybindings, " : ""}${r.projectsAdded} new project(s), ${r.profilesAdded} new profile(s). Restart tCon to apply everything.`;
    });

  return (
    <SettingsSection
      id="sync"
      title="Sync"
      description="Keep task boards in step with a tCon host, and move settings, keybindings, your project list and profile names to another device as an encrypted text. Claude sessions, credentials, profile environment values and terminals are never included."
    >
      <SettingRow
        label="Passphrase"
        keywords="sync export import encrypt passphrase device"
        description="At least 8 characters. Not stored anywhere: use the same one to import."
      >
        <input
          type="password"
          value={pass}
          onChange={(e) => setPass(e.target.value)}
          autoComplete="off"
          aria-label="Sync passphrase"
        />
      </SettingRow>
      <SettingRow
        label="Encrypted sync text"
        keywords="sync export import backup"
        stacked
        description={msg ?? undefined}
      >
        <textarea
          rows={5}
          value={text}
          onChange={(e) => setText(e.target.value)}
          spellCheck={false}
          placeholder="Export creates this text. Paste text here to import."
          style={{ width: "100%" }}
        />
        <div className="row wrap">
          <button className="btn small" disabled={busy || pass.length < 8} onClick={() => void doExport()}>
            Export
          </button>
          <button
            className="btn small"
            disabled={busy || pass.length < 8 || !text.trim()}
            onClick={() => void doImport()}
          >
            Import
          </button>
          <button className="btn small ghost" disabled={!text} onClick={() => void navigator.clipboard.writeText(text)}>
            Copy
          </button>
        </div>
      </SettingRow>
      {missing.length > 0 && (
        <SettingRow
          label="Projects to clone"
          keywords="sync clone git remote repository project"
          stacked
          description="These projects came with their git remote but aren't on this device. Cloning uses your own git login; nothing else is copied."
        >
          <input
            value={parent}
            onChange={(e) => setParent(e.target.value)}
            spellCheck={false}
            aria-label="Clone into folder"
            style={{ width: "100%" }}
          />
          {missing.map((m) => (
            <div className="row wrap" key={m.path}>
              <span title={m.remote}>{m.name}</span>
              <button
                className="btn small"
                disabled={busy || !parent.trim()}
                onClick={() =>
                  void run(async () => {
                    const dest = await api.syncCloneProject(m.remote, parent.trim());
                    setMissing((l) => l.filter((x) => x.path !== m.path));
                    return `Cloned ${m.name} to ${dest}.`;
                  })
                }
              >
                Clone…
              </button>
            </div>
          ))}
        </SettingRow>
      )}
      <HostSyncGroup />
    </SettingsSection>
  );
}
