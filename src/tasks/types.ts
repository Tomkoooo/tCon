// Task board types. Mirror src-tauri/src/tasks.rs (camelCase serde).

export type AgentState =
  "idle" | "queued" | "planning" | "running" | "blocked" | "interrupted" | "limited" | "waiting" | "done" | "failed";
export type AgentMode = "work" | "plan";
export type Priority = "none" | "low" | "medium" | "high" | "urgent";

export interface Task {
  id: string;
  title: string;
  /** column id: inbox | todo | in-progress | review | done */
  status: string;
  priority: Priority | string;
  labels: string[];
  created: string;
  updated: string;
  agent: AgentState | string;
  branch: string;
  commits: string[];
  /** tCon terminal pane running the agent ("" = none) */
  paneId: string;
  /** tasks that must reach Review/Done first */
  depends: string[];
  /** git worktree the agent works in ("" = main checkout) */
  worktree: string;
  /** Claude session id of the agent (resume) */
  session: string;
  extra: [string, string][];
  /** body before the agent sections */
  description: string;
  /** "## Plan" / "## Progress log" / "## Verification" … */
  sections: string;
}

export interface Column {
  id: string;
  title: string;
}

export type AutoPickup = "off" | "ask" | "auto";
export type PickupPosition = "end" | "front" | "priority";

export interface BoardSettings {
  /** what happens when a task enters Todo */
  autoPickup: AutoPickup;
  /** where it joins the run queue */
  pickupPosition: PickupPosition;
  /** new Inbox cards get a planning agent */
  inboxAutoPlan: boolean;
  maxAgents: number;
  /** heavy jobs (builds, tests run with `tcon job --`) at a time on the machine; 0 = no limit */
  heavyJobs: number;
  /** MiB of free memory the queue keeps before starting another agent: 0 = automatic, -1 = off */
  minFreeMemMb: number;
  runMode: "rolling" | "batch" | "parallel-safe";
  batchSize: number;
  /** queue stopped: running agents finish, none start */
  paused: boolean;
  /** each agent gets its own branch + git worktree */
  isolation: "none" | "worktree";
  worktreeSetup: string;
  linkNodeModules: boolean;
  /** interrupted agents (app closed, restart): resume automatically or ask */
  resumeInterrupted: "ask" | "auto";
  /** switch to the next Claude account when an agent hits a usage limit */
  autoSwitchAccount: boolean;
  /** percent of the 5-hour limit automation leaves unused (-1 = global setting, 0 = off) */
  usageReserve5h: number;
  usageReserveWeekly: number;
  /** continue the queue after the limit resets */
  usageResume: "global" | "on" | "off";
  /** review agent: off | manual (button on Review cards) | auto (starts when tasks reach Review) */
  reviewMode: "off" | "manual" | "auto";
  /** where a verified integration goes: a pull request, or a push to the base branch */
  reviewTarget: "branch" | "push-main";
  /** fix tasks created by the review agent start without asking */
  reviewAutoFix: boolean;
  /** how many times a task may fail review before it is blocked for the user */
  reviewRounds: number;
  /** a one-off review run ("Start review"): acts like `auto` until nothing is left to review */
  reviewRun: boolean;
  /** landing reviewed work requests the ship agent */
  shipAfterReview: boolean;
  /** start the ship agent once no card is in progress or in review */
  shipRequested: boolean;
  /** "Done when…" of the run started with "Start queue" (goalLogic.ts); "" = no goal run */
  runGoal: string;
  /** this run's ship agent may merge pull requests and push; only the user sets it */
  runMayMerge: boolean;
  /** … and may deploy the way the goal says; only the user sets it */
  runMayDeploy: boolean;
  /** card of the ship agent that checks this run's goal (set by tCon) */
  runGoalCard: string;
  shared: boolean;
  /** machine that does auto-pickup, inbox planning, review and ship; "" = not chosen */
  autoRunner: string;
  /** time window of scheduled cards, "HH:MM" local time of the machine that runs the queue ("" = none) */
  scheduleStart: string;
  scheduleEnd: string;
  /** days the window starts on, 0 = Monday; [] = every day */
  scheduleDays: number[];
  /** minutes an agent gets to save after the window closes */
  scheduleGraceMin: number;
}

export const DEFAULT_SETTINGS: BoardSettings = {
  autoPickup: "off",
  pickupPosition: "end",
  inboxAutoPlan: false,
  maxAgents: 1,
  heavyJobs: 0,
  minFreeMemMb: 0,
  runMode: "rolling",
  batchSize: 2,
  paused: false,
  isolation: "none",
  worktreeSetup: "",
  linkNodeModules: true,
  resumeInterrupted: "ask",
  autoSwitchAccount: false,
  usageReserve5h: -1,
  usageReserveWeekly: -1,
  usageResume: "global",
  reviewMode: "auto",
  reviewTarget: "push-main",
  reviewAutoFix: false,
  reviewRounds: 3,
  reviewRun: false,
  shipAfterReview: true,
  shipRequested: false,
  runGoal: "",
  runMayMerge: false,
  runMayDeploy: false,
  runGoalCard: "",
  shared: false,
  autoRunner: "",
  scheduleStart: "",
  scheduleEnd: "",
  scheduleDays: [],
  scheduleGraceMin: 5,
};

export interface Board {
  version: number;
  columns: Column[];
  order: Record<string, string[]>;
  nextId: number;
  settings: BoardSettings;
  /** task ids waiting for an agent, in start order */
  runQueue: string[];
  /** batch run mode: ids of the current batch */
  batch: string[];
}

export interface BoardState {
  board: Board;
  tasks: Task[];
  /** effective order: column id → task ids */
  columns: Record<string, string[]>;
  initialized: boolean;
  errors: [string, string][];
}

export interface TaskPatch {
  title?: string;
  status?: string;
  priority?: string;
  labels?: string[];
  agent?: string;
  branch?: string;
  paneId?: string;
  depends?: string[];
  worktree?: string;
  session?: string;
  description?: string;
  /** pull request tCon watches until it merges (`pr:` key; "" clears it) */
  pr?: string;
  /** `landed:` key: its work is on the base branch, the goal run's ship agent still checks it */
  landed?: string;
  /** `plan` / `phase` / `stream` frontmatter keys (a "" value removes the key) */
  planKeys?: [string, string][];
  /** `schedule:` key of a scheduled card ("" removes it) */
  schedule?: string;
  /** `role:` key: the roster agent that does the work ("" removes it) */
  role?: string;
  /** `runner:` key: the machine that runs the card ("" removes it) */
  runner?: string;
  /** line appended to "## Progress log" */
  log?: string;
}

export const PRIORITIES: { id: Priority; label: string }[] = [
  { id: "urgent", label: "Urgent" },
  { id: "high", label: "High" },
  { id: "medium", label: "Medium" },
  { id: "low", label: "Low" },
  { id: "none", label: "No priority" },
];

/** One operation of a multi-select action (task_bulk). */
export interface BulkOp {
  id: string;
  patch?: TaskPatch;
  /** move to the end of this column */
  column?: string;
  delete?: boolean;
}
