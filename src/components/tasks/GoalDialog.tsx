// "Start queue": optionally with end criteria, which make it a goal run (tasks/goalLogic.ts).
import { useState } from "react";
import { resumeQueue } from "../../tasks/agent";
import { startGoalPatch } from "../../tasks/goalLogic";
import { useTasks } from "../../tasks/store";
import { Modal } from "../Modal";
import { Toggle } from "../ui";

const LAST_GOAL = "tcon.lastGoal";

export function GoalDialog({ root, isolated, onClose }: { root: string; isolated: boolean; onClose(): void }) {
  const [goal, setGoal] = useState(() => localStorage.getItem(LAST_GOAL) ?? "");
  const [mayMerge, setMayMerge] = useState(false);
  const [mayDeploy, setMayDeploy] = useState(false);
  const start = async () => {
    onClose();
    const text = goal.trim();
    if (text) {
      localStorage.setItem(LAST_GOAL, text);
      await useTasks.getState().saveSettings(root, startGoalPatch({ goal: text, mayMerge, mayDeploy }));
    }
    await resumeQueue(root);
  };
  return (
    <Modal title="Start queue" onClose={onClose}>
      {/* The queue panel stays open behind the dialog. */}
      <div className="tkq-goal" data-queue-keep>
        <label className="tkq-goal-field">
          Done when… (optional)
          <textarea
            rows={4}
            autoFocus
            maxLength={2000}
            value={goal}
            placeholder="e.g. all checks pass, it is merged and pushed, and the site works"
            onChange={(e) => setGoal(e.target.value)}
          />
        </label>
        <p>
          With end criteria, reviewed cards stay in Review until a ship agent confirms them, then move to Done. Without,
          the queue just starts.
        </p>
        {goal.trim() && (
          <>
            <div className="tkq-goal-tick">
              <span>The ship agent may merge pull requests and push</span>
              <Toggle checked={mayMerge} onChange={setMayMerge} />
            </div>
            <div className="tkq-goal-tick">
              <span>The ship agent may deploy</span>
              <Toggle checked={mayDeploy} onChange={setMayDeploy} />
            </div>
            {!isolated && (
              <p>
                Tasks without their own worktree are not reviewed one by one: the ship agent checks them on the base
                branch.
              </p>
            )}
          </>
        )}
        <div className="tkq-goal-actions">
          <button className="btn small ghost" onClick={onClose}>
            Cancel
          </button>
          <button className="btn small primary" onClick={() => void start()}>
            Start
          </button>
        </div>
      </div>
    </Modal>
  );
}
