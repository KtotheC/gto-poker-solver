import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { cellLabel, gridToRange } from "../cards";

interface Props {
  title: string;
  value: string;
  board: string[];
  onChange: (v: string) => void;
}

const EMPTY = new Array<number>(169).fill(0);

export function RangeEditor({ title, value, board, onChange }: Props) {
  const [grid, setGrid] = useState<number[]>(EMPTY);
  const [combos, setCombos] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [weight, setWeight] = useState(100);
  const painting = useRef<null | { to: number }>(null);
  const gridRef = useRef(grid);
  gridRef.current = grid;

  // Parse the text on the server (debounced) to refresh the grid, combo count and errors.
  useEffect(() => {
    const ctl = new AbortController();
    const t = setTimeout(() => {
      api
        .parseRange(value, board.join(" "), ctl.signal)
        .then((r) => {
          if (r.valid) {
            setError(null);
            setCombos(r.combos ?? 0);
            // Keep an in-progress paint stroke from being overwritten by a stale parse.
            if (!painting.current) setGrid(r.grid ?? EMPTY);
          } else {
            setError(r.error ?? "invalid range");
          }
        })
        .catch(() => {});
    }, 200);
    return () => {
      clearTimeout(t);
      ctl.abort();
    };
  }, [value, board.join(" ")]); // eslint-disable-line react-hooks/exhaustive-deps

  const paintCell = (i: number, to: number) => {
    const g = gridRef.current.slice();
    g[i] = to;
    gridRef.current = g;
    setGrid(g);
  };
  const commit = () => {
    onChange(gridToRange(gridRef.current));
  };

  const down = (i: number, e: React.MouseEvent) => {
    e.preventDefault();
    const w = weight / 100;
    const to = e.button === 2 || Math.abs(gridRef.current[i] - w) < 0.005 ? 0 : w;
    painting.current = { to };
    paintCell(i, to);
  };
  const enter = (i: number) => {
    if (painting.current) paintCell(i, painting.current.to);
  };
  useEffect(() => {
    const up = () => {
      if (painting.current) {
        painting.current = null;
        commit();
      }
    };
    window.addEventListener("mouseup", up);
    return () => window.removeEventListener("mouseup", up);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const fillAll = (w: number) => {
    const g = new Array<number>(169).fill(w);
    gridRef.current = g;
    setGrid(g);
    commit();
  };

  return (
    <div className="range-editor">
      <div className="row between">
        <h4>{title}</h4>
        <span className={error ? "bad" : "muted"}>{error ? "invalid" : combos !== null ? `${combos.toFixed(1)} combos` : ""}</span>
      </div>
      <div className="range-grid" onContextMenu={(e) => e.preventDefault()}>
        {Array.from({ length: 169 }, (_, i) => {
          const w = grid[i] ?? 0;
          const r = Math.floor(i / 13);
          const c = i % 13;
          return (
            <div
              key={i}
              className={`rcell ${r === c ? "pair" : r < c ? "suited" : "offsuit"}`}
              onMouseDown={(e) => down(i, e)}
              onMouseEnter={() => enter(i)}
              title={`${cellLabel(r, c)}  ${Math.round(w * 100)}%`}
            >
              <div className="rfill" style={{ height: `${w * 100}%` }} />
              <span>{cellLabel(r, c)}</span>
            </div>
          );
        })}
      </div>
      <div className="row gap wrap">
        <label className="row gap grow">
          <span className="muted">Weight</span>
          <input type="range" min={5} max={100} step={5} value={weight} onChange={(e) => setWeight(+e.target.value)} />
          <span className="mono w40">{weight}%</span>
        </label>
        <button className="btn small" onClick={() => fillAll(0)}>
          Clear
        </button>
        <button className="btn small" onClick={() => fillAll(1)}>
          All
        </button>
      </div>
      <textarea
        className={`mono range-text ${error ? "invalid" : ""}`}
        spellCheck={false}
        rows={3}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      {error && <div className="bad small-text">{error}</div>}
      <div className="muted small-text">Click/drag to paint at the weight; click a cell already at that weight (or right-drag) to erase.</div>
    </div>
  );
}
