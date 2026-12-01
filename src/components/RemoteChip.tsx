// Status-bar chip for host mode: shows who is connected, or that a device asks to pair.
import { useWorkspace } from "../store/workspace";
import { useRemote } from "../remote/bridge";
import { Icon } from "./icons";

export function RemoteChip() {
  const status = useRemote((s) => s.status);
  const setModal = useWorkspace((s) => s.setModal);
  if (!status?.listening) return null;
  const names = [...new Set(status.connected.map((c) => c.name))];
  const pending = status.pending.length;
  if (names.length === 0 && pending === 0) return null;
  return (
    <button
      className={`sb-item clickable${pending ? " attn" : ""}`}
      title={pending ? "A device asks to pair: open Remote settings" : `Connected: ${names.join(", ")}`}
      onClick={() => setModal({ kind: "profiles", section: "remote" })}
    >
      <Icon name="globe" size={12} />
      {pending ? "Pairing request" : names.length === 1 ? names[0] : `${names.length} devices`}
    </button>
  );
}
