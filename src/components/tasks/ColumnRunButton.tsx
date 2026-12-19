import { toggleReviewRun, toggleShip } from "../../tasks/ship";
import type { BoardState } from "../../tasks/types";
import { Icon } from "../icons";

/** "Start review" on the Review column, "Ship" on the Done column. */
export function ColumnRunButton({ root, state, column }: { root: string; state: BoardState; column: string }) {
  const s = state.board.settings;
  if (column !== "review" && column !== "done") return null;
  const review = column === "review";
  const on = review ? s.reviewRun : s.shipRequested;
  const title = review
    ? on
      ? "Stop the review run"
      : "Start review: check every Review card until each is Done or sent back"
    : on
      ? "Cancel the ship request"
      : "Ship: check everything together and follow it on GitHub";
  return (
    <button
      className="sb-icon-btn"
      title={title}
      aria-label={title}
      aria-pressed={on}
      onClick={() => void (review ? toggleReviewRun : toggleShip)(root, state)}
    >
      <Icon name={on ? "stop" : review ? "play" : "check"} size={14} />
    </button>
  );
}
