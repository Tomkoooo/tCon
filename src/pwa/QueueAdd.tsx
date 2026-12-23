// Adding to the run queue from the phone: one card from any column, or every idle Todo card.
import { useState } from "react";
import { Segmented } from "../components/ui";
import { Icon } from "../components/icons";
import type { BoardState, PickupPosition } from "../tasks/types";
import { enqueue } from "./queueActions";
import { idleTodo, queueCandidates } from "./queueLogic";
import type { QueueRun } from "./QueueControls";
import { Empty, Sheet } from "./ui";

export function QueueAdd({ root, state, busy, run }: QueueRun & { root: string; state: BoardState }) {
  const [adding, setAdding] = useState(false);
  // The board's setting unless picked for this add.
  const [picked, setPicked] = useState<PickupPosition | null>(null);
  const position = picked ?? state.board.settings.pickupPosition ?? "end";
  const todo = idleTodo(state);
  const groups = adding ? queueCandidates(state) : [];
  return (
    <>
      <button type="button" className="btn wide" disabled={busy} onClick={() => setAdding(true)}>
        <Icon name="plus" size={16} /> Add a task
      </button>
      {todo.length ? (
        <button
          type="button"
          className="btn wide"
          disabled={busy}
          onClick={() => void run(() => enqueue(root, todo, "end"))}
        >
          Queue all Todo ({todo.length})
        </button>
      ) : null}
      {adding && (
        <Sheet title="Add to the queue" onClose={() => setAdding(false)}>
          <div className="queue-position">
            <Segmented<PickupPosition>
              ariaLabel="Position in the queue"
              value={position}
              onChange={setPicked}
              options={[
                { value: "end", label: "At the end" },
                { value: "front", label: "At the front" },
                { value: "priority", label: "By priority" },
              ]}
            />
          </div>
          {groups.length === 0 ? <Empty>No card can be added.</Empty> : null}
          {groups.map((g) => (
            <section key={g.id}>
              <h3>{g.title}</h3>
              {g.tasks.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  className="btn wide queue-add"
                  onClick={() => {
                    setAdding(false);
                    void run(() => enqueue(root, [t.id], position));
                  }}
                >
                  <span className="mono">{t.id}</span> <span className="title">{t.title}</span>
                </button>
              ))}
            </section>
          ))}
        </Sheet>
      )}
    </>
  );
}
