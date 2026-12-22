// Everything tCon notifies about for task agents and the run queue. The desktop app
// (`notifyTask` in src/notify.ts) and the host (`KINDS` in crates/tcon-host/src/notify.rs, sent to
// the phone/web app as `notify` events and Web Push) use this one list; tests/notifyKinds.test.ts
// fails if the two drift apart or a kind has no sender.
export const notifyKinds = [
  { kind: "agentBlocked", label: "An agent needs you", default: true },
  { kind: "agentFinished", label: "An agent finished (ready for review)", default: true },
  { kind: "agentFailed", label: "An agent failed", default: true },
  { kind: "agentInterrupted", label: "An agent was interrupted", default: true },
  { kind: "usageLimit", label: "An agent hit a usage limit", default: true },
  { kind: "usageReserve", label: "The usage reserve holds the queue", default: true },
  { kind: "accountSwitched", label: "Claude account switched", default: true },
  { kind: "accountsExhausted", label: "Every Claude account is limited", default: true },
  { kind: "codeStale", label: "The host couldn't update a project's code", default: true },
  { kind: "queueStopped", label: "The queue stopped after the running agents", default: true },
  { kind: "queueDrained", label: "The run queue finished", default: true },
  { kind: "prMerged", label: "A pull request was merged", default: true },
  { kind: "landFailed", label: "A task couldn't land", default: true },
  { kind: "hostUnreachable", label: "The host can't be reached", default: true },
] as const;

export type NotifyKind = (typeof notifyKinds)[number]["kind"];

/** Kinds only the desktop app can raise (a host can't say that it is unreachable). */
export const DESKTOP_ONLY: readonly NotifyKind[] = ["hostUnreachable"];
/** Kinds only a host raises; the desktop shows them as they arrive (src/sync/live.ts). */
export const HOST_ONLY: readonly NotifyKind[] = ["codeStale"];
