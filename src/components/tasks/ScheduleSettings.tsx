// The time window of scheduled cards (Run queue panel). Rows of the panel's settings grid.
import { SCHEDULE_KEEP_AWAKE_KEY } from "../../remote/bridge";
import { isRemotePath } from "../../remote/paths";
import type { BoardSettings } from "../../tasks/types";
import { useSetting } from "../settingsKit";
import { CommitInput, Select, Toggle } from "../ui";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const TIME = /^([01]?\d|2[0-3]):[0-5]\d$/;

export function ScheduleSettings({
  root,
  s,
  save,
}: {
  root: string;
  s: BoardSettings;
  save(patch: Partial<BoardSettings>): void;
}) {
  const [awake, setAwake] = useSetting<boolean>(SCHEDULE_KEEP_AWAKE_KEY, true);
  const days = s.scheduleDays ?? [];
  const on = (d: number) => !days.length || days.includes(d);
  const toggle = (d: number) => {
    const next = DAYS.map((_, i) => i).filter((i) => (i === d ? !on(i) : on(i)));
    // All seven = every day; none would mean the same, so the last one stays.
    if (next.length) save({ scheduleDays: next.length === 7 ? [] : next });
  };
  const time = (key: "scheduleStart" | "scheduleEnd", label: string) => (
    <CommitInput
      value={s[key] ?? ""}
      placeholder={label}
      width={64}
      onCommit={(v) => (!v.trim() || TIME.test(v.trim())) && save({ [key]: v.trim() })}
    />
  );
  return (
    <>
      <span
        className="tkq-label"
        title={`Scheduled tasks only run between these times (24-hour, ${isRemotePath(root) ? "the host's" : "this computer's"} clock). An end before the start runs overnight. When it closes, agents are told to save, then stopped, and continue next time.`}
      >
        Scheduled tasks run
      </span>
      <span className="tkq-window">
        {time("scheduleStart", "22:00")}
        <span>to</span>
        {time("scheduleEnd", "06:00")}
      </span>
      {s.scheduleStart && s.scheduleEnd && (
        <>
          <span className="tkq-label" title="The days the window starts on">
            On
          </span>
          <span className="tkq-window" role="group" aria-label="Days the window starts on">
            {DAYS.map((name, d) => (
              <button
                key={name}
                className={`btn small ghost${on(d) ? " on" : ""}`}
                aria-pressed={on(d)}
                onClick={() => toggle(d)}
              >
                {name}
              </button>
            ))}
          </span>
          <span
            className="tkq-label"
            title="How long an agent has to commit and note its progress before it is stopped"
          >
            Time to save at the end
          </span>
          <Select
            ariaLabel="Time to save at the end"
            value={String(s.scheduleGraceMin ?? 5)}
            onChange={(v) => save({ scheduleGraceMin: Number(v) })}
          >
            {[2, 5, 10, 15, 30].map((n) => (
              <option key={n} value={n}>
                {n} minutes
              </option>
            ))}
          </Select>
          {!isRemotePath(root) && (
            <>
              <span
                className="tkq-label"
                title="While scheduled tasks wait or run, keep the computer from idle-sleeping (all boards). A closed lid or a manual sleep still stops everything."
              >
                Keep this computer awake
              </span>
              <Toggle checked={awake} onChange={setAwake} />
            </>
          )}
        </>
      )}
    </>
  );
}
