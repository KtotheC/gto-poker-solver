import type { ActionNode } from "../api";

interface Props {
  node: ActionNode;
  colors: string[];
  selected: number | null;
  onHover: (i: number | null) => void;
  onSelect: (i: number) => void;
}

export function StrategyGrid({ node, colors, selected, onHover, onSelect }: Props) {
  return (
    <div className="sgrid" onMouseLeave={() => onHover(null)}>
      {node.grid.map((cell, i) => {
        const has = cell.strategy !== null;
        return (
          <div
            key={i}
            className={`scell ${has ? "" : "empty"} ${selected === i ? "sel" : ""}`}
            onMouseEnter={() => onHover(i)}
            onClick={() => onSelect(i)}
          >
            {has && (
              <div className="segs">
                {cell.strategy!.map((p, a) =>
                  p > 0.002 ? <div key={a} style={{ width: `${p * 100}%`, background: colors[a] }} /> : null,
                )}
              </div>
            )}
            <span className="lbl">{cell.class}</span>
          </div>
        );
      })}
    </div>
  );
}
