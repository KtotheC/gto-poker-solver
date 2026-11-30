import type { ActionInfo } from "./api";

/** Fold blue, check/call green, bets/raises in reds darkening with size, all-in darkest. */
export function actionColors(actions: ActionInfo[]): string[] {
  const sized = actions
    .map((a, i) => ({ a, i }))
    .filter((x) => x.a.kind === "bet" || x.a.kind === "raise")
    .sort((x, y) => (x.a.amount ?? 0) - (y.a.amount ?? 0));
  const out: string[] = new Array(actions.length);
  actions.forEach((a, i) => {
    if (a.kind === "fold") out[i] = "#3b82f6";
    else if (a.kind === "check" || a.kind === "call") out[i] = "#34b36b";
    else if (a.kind === "allin") out[i] = "#8b1a2b";
    else out[i] = "";
  });
  sized.forEach((x, k) => {
    const t = sized.length === 1 ? 0.35 : k / (sized.length - 1);
    const light = 66 - t * 22; // 66% .. 44%
    out[x.i] = `hsl(2 ${72 + t * 8}% ${light}%)`;
  });
  return out;
}

export const pct = (x: number, d = 1) => (x * 100).toFixed(d) + "%";
