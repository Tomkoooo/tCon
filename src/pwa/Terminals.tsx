// The terminals of a project on the host: shells and Claude sessions in tmux, plus the agents'
// own sessions. Start a new one, reopen one (from any device), close one.
import { useCallback, useEffect, useState } from "react";
import { Icon } from "../components/icons";
import type { Task } from "../tasks/types";
import { errText, useHostUi } from "./host";
import { hostApi, type TermInfo } from "./hostApi";
import { hrefs } from "./route";
import { Header, Menu } from "./screens";
import { usePwa } from "./store";
import { Empty, Sheet, Skeleton } from "./ui";

const rootName = (root: string) => root.split("/").filter(Boolean).pop() ?? root;
const ago = (unix: number) => {
  const s = Math.max(0, Math.round(Date.now() / 1000 - unix));
  return s < 90
    ? "just now"
    : s < 5400
      ? `${Math.round(s / 60)} min ago`
      : s < 129600
        ? `${Math.round(s / 3600)} h ago`
        : `${Math.round(s / 86400)} d ago`;
};
const KIND: Record<TermInfo["kind"], string> = { shell: "Shell", claude: "Claude", agent: "Agent" };

export function Terminals({ root }: { root: string }) {
  const [list, setList] = useState<TermInfo[] | null>(null);
  const [accounts, setAccounts] = useState<string[]>([""]);
  const [creating, setCreating] = useState(false);
  const toast = useHostUi((s) => s.toast);

  const load = useCallback(async () => {
    try {
      const r = await hostApi.termList(root);
      setList(r.terminals);
      setAccounts(r.accounts);
    } catch (e) {
      toast(errText(e));
      setList((l) => l ?? []);
    }
  }, [root, toast]);
  useEffect(() => {
    void load();
    const h = setInterval(() => !document.hidden && void load(), 5000);
    return () => clearInterval(h);
  }, [load]);

  const open = async (o: Parameters<typeof hostApi.termOpen>[1]) => {
    try {
      const t = await hostApi.termOpen(root, o);
      location.hash = hrefs.term(root, t.id);
    } catch (e) {
      toast(errText(e));
    }
  };
  const close = async (t: TermInfo) => {
    if (!confirm(`Close ${t.id}? Whatever runs in it stops.`)) return;
    try {
      await hostApi.termClose(root, t.id);
      await load();
    } catch (e) {
      toast(errText(e));
    }
  };

  return (
    <>
      <Header title={`Terminals · ${rootName(root)}`} back={hrefs.board(root)}>
        <Menu />
      </Header>
      <main>
        <div className="actions">
          <button type="button" className="btn" onClick={() => void open({ kind: "shell" })}>
            <Icon name="terminal" size={16} /> New shell
          </button>
          <button type="button" className="btn primary" onClick={() => setCreating(true)}>
            <Icon name="plus" size={16} /> New Claude session
          </button>
        </div>
        {list === null ? <Skeleton rows={2} /> : null}
        {list?.length === 0 ? <Empty>No terminals yet. Start a shell or a Claude session.</Empty> : null}
        <ul className="list">
          {list?.map((t) => (
            <li key={t.id} className="row">
              <a className="grow row-plain" href={hrefs.term(root, t.id)}>
                <span className="title">
                  {KIND[t.kind]} {t.task || t.id.replace(/^.*-term-/, "#")}
                </span>
                <span className="meta">
                  <span className="mono">{t.id}</span> · {t.attached ? "open on a device" : `used ${ago(t.activity)}`}
                </span>
              </a>
              {t.kind !== "agent" ? (
                <button
                  type="button"
                  className="btn icon-btn"
                  aria-label={`Close ${t.id}`}
                  onClick={() => void close(t)}
                >
                  <Icon name="close" size={20} />
                </button>
              ) : null}
            </li>
          ))}
        </ul>
      </main>
      {creating ? (
        <NewClaude
          root={root}
          accounts={accounts}
          onClose={() => setCreating(false)}
          onStart={(o) => {
            setCreating(false);
            void open({ kind: "claude", ...o });
          }}
        />
      ) : null}
    </>
  );
}

/** Sessions of this project's cards that can be continued (`claude --resume`). */
const resumable = (tasks: Task[]) => tasks.filter((t) => t.session && /^[0-9a-f-]{36}$/i.test(t.session.trim()));

function NewClaude({
  root,
  accounts,
  onClose,
  onStart,
}: {
  root: string;
  accounts: string[];
  onClose: () => void;
  onStart: (o: { resume?: string; model?: string; account?: string }) => void;
}) {
  const tasks = usePwa((s) => s.boards[root]?.tasks) ?? [];
  const [resume, setResume] = useState("");
  const [model, setModel] = useState("");
  const [account, setAccount] = useState("");
  return (
    <Sheet title="New Claude session" onClose={onClose}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault();
          onStart({
            resume: resume.trim() || undefined,
            model: model.trim() || undefined,
            account: account || undefined,
          });
        }}
      >
        <label className="lbl" htmlFor="nc-resume">
          Continue a session
        </label>
        <select id="nc-resume" value={resume} onChange={(e) => setResume(e.target.value)}>
          <option value="">Start a new session</option>
          {resumable(tasks).map((t) => (
            <option key={t.id} value={t.session.trim()}>
              {t.id} · {t.title}
            </option>
          ))}
        </select>
        <label className="lbl" htmlFor="nc-model">
          Model (empty = default)
        </label>
        <input
          id="nc-model"
          value={model}
          placeholder="opus, sonnet, haiku…"
          autoCapitalize="none"
          autoCorrect="off"
          onChange={(e) => setModel(e.target.value)}
        />
        {accounts.length > 1 ? (
          <>
            <label className="lbl" htmlFor="nc-acc">
              Claude account
            </label>
            <select id="nc-acc" value={account} onChange={(e) => setAccount(e.target.value)}>
              {accounts.map((a) => (
                <option key={a} value={a}>
                  {a ? a.replace(/^.*\//, "") : "Default account"}
                </option>
              ))}
            </select>
          </>
        ) : null}
        <button type="submit" className="btn primary wide">
          Start
        </button>
      </form>
    </Sheet>
  );
}
