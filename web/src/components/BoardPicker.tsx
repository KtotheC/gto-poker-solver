import { SUITS, RANKS, SUIT_SYMBOL } from "../cards";

interface Props {
  board: string[];
  onChange: (b: string[]) => void;
}

export function BoardPicker({ board, onChange }: Props) {
  const toggle = (c: string) => {
    if (board.includes(c)) onChange(board.filter((x) => x !== c));
    else if (board.length < 5) onChange([...board, c]);
  };
  const street = board.length <= 3 ? "Flop" : board.length === 4 ? "Turn" : "River";
  return (
    <div>
      <div className="row between">
        <div className="chips">
          {board.length === 0 && <span className="muted">Select 3 to 5 cards</span>}
          {board.map((c) => (
            <button key={c} className={`card-chip suit-${c[1]}`} onClick={() => toggle(c)} title="Remove">
              {c[0]}
              {SUIT_SYMBOL[c[1]]}
            </button>
          ))}
        </div>
        <div className="row gap">
          <span className="muted">Solving from the {street}</span>
          <button className="btn small" onClick={() => onChange([])}>
            Clear
          </button>
        </div>
      </div>
      <div className="card-grid">
        {SUITS.map((s) =>
          RANKS.map((r) => {
            const c = r + s;
            const on = board.includes(c);
            return (
              <button
                key={c}
                className={`card-cell suit-${s} ${on ? "on" : ""}`}
                onClick={() => toggle(c)}
                disabled={!on && board.length >= 5}
              >
                {r}
                {SUIT_SYMBOL[s]}
              </button>
            );
          }),
        )}
      </div>
    </div>
  );
}
