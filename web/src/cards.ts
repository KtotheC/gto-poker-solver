export const RANKS = ["A", "K", "Q", "J", "T", "9", "8", "7", "6", "5", "4", "3", "2"];
export const SUITS = ["s", "h", "d", "c"] as const;
export const SUIT_SYMBOL: Record<string, string> = { s: "♠", h: "♥", d: "♦", c: "♣" };

export function allCards(): string[] {
  const out: string[] = [];
  for (const s of SUITS) for (const r of RANKS) out.push(r + s);
  return out;
}

/** Index 0..168 of a 13x13 grid cell: pairs on the diagonal, suited above, offsuit below. */
export function cellIndex(hi: number, lo: number, kind: "p" | "s" | "o"): number {
  if (kind === "p") return hi * 13 + hi;
  if (kind === "s") return hi * 13 + lo;
  return lo * 13 + hi;
}

export function cellLabel(r: number, c: number): string {
  if (r === c) return RANKS[r] + RANKS[c];
  if (r < c) return RANKS[r] + RANKS[c] + "s";
  return RANKS[c] + RANKS[r] + "o";
}

const w2 = (w: number) => (w >= 0.995 ? "" : ":" + String(Math.round(w * 100) / 100));

/** Serialise 169 class weights into range notation (inverse of the server parser, class level). */
export function gridToRange(grid: number[]): string {
  const w = grid.map((x) => Math.round(x * 100) / 100);
  const groups = new Map<number, string[]>();
  const add = (weight: number, tok: string) => {
    if (!groups.has(weight)) groups.set(weight, []);
    groups.get(weight)!.push(tok);
  };

  // Pairs: runs along the diagonal (rank index 0 = A).
  for (let weight of new Set(w.filter((x) => x > 0))) {
    let i = 12;
    while (i >= 0) {
      if (w[cellIndex(i, i, "p")] !== weight) {
        i--;
        continue;
      }
      let j = i;
      while (j - 1 >= 0 && w[cellIndex(j - 1, j - 1, "p")] === weight) j--;
      // pairs i (low) .. j (high)
      if (i === j) add(weight, RANKS[i] + RANKS[i]);
      else if (j === 0) add(weight, RANKS[i] + RANKS[i] + "+");
      else add(weight, RANKS[i] + RANKS[i] + "-" + RANKS[j] + RANKS[j]);
      i = j - 1;
    }
    for (const kind of ["s", "o"] as const) {
      for (let hi = 0; hi < 12; hi++) {
        // kickers lo from 12 (deuce) up to hi+1
        let lo = 12;
        while (lo > hi) {
          if (w[cellIndex(hi, lo, kind)] !== weight) {
            lo--;
            continue;
          }
          let top = lo; // highest kicker in this run (smallest index)
          while (top - 1 > hi && w[cellIndex(hi, top - 1, kind)] === weight) top--;
          const a = RANKS[hi];
          if (top === lo) add(weight, a + RANKS[lo] + kind);
          else if (top === hi + 1) add(weight, a + RANKS[lo] + kind + "+");
          else add(weight, a + RANKS[lo] + kind + "-" + a + RANKS[top] + kind);
          lo = top - 1;
        }
      }
    }
  }
  const parts: string[] = [];
  const ws = [...groups.keys()].sort((a, b) => b - a);
  for (const weight of ws) {
    for (const t of groups.get(weight)!) parts.push(t + w2(weight));
  }
  return parts.join(",");
}
