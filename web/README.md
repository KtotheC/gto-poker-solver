# Poker Solver web UI

React + TypeScript (Vite) front end for the Rust solver server (`crates/server`, binary `poker-solver-server`).
Everything runs locally; the server binds `127.0.0.1:7878` only.

## Run (development)

```powershell
# from the repo root
powershell -ExecutionPolicy Bypass -File scripts\dev.ps1
```

This builds and starts the server, then runs the Vite dev server at <http://localhost:5173>
(it proxies `/api` to `127.0.0.1:7878`).

Manually, in two terminals:

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo run --release -p ps-server        # API on 127.0.0.1:7878
cd web; npm install; npm run dev         # UI on localhost:5173
```

## Run (single binary + built UI)

```powershell
cd web; npm install; npm run build       # writes web/dist
cd ..; cargo run --release -p ps-server  # serves the UI and API at http://127.0.0.1:7878
```

The server looks for the UI in `$POKER_SOLVER_WEB`, then `./web/dist`, then `web/dist` next to the source tree.
`POKER_SOLVER_PORT` changes the port (the Vite proxy assumes 7878).

## Using it

1. Pick a preset (the three `examples/*.toml` spots) or set up your own: board, pot/stack, ranges, bet sizes.
2. Ranges: click or drag on the 13x13 grid to paint at the chosen weight; a click on a cell already at that
   weight (or right-drag) erases. The text box below is kept in sync and can be edited directly
   (`22+,ATs+,KQo:0.5`). The combo count after board removal is shown.
3. The header shows the estimated memory for the tree; Solve is disabled when it exceeds the memory limit.
4. Solve runs on the server; exploitability updates live. Stop ends it early; results stay browsable.
5. Browse: click actions to walk the tree (breadcrumbs go back), pick a card at chance nodes. In the grid each
   cell shows the action mix (blue fold, green check/call, reds for bets/raises, dark red all-in); hover for the
   per-combo breakdown, click to pin.

Bet and raise sizes are percent of the pot; raises are percent of the pot after calling.

## Scripts

- `npm run dev` - Vite dev server
- `npm run build` - type-check and build to `dist/`
- `npm run typecheck` - type-check only

## API

| Method | Path | Purpose |
| --- | --- | --- |
| POST | `/api/estimate` | tree size and memory for a config, nothing allocated |
| POST | `/api/solve` | start a solve (stops the previous one); 422 if over `max_memory_gb` |
| GET | `/api/solve/{id}` | progress, exploitability history, EV |
| POST | `/api/solve/{id}/stop` | stop early |
| GET | `/api/solve/{id}/node?path=0,1,5` | strategy at a node (or card list at a chance node) |
| POST | `/api/range/parse` | validate a range string, combo count, 13x13 class weights |
