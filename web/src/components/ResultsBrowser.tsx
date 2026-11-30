import { useEffect, useMemo, useState } from "react";
import { api, ActionNode, NodeData } from "../api";
import { actionColors, pct } from "../colors";
import { SUIT_SYMBOL } from "../cards";
import { StrategyGrid } from "./StrategyGrid";

interface Step {
  idx: number;
  label: string;
}

interface Props {
  solveId: number;
  running: boolean;
}

export function Card({ c }: { c: string }) {
  return (
    <span className={`card-chip suit-${c[1]}`}>
      {c[0]}
      {SUIT_SYMBOL[c[1]]}
    </span>
  );
}

export function ResultsBrowser({ solveId, running }: Props) {
  const [steps, setSteps] = useState<Step[]>([]);
  const [node, setNode] = useState<NodeData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const [hover, setHover] = useState<number | null>(null);
  const [pinned, setPinned] = useState<number | null>(null);

  useEffect(() => {
    setSteps([]);
    setNode(null);
    setPinned(null);
  }, [solveId]);

  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setTick((x) => x + 1), 1500);
    return () => clearInterval(t);
  }, [running]);

  const pathKey = steps.map((s) => s.idx).join(",");
  useEffect(() => {
    const ctl = new AbortController();
    api
      .node(solveId, pathKey === "" ? [] : pathKey.split(",").map(Number), ctl.signal)
      .then((n) => {
        setNode(n);
        setError(null);
      })
      .catch((e) => {
        if (e.name !== "AbortError") setError(String(e.message ?? e));
      });
    return () => ctl.abort();
  }, [solveId, pathKey, tick, running]);

  const actionNode = node?.kind === "action" ? node : null;
  const colors = useMemo(() => (actionNode ? actionColors(actionNode.actions) : []), [actionNode?.actions]); // eslint-disable-line react-hooks/exhaustive-deps

  const go = (idx: number, label: string) => {
    setSteps([...steps, { idx, label }]);
    setPinned(null);
    setHover(null);
  };

  const detail = hover ?? pinned;

  return (
    <div className="results">
      <div className="crumbs">
        <button className={`crumb ${steps.length === 0 ? "cur" : ""}`} onClick={() => setSteps([])}>
          Root
        </button>
        {steps.map((s, i) => (
          <span key={i} className="row">
            <span className="sep">/</span>
            <button className={`crumb ${i === steps.length - 1 ? "cur" : ""}`} onClick={() => setSteps(steps.slice(0, i + 1))}>
              {s.label}
            </button>
          </span>
        ))}
        {steps.length > 0 && (
          <button className="btn small" style={{ marginLeft: "auto" }} onClick={() => setSteps(steps.slice(0, -1))}>
            Back
          </button>
        )}
      </div>

      {error && <div className="bad pad">{error}</div>}

      {node?.kind === "chance" && (
        <div className="pad">
          <h4>Deal a card</h4>
          <div className="chips">
            {node.cards.map((c, i) => (
              <button key={c} className={`card-cell on suit-${c[1]}`} onClick={() => go(i, c)}>
                {c[0]}
                {SUIT_SYMBOL[c[1]]}
              </button>
            ))}
          </div>
        </div>
      )}

      {node?.kind === "terminal" && <div className="pad muted">Hand ends here (showdown or fold).</div>}

      {actionNode && (
        <div className="node">
          <div className="node-head">
            <span className={actionNode.player === 0 ? "oop-tag big" : "ip-tag big"}>{actionNode.player === 0 ? "OOP" : "IP"} to act</span>
            <span className="chips">
              {actionNode.board.map((c) => (
                <Card key={c} c={c} />
              ))}
            </span>
            <span className="muted">
              {actionNode.total_combos.toFixed(1)} combos reach &middot; iteration {actionNode.iteration}
            </span>
          </div>

          <div className="freqbar" title="Range-weighted action frequencies">
            {actionNode.frequencies.map((f, i) =>
              f > 0.0005 ? (
                <div key={i} style={{ width: `${f * 100}%`, background: colors[i] }}>
                  {f > 0.06 ? pct(f, 0) : ""}
                </div>
              ) : null,
            )}
          </div>

          <div className="actions">
            {actionNode.actions.map((a, i) => {
              const dead = actionNode.children[i] === "terminal";
              return (
                <button key={i} className="action-btn" disabled={dead} onClick={() => go(i, a.label)} title={dead ? "Hand ends" : "Go deeper"}>
                  <span className="sw" style={{ background: colors[i] }} />
                  <span className="alabel">{a.label}</span>
                  <span className="mono">{pct(actionNode.frequencies[i])}</span>
                </button>
              );
            })}
          </div>

          <div className="gridwrap">
            <StrategyGrid node={actionNode} colors={colors} selected={pinned} onHover={setHover} onSelect={(i) => setPinned(pinned === i ? null : i)} />
            <CellDetail node={actionNode} colors={colors} cell={detail} />
          </div>
        </div>
      )}
    </div>
  );
}

function CellDetail({ node, colors, cell }: { node: ActionNode; colors: string[]; cell: number | null }) {
  if (cell === null) {
    return <div className="detail muted">Hover a hand class to see the per-combo breakdown. Click to pin it.</div>;
  }
  const g = node.grid[cell];
  const rows = node.hands.filter((h) => h.class === g.class).sort((a, b) => b.reach - a.reach);
  return (
    <div className="detail">
      <div className="row between">
        <h4>{g.class}</h4>
        <span className="muted">{g.combos.toFixed(2)} combos</span>
      </div>
      {g.strategy ? (
        <>
          <div className="mix">
            {node.actions.map((a, i) => (
              <div key={i} className="row between">
                <span>
                  <span className="sw" style={{ background: colors[i] }} /> {a.label}
                </span>
                <span className="mono">{pct(g.strategy![i])}</span>
              </div>
            ))}
          </div>
          <table className="combos">
            <thead>
              <tr>
                <th>Combo</th>
                <th>Reach</th>
                <th>Mix</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {rows.map((h) => (
                <tr key={h.hand}>
                  <td className="mono">{h.hand}</td>
                  <td className="mono">{pct(h.reach, 0)}</td>
                  <td>
                    <div className="minibar">
                      {h.strategy.map((p, i) => (p > 0.002 ? <div key={i} style={{ width: `${p * 100}%`, background: colors[i] }} /> : null))}
                    </div>
                  </td>
                  <td className="mono small-text">{h.strategy.map((p) => Math.round(p * 100)).join(" / ")}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      ) : (
        <div className="muted">Not in range at this node.</div>
      )}
    </div>
  );
}
