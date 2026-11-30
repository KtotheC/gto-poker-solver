// Spot (UI-side form state) and conversion to the server's SolverConfig JSON.

export interface Sizes {
  bet: string; // comma separated percent of pot, e.g. "33, 75"
  raise: string;
  allin: boolean;
}
export interface StreetSizes {
  oop: Sizes;
  ip: Sizes;
}
export type StreetName = "flop" | "turn" | "river";

export interface Spot {
  board: string[];
  oop_range: string;
  ip_range: string;
  starting_pot: number;
  effective_stack: number;
  flop: StreetSizes;
  turn: StreetSizes;
  river: StreetSizes;
  max_raises: number;
  allin_threshold: number;
  iterations: number;
  target_exploitability_pct: number;
  check_every: number;
  max_memory_gb: number;
}

export const emptySizes = (): Sizes => ({ bet: "", raise: "", allin: false });
export const emptyStreet = (): StreetSizes => ({ oop: emptySizes(), ip: emptySizes() });

export function parseSizes(s: string): number[] {
  return s
    .split(/[\s,;]+/)
    .map((t) => t.trim())
    .filter(Boolean)
    .map(Number)
    .filter((n) => Number.isFinite(n) && n > 0);
}

const sizesJson = (z: Sizes) => ({ bet: parseSizes(z.bet), raise: parseSizes(z.raise), allin: z.allin });
const streetJson = (s: StreetSizes) => ({ oop: sizesJson(s.oop), ip: sizesJson(s.ip) });

export function toConfig(s: Spot) {
  return {
    board: s.board.join(" "),
    oop_range: s.oop_range,
    ip_range: s.ip_range,
    starting_pot: s.starting_pot,
    effective_stack: s.effective_stack,
    flop: streetJson(s.flop),
    turn: streetJson(s.turn),
    river: streetJson(s.river),
    max_raises: s.max_raises,
    allin_threshold: s.allin_threshold,
    iterations: s.iterations,
    target_exploitability_pct: s.target_exploitability_pct,
    check_every: s.check_every,
    max_memory_gb: s.max_memory_gb,
  };
}

/** Streets that are played given the board length (3 = flop, 4 = turn, 5 = river). */
export function activeStreets(boardLen: number): StreetName[] {
  if (boardLen <= 3) return ["flop", "turn", "river"];
  if (boardLen === 4) return ["turn", "river"];
  return ["river"];
}

export function validateSpot(s: Spot): string | null {
  if (s.board.length < 3 || s.board.length > 5) return "Pick 3 to 5 board cards";
  if (!(s.starting_pot > 0)) return "Pot must be positive";
  if (!(s.effective_stack >= 0)) return "Stack must be >= 0";
  if (!s.oop_range.trim()) return "OOP range is empty";
  if (!s.ip_range.trim()) return "IP range is empty";
  return null;
}
