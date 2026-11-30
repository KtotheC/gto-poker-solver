import { useCallback, useEffect, useMemo, useState } from "react";
import { api, Estimate, Progress } from "./api";
import { PRESETS } from "./presets";
import { Spot, toConfig, validateSpot } from "./spot";
import { BoardPicker } from "./components/BoardPicker";
import { RangeEditor } from "./components/RangeEditor";
import { SizesEditor } from "./components/SizesEditor";
import { ExploitChart } from "./components/ExploitChart";
import { ResultsBrowser } from "./components/ResultsBrowser";

function Section({ title, children, open = true }: { title: string; children: React.ReactNode; open?: boolean }) {
  return (
    <details className="section" open={open}>
      <summary>{title}</summary>
      <div className="section-body">{children}</div>
    </details>
  );
}

function Num({ label, value, onChange, step, min }: { label: string; value: number; onChange: (n: number) => void; step?: number; min?: number }) {
  return (
    <label>
      <span>{label}</span>
      <input type="number" value={Number.isFinite(value) ? value : ""} step={step} min={min} onChange={(e) => onChange(e.target.value === "" ? NaN : +e.target.value)} />
    </label>
  );
}

export default function App() {
  const [spot, setSpot] = useState<Spot>(PRESETS[0].spot);
  const [preset, setPreset] = useState(0);
  const [estimate, setEstimate] = useState<Estimate | null>(null);
  const [estimating, setEstimating] = useState(false);
  const [estError, setEstError] = useState<string | null>(null);
  const [solveId, setSolveId] = useState<number | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [solveError, setSolveError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  const problem = validateSpot(spot);
  const cfg = useMemo(() => toConfig(spot), [spot]);
  const cfgKey = JSON.stringify(cfg);
  const running = starting || (progress?.running ?? false);

  // Memory estimate (builds the tree on the server, does not allocate). Debounced; skipped while solving.
  useEffect(() => {
    if (problem || running) return;
    setEstimating(true);
    const ctl = new AbortController();
    const t = setTimeout(() => {
      api
        .estimate(cfg, ctl.signal)
        .then((e) => {
          setEstimate(e);
          setEstError(null);
          setEstimating(false);
        })
        .catch((e) => {
          if (e.name === "AbortError") return;
          setEstimate(null);
          setEstError(String(e.message ?? e));
          setEstimating(false);
        });
    }, 700);
    return () => {
      clearTimeout(t);
      ctl.abort();
    };
  }, [cfgKey, problem, running]); // eslint-disable-line react-hooks/exhaustive-deps

  // Poll progress while a solve is running.
  useEffect(() => {
    if (solveId === null || !(progress?.running ?? true)) return;
    let live = true;
    const tick = () =>
      api
        .progress(solveId)
        .then((p) => live && setProgress(p))
        .catch((e) => live && setSolveError(String(e.message ?? e)));
    tick();
    const t = setInterval(tick, 500);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [solveId, progress?.running]);

  const start = useCallback(async () => {
    setStarting(true);
    setSolveError(null);
    setProgress(null);
    try {
      const r = await api.solve(cfg);
      setEstimate(r);
      setSolveId(r.id);
      setProgress({
        phase: "allocating",
        iteration: 0,
        max_iterations: spot.iterations,
        target_pct: spot.target_exploitability_pct,
        history: [],
        exploitability_pct: null,
        running: true,
        done: false,
        stopped: false,
        ev: null,
        error: null,
        elapsed_ms: 0,
      });
    } catch (e) {
      setSolveError(String((e as Error).message ?? e));
    } finally {
      setStarting(false);
    }
  }, [cfg, spot.iterations, spot.target_exploitability_pct]);

  const stop = () => {
    if (solveId !== null) api.stop(solveId).catch(() => {});
  };

  const loadPreset = (i: number) => {
    setPreset(i);
    setSpot(structuredClone(PRESETS[i].spot));
  };
  const upd = (patch: Partial<Spot>) => setSpot((s) => ({ ...s, ...patch }));

  const overBudget = estimate && estimate.fits === false;
  const canSolve = !problem && !running && !estError && !overBudget;

  return (
    <div className="app">
      <header className="top">
        <div className="brand">
          <span className="logo">&#9824;</span> Poker Solver
        </div>
        <select value={preset} onChange={(e) => loadPreset(+e.target.value)} title="Load a preset spot">
          {PRESETS.map((p, i) => (
            <option key={i} value={i}>
              {p.name}
            </option>
          ))}
        </select>
        <div className="grow" />
        {estimate && !running && (
          <span className={`pill ${overBudget ? "bad" : ""}`} title="Estimated regret + strategy storage">
            {estimate.memory_gb < 0.1 ? (estimate.memory_gb * 1000).toFixed(1) + " MB" : estimate.memory_gb.toFixed(2) + " GB"}
            {overBudget ? ` > ${spot.max_memory_gb} GB limit` : ""}
          </span>
        )}
        {estimating && !running && <span className="muted">estimating&hellip;</span>}
        {running ? (
          <button className="btn danger" onClick={stop} disabled={starting}>
            Stop
          </button>
        ) : (
          <button className="btn primary" onClick={start} disabled={!canSolve}>
            Solve
          </button>
        )}
      </header>

      <div className="body">
        <aside className="setup">
          <Section title="Board">
            <BoardPicker board={spot.board} onChange={(board) => upd({ board })} />
          </Section>
          <Section title="Pot and stacks">
            <div className="grid2">
              <Num label="Pot (starting street)" value={spot.starting_pot} min={0} step={0.5} onChange={(n) => upd({ starting_pot: n })} />
              <Num label="Effective stack" value={spot.effective_stack} min={0} step={1} onChange={(n) => upd({ effective_stack: n })} />
            </div>
          </Section>
          <Section title="Ranges">
            <RangeEditor title="OOP range" value={spot.oop_range} board={spot.board} onChange={(v) => upd({ oop_range: v })} />
            <RangeEditor title="IP range" value={spot.ip_range} board={spot.board} onChange={(v) => upd({ ip_range: v })} />
          </Section>
          <Section title="Bet sizes">
            <SizesEditor spot={spot} onChange={setSpot} />
          </Section>
          <Section title="Solver">
            <div className="grid2">
              <Num label="Max iterations" value={spot.iterations} min={1} onChange={(n) => upd({ iterations: n })} />
              <Num label="Target exploitability (% pot)" value={spot.target_exploitability_pct} step={0.01} min={0} onChange={(n) => upd({ target_exploitability_pct: n })} />
              <Num label="Check every (iters)" value={spot.check_every} min={1} onChange={(n) => upd({ check_every: n })} />
              <Num label="Memory limit (GB)" value={spot.max_memory_gb} min={0.1} step={1} onChange={(n) => upd({ max_memory_gb: n })} />
            </div>
          </Section>
        </aside>

        <main className="main">
          <div className="panel status">
            <div className="row between wrap">
              <div className="row gap wrap">
                <StatusBadge progress={progress} starting={starting} />
                {progress && (
                  <>
                    <Stat label="Iteration" v={`${progress.iteration} / ${progress.max_iterations}`} />
                    <Stat label="Exploitability" v={progress.exploitability_pct !== null ? progress.exploitability_pct.toFixed(4) + "% pot" : "-"} />
                    <Stat label="Target" v={Number(progress.target_pct.toPrecision(4)) + "%"} />
                    <Stat label="Time" v={(progress.elapsed_ms / 1000).toFixed(1) + " s"} />
                    {progress.ev && <Stat label="EV OOP / IP" v={`${progress.ev[0].toFixed(2)} / ${progress.ev[1].toFixed(2)}`} />}
                  </>
                )}
              </div>
              {estimate && (
                <div className="muted">
                  OOP {estimate.oop_combos} combos &middot; IP {estimate.ip_combos} combos &middot; {estimate.stats.action_nodes.toLocaleString()} decision nodes &middot;{" "}
                  {estimate.stats.terminal_nodes.toLocaleString()} terminals
                </div>
              )}
            </div>
            {problem && <div className="bad">{problem}</div>}
            {estError && !problem && <div className="bad">{estError}</div>}
            {solveError && <div className="bad">{solveError}</div>}
            {progress?.error && <div className="bad">{progress.error}</div>}
            {progress && progress.history.length > 0 && <ExploitChart history={progress.history} target={progress.target_pct} maxIter={progress.max_iterations} />}
          </div>

          {solveId !== null ? (
            <div className="panel grow-panel">
              <ResultsBrowser solveId={solveId} running={progress?.running ?? false} />
            </div>
          ) : (
            <div className="panel muted pad">Set up a spot and press Solve. Results appear here and update live as the solver runs.</div>
          )}
        </main>
      </div>
    </div>
  );
}

function Stat({ label, v }: { label: string; v: string }) {
  return (
    <div className="stat">
      <div className="muted small-text">{label}</div>
      <div className="mono">{v}</div>
    </div>
  );
}

function StatusBadge({ progress, starting }: { progress: Progress | null; starting: boolean }) {
  const phase = starting ? "building tree" : progress ? progress.phase : "idle";
  const cls = phase === "done" ? "ok" : phase === "error" ? "bad" : phase === "idle" || phase === "stopped" ? "" : "live";
  return <span className={`badge ${cls}`}>{phase}</span>;
}
