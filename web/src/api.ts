export interface ActionInfo {
  label: string;
  kind: "fold" | "check" | "call" | "bet" | "raise" | "allin";
  amount: number | null;
}

export interface GridCell {
  class: string;
  combos: number;
  strategy: number[] | null;
}

export interface HandRow {
  hand: string;
  class: string;
  reach: number;
  strategy: number[];
}

export type ChildKind = "action" | "chance" | "terminal";

export interface ActionNode {
  kind: "action";
  player: 0 | 1;
  board: string[];
  actions: ActionInfo[];
  children: ChildKind[];
  frequencies: number[];
  total_combos: number;
  iteration: number;
  hands: HandRow[];
  grid: GridCell[];
}
export interface ChanceNode {
  kind: "chance";
  cards: string[];
}
export interface TerminalNode {
  kind: "terminal";
}
export type NodeData = ActionNode | ChanceNode | TerminalNode;

export interface Estimate {
  memory_gb: number;
  max_memory_gb?: number;
  fits?: boolean;
  stats: { action_nodes: number; chance_nodes: number; terminal_nodes: number; storage_floats: number };
  oop_combos: number;
  ip_combos: number;
  board: string[];
}
export interface SolveStarted extends Estimate {
  id: number;
}

export interface Progress {
  phase: "building" | "allocating" | "solving" | "done" | "stopped" | "error";
  iteration: number;
  max_iterations: number;
  target_pct: number;
  history: [number, number][];
  exploitability_pct: number | null;
  running: boolean;
  done: boolean;
  stopped: boolean;
  ev: [number, number] | null;
  error: string | null;
  elapsed_ms: number;
}

export interface RangeInfo {
  valid: boolean;
  error?: string;
  combos?: number;
  grid?: number[];
}

async function req<T>(method: string, url: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const res = await fetch(url, {
    method,
    headers: body !== undefined ? { "content-type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
    signal,
  });
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    /* not json */
  }
  if (!res.ok) {
    const msg = (data as { error?: string } | null)?.error ?? (text || res.statusText);
    throw new Error(msg);
  }
  return data as T;
}

export const api = {
  estimate: (cfg: unknown, signal?: AbortSignal) => req<Estimate>("POST", "/api/estimate", cfg, signal),
  solve: (cfg: unknown) => req<SolveStarted>("POST", "/api/solve", cfg),
  progress: (id: number) => req<Progress>("GET", `/api/solve/${id}`),
  stop: (id: number) => req<{ ok: boolean }>("POST", `/api/solve/${id}/stop`),
  node: (id: number, path: number[], signal?: AbortSignal) =>
    req<NodeData>("GET", `/api/solve/${id}/node?path=${path.join(",")}`, undefined, signal),
  parseRange: (range: string, board: string, signal?: AbortSignal) =>
    req<RangeInfo>("POST", "/api/range/parse", { range, board }, signal),
};
