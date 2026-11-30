import { Spot, StreetName, Sizes, activeStreets } from "../spot";

interface Props {
  spot: Spot;
  onChange: (s: Spot) => void;
}

const STREET_LABEL: Record<StreetName, string> = { flop: "Flop", turn: "Turn", river: "River" };

export function SizesEditor({ spot, onChange }: Props) {
  const streets = activeStreets(spot.board.length);
  const set = (street: StreetName, who: "oop" | "ip", patch: Partial<Sizes>) =>
    onChange({ ...spot, [street]: { ...spot[street], [who]: { ...spot[street][who], ...patch } } });

  return (
    <div>
      <table className="sizes">
        <thead>
          <tr>
            <th></th>
            <th></th>
            <th>Bet % pot</th>
            <th>Raise % pot</th>
            <th>All-in</th>
          </tr>
        </thead>
        <tbody>
          {streets.map((st) =>
            (["oop", "ip"] as const).map((who, k) => {
              const z = spot[st][who];
              return (
                <tr key={st + who}>
                  <td className="street">{k === 0 ? STREET_LABEL[st] : ""}</td>
                  <td className={who === "oop" ? "oop-tag" : "ip-tag"}>{who.toUpperCase()}</td>
                  <td>
                    <input value={z.bet} placeholder="33, 75" onChange={(e) => set(st, who, { bet: e.target.value })} />
                  </td>
                  <td>
                    <input value={z.raise} placeholder="60" onChange={(e) => set(st, who, { raise: e.target.value })} />
                  </td>
                  <td className="center">
                    <input type="checkbox" checked={z.allin} onChange={(e) => set(st, who, { allin: e.target.checked })} />
                  </td>
                </tr>
              );
            }),
          )}
        </tbody>
      </table>
      <div className="grid2">
        <label>
          <span>Max raises / street</span>
          <input type="number" min={0} max={6} value={spot.max_raises} onChange={(e) => onChange({ ...spot, max_raises: +e.target.value })} />
        </label>
        <label>
          <span>All-in threshold (stack fraction)</span>
          <input
            type="number"
            min={0.1}
            max={1}
            step={0.01}
            value={spot.allin_threshold}
            onChange={(e) => onChange({ ...spot, allin_threshold: +e.target.value })}
          />
        </label>
      </div>
      <div className="muted small-text">Raise sizes are percent of the pot after calling. Bets/raises using at least the threshold fraction of the remaining stack become all-in.</div>
    </div>
  );
}
