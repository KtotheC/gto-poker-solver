use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};

use ps_core::{class_name, cards_mask, parse_cards, Hand, Range};
use ps_solver::{Action, Solver, SolverConfig};

const RANKS: [char; 13] = ['A', 'K', 'Q', 'J', 'T', '9', '8', '7', '6', '5', '4', '3', '2'];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- state

#[derive(Default, Clone, Serialize)]
struct Progress {
    /// "building" | "allocating" | "solving" | "done" | "stopped" | "error"
    phase: &'static str,
    iteration: u32,
    max_iterations: u32,
    target_pct: f32,
    /// `[iteration, exploitability % of pot]` samples.
    history: Vec<(u32, f32)>,
    exploitability_pct: Option<f32>,
    running: bool,
    done: bool,
    stopped: bool,
    ev: Option<[f32; 2]>,
    error: Option<String>,
    elapsed_ms: u64,
}

struct Job {
    id: u64,
    solver: Mutex<Solver>,
    progress: Mutex<Progress>,
    stop: AtomicBool,
    /// Readers waiting for the solver lock; the solve loop yields to them.
    waiting: AtomicUsize,
}

impl Job {
    fn with_solver<R>(&self, f: impl FnOnce(&Solver) -> R) -> R {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let g = lock(&self.solver);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        f(&g)
    }
}

#[derive(Default)]
struct Current {
    job: Option<Arc<Job>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Default)]
pub struct AppState {
    current: Arc<Mutex<Current>>,
    next_id: Arc<AtomicU64>,
}

type ApiError = (StatusCode, Json<Value>);
type ApiResult = Result<Json<Value>, ApiError>;

fn err(code: StatusCode, msg: impl Into<String>) -> ApiError {
    (code, Json(json!({ "error": msg.into() })))
}

fn current_job(st: &AppState, id: u64) -> Result<Arc<Job>, ApiError> {
    match &lock(&st.current).job {
        Some(j) if j.id == id => Ok(j.clone()),
        _ => Err(err(StatusCode::NOT_FOUND, format!("no solve with id {id} (only the latest solve is kept)"))),
    }
}

// ---------------------------------------------------------------- router

pub fn web_dir() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("POKER_SOLVER_WEB") {
        cands.push(p.into());
    }
    cands.push("web/dist".into());
    cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"));
    cands.into_iter().find(|p| p.join("index.html").is_file())
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/api/solve", post(solve))
        .route("/api/estimate", post(estimate))
        .route("/api/solve/{id}", get(progress))
        .route("/api/solve/{id}/stop", post(stop))
        .route("/api/solve/{id}/node", get(node))
        .route("/api/range/parse", post(range_parse))
        .with_state(state);
    match web_dir() {
        Some(dir) => {
            let index = dir.join("index.html");
            api.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
        }
        None => api,
    }
}

// ---------------------------------------------------------------- solve

fn combos_json(s: &Solver) -> Value {
    json!({
        "memory_gb": s.memory_bytes() as f64 / 1e9,
        "stats": {
            "action_nodes": s.stats.action_nodes,
            "chance_nodes": s.stats.chance_nodes,
            "terminal_nodes": s.stats.terminal_nodes,
            "storage_floats": s.stats.storage_floats,
        },
        "oop_combos": s.hands(0).len(),
        "ip_combos": s.hands(1).len(),
        "board": s.board.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
    })
}

fn parse_config(v: Value) -> Result<SolverConfig, ApiError> {
    serde_json::from_value(v).map_err(|e| err(StatusCode::BAD_REQUEST, format!("bad config: {e}")))
}

async fn build(cfg: SolverConfig) -> Result<Solver, ApiError> {
    tokio::task::spawn_blocking(move || Solver::new(&cfg))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))
}

/// Build the tree and report its size without allocating or solving.
async fn estimate(Json(v): Json<Value>) -> ApiResult {
    let cfg = parse_config(v)?;
    let max = cfg.max_memory_gb;
    let s = build(cfg).await?;
    let mut out = combos_json(&s);
    out["max_memory_gb"] = json!(max);
    out["fits"] = json!(s.memory_bytes() as f64 / 1e9 <= max as f64);
    Ok(Json(out))
}

async fn solve(State(st): State<AppState>, Json(v): Json<Value>) -> ApiResult {
    let cfg = parse_config(v)?;

    // Stop the previous solve and wait for it, so two big trees never coexist.
    let old = {
        let mut cur = lock(&st.current);
        if let Some(j) = &cur.job {
            j.stop.store(true, Ordering::SeqCst);
        }
        cur.job = None;
        cur.thread.take()
    };
    if let Some(h) = old {
        let _ = tokio::task::spawn_blocking(move || h.join()).await;
    }

    let solver = build(cfg.clone()).await?;
    let gb = solver.memory_bytes() as f64 / 1e9;
    if gb > cfg.max_memory_gb as f64 {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "tree needs {gb:.2} GB, over max_memory_gb = {}; trim bet sizes or raise the limit",
                cfg.max_memory_gb
            ),
        ));
    }
    let mut out = combos_json(&solver);
    let id = st.next_id.fetch_add(1, Ordering::SeqCst) + 1;
    out["id"] = json!(id);

    let job = Arc::new(Job {
        id,
        solver: Mutex::new(solver),
        progress: Mutex::new(Progress {
            phase: "allocating",
            max_iterations: cfg.iterations,
            target_pct: cfg.target_exploitability_pct,
            running: true,
            ..Default::default()
        }),
        stop: AtomicBool::new(false),
        waiting: AtomicUsize::new(0),
    });
    let j2 = job.clone();
    let handle = thread::Builder::new()
        .name("solver".into())
        .spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(|| run_job(&j2, &cfg)));
            if r.is_err() {
                let mut p = lock(&j2.progress);
                p.phase = "error";
                p.error = Some("solver thread panicked".into());
                p.running = false;
            }
        })
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut cur = lock(&st.current);
    cur.job = Some(job);
    cur.thread = Some(handle);
    Ok(Json(out))
}

fn run_job(job: &Job, cfg: &SolverConfig) {
    let t0 = Instant::now();
    lock(&job.solver).allocate();
    {
        let mut p = lock(&job.progress);
        p.phase = "solving";
    }
    let every = cfg.check_every.max(1);
    let mut last_measured = 0u32;
    let mut stopped = false;
    loop {
        if job.stop.load(Ordering::SeqCst) {
            stopped = true;
            break;
        }
        // Let waiting readers (node queries) in before re-taking the lock.
        while job.waiting.load(Ordering::SeqCst) > 0 {
            thread::sleep(Duration::from_millis(1));
        }
        let mut hit_target = false;
        let (iter, sample) = {
            let mut s = lock(&job.solver);
            s.iterate();
            let i = s.iteration;
            let sample = if i % every == 0 || i >= cfg.iterations {
                let x = s.exploitability_pct();
                hit_target = x <= cfg.target_exploitability_pct;
                Some(x)
            } else {
                None
            };
            (i, sample)
        };
        {
            let mut p = lock(&job.progress);
            p.iteration = iter;
            p.elapsed_ms = t0.elapsed().as_millis() as u64;
            if let Some(x) = sample {
                p.history.push((iter, x));
                p.exploitability_pct = Some(x);
                last_measured = iter;
            }
        }
        if hit_target || iter >= cfg.iterations {
            break;
        }
    }
    // Final numbers.
    let (iter, expl, ev) = {
        let s = lock(&job.solver);
        let expl = (s.iteration > 0 && s.iteration != last_measured).then(|| s.exploitability_pct());
        let ev = (s.iteration > 0).then(|| s.expected_values());
        (s.iteration, expl, ev)
    };
    let mut p = lock(&job.progress);
    if let Some(x) = expl {
        p.history.push((iter, x));
        p.exploitability_pct = Some(x);
    }
    p.iteration = iter;
    p.ev = ev;
    p.elapsed_ms = t0.elapsed().as_millis() as u64;
    p.running = false;
    p.done = true;
    p.stopped = stopped;
    p.phase = if stopped { "stopped" } else { "done" };
}

async fn progress(State(st): State<AppState>, Path(id): Path<u64>) -> ApiResult {
    let job = current_job(&st, id)?;
    let p = lock(&job.progress).clone();
    Ok(Json(serde_json::to_value(p).unwrap()))
}

async fn stop(State(st): State<AppState>, Path(id): Path<u64>) -> ApiResult {
    let job = current_job(&st, id)?;
    job.stop.store(true, Ordering::SeqCst);
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------- node

#[derive(Deserialize)]
struct NodeQuery {
    #[serde(default)]
    path: String,
}

fn parse_path(s: &str) -> Result<Vec<usize>, ApiError> {
    s.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.parse::<usize>().map_err(|_| err(StatusCode::BAD_REQUEST, format!("bad path element '{t}'"))))
        .collect()
}

fn action_json(a: &Action) -> Value {
    let (kind, amount) = match a {
        Action::Fold => ("fold", None),
        Action::Check => ("check", None),
        Action::Call => ("call", None),
        Action::Bet(x) => ("bet", Some(*x)),
        Action::Raise(x) => ("raise", Some(*x)),
        Action::AllIn(x) => ("allin", Some(*x)),
    };
    json!({ "label": a.to_string(), "kind": kind, "amount": amount })
}

/// What lies below `path`: "action", "chance" or "terminal".
fn kind_of(s: &Solver, path: &[usize]) -> &'static str {
    if s.chance_cards(path).is_some() {
        return "chance";
    }
    match s.node_info(path) {
        Ok(_) => "action",
        Err(_) => "terminal",
    }
}

fn grid_cell(class: &str) -> Option<usize> {
    let c: Vec<char> = class.chars().collect();
    let r = RANKS.iter().position(|&x| x == c[0])?;
    let k = RANKS.iter().position(|&x| x == c[1])?;
    Some(match c.get(2) {
        None => r * 13 + k,
        Some('s') => r * 13 + k,
        _ => k * 13 + r,
    })
}

fn cell_label(r: usize, c: usize) -> String {
    if r == c {
        format!("{}{}", RANKS[r], RANKS[c])
    } else if r < c {
        format!("{}{}s", RANKS[r], RANKS[c])
    } else {
        format!("{}{}o", RANKS[c], RANKS[r])
    }
}

async fn node(State(st): State<AppState>, Path(id): Path<u64>, Query(q): Query<NodeQuery>) -> ApiResult {
    let job = current_job(&st, id)?;
    let path = parse_path(&q.path)?;
    tokio::task::spawn_blocking(move || job.with_solver(|s| node_json(s, &path)))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map(Json)
}

fn node_json(s: &Solver, path: &[usize]) -> Result<Value, ApiError> {
    if let Some(cards) = s.chance_cards(path) {
        return Ok(json!({
            "kind": "chance",
            "cards": cards.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
        }));
    }
    let n = match s.node_info(path) {
        Ok(n) => n,
        Err(e) if e.contains("terminal") => return Ok(json!({ "kind": "terminal" })),
        Err(e) => return Err(err(StatusCode::BAD_REQUEST, e)),
    };
    let na = n.actions.len();
    let nh = n.hands.len();
    let children: Vec<&str> = (0..na)
        .map(|i| {
            let mut p = path.to_vec();
            p.push(i);
            kind_of(s, &p)
        })
        .collect();

    let mut hands = Vec::new();
    let mut cells: Vec<(f32, Vec<f32>)> = vec![(0.0, vec![0.0; na]); 169];
    for (h, hand) in n.hands.iter().enumerate() {
        let r = n.reach[h];
        if r <= 0.0 {
            continue;
        }
        let strat: Vec<f32> = (0..na).map(|a| n.strategy[a * nh + h]).collect();
        let class = class_name(*hand);
        if let Some(ci) = grid_cell(&class) {
            cells[ci].0 += r;
            for a in 0..na {
                cells[ci].1[a] += r * strat[a];
            }
        }
        hands.push(json!({ "hand": hand.to_string(), "class": class, "reach": r, "strategy": strat }));
    }
    let grid: Vec<Value> = (0..169)
        .map(|i| {
            let (w, sum) = &cells[i];
            let label = cell_label(i / 13, i % 13);
            if *w > 0.0 {
                json!({ "class": label, "combos": w, "strategy": sum.iter().map(|x| x / w).collect::<Vec<_>>() })
            } else {
                json!({ "class": label, "combos": 0.0, "strategy": Value::Null })
            }
        })
        .collect();

    Ok(json!({
        "kind": "action",
        "player": n.player,
        "board": n.board.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
        "actions": n.actions.iter().map(action_json).collect::<Vec<_>>(),
        "children": children,
        "frequencies": n.frequencies,
        "total_combos": n.reach.iter().sum::<f32>(),
        "iteration": s.iteration,
        "hands": hands,
        "grid": grid,
    }))
}

// ---------------------------------------------------------------- range

#[derive(Deserialize)]
struct RangeReq {
    range: String,
    #[serde(default)]
    board: String,
}

/// Validate a range string. Returns weighted combo count (board cards removed)
/// and per-class average weights as a 13x13 grid (row-major, A..2).
async fn range_parse(Json(req): Json<RangeReq>) -> ApiResult {
    let r = match Range::parse(&req.range) {
        Ok(r) => r,
        Err(e) => return Ok(Json(json!({ "valid": false, "error": e }))),
    };
    let board_mask = match parse_cards(&req.board) {
        Ok(b) => cards_mask(&b),
        Err(e) => return Ok(Json(json!({ "valid": false, "error": format!("board: {e}") }))),
    };
    let mut sum = vec![0.0f32; 169];
    let mut count = vec![0.0f32; 169];
    let mut combos = 0.0f32;
    for (i, h) in Hand::all().iter().enumerate() {
        let w = r.weights[i];
        if let Some(ci) = grid_cell(&class_name(*h)) {
            sum[ci] += w;
            count[ci] += 1.0;
        }
        if h.mask() & board_mask == 0 {
            combos += w;
        }
    }
    let grid: Vec<f32> = sum.iter().zip(&count).map(|(s, c)| if *c > 0.0 { s / c } else { 0.0 }).collect();
    Ok(Json(json!({ "valid": true, "combos": combos, "grid": grid })))
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri);
        let req = match body {
            Some(v) => {
                b = b.header("content-type", "application/json");
                b.body(Body::from(v.to_string())).unwrap()
            }
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let code = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn example(name: &str) -> Value {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
        let text = std::fs::read_to_string(p).unwrap();
        toml::from_str::<Value>(&text).unwrap()
    }

    #[tokio::test]
    async fn range_parse_endpoint() {
        let app = router(AppState::default());
        let (c, v) = call(&app, "POST", "/api/range/parse", Some(json!({"range": "AA,AKs"}))).await;
        assert_eq!(c, StatusCode::OK);
        assert_eq!(v["valid"], true);
        assert_eq!(v["combos"].as_f64().unwrap(), 10.0);
        assert_eq!(v["grid"][0].as_f64().unwrap(), 1.0); // AA cell
        assert_eq!(v["grid"][1].as_f64().unwrap(), 1.0); // AKs cell (row A, col K)
        assert_eq!(v["grid"][13].as_f64().unwrap(), 0.0); // AKo cell

        let (_, v) = call(&app, "POST", "/api/range/parse", Some(json!({"range": "AA", "board": "As Kd 2c"}))).await;
        assert_eq!(v["combos"].as_f64().unwrap(), 3.0);

        let (_, v) = call(&app, "POST", "/api/range/parse", Some(json!({"range": "AAx"}))).await;
        assert_eq!(v["valid"], false);
        assert!(v["error"].as_str().unwrap().len() > 3);
    }

    #[tokio::test]
    async fn rejects_over_memory_budget() {
        let app = router(AppState::default());
        let mut cfg = example("flop_srp_btn_bb.toml");
        cfg["max_memory_gb"] = json!(0.0001);
        let (c, v) = call(&app, "POST", "/api/solve", Some(cfg)).await;
        assert_eq!(c, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }

    #[tokio::test]
    async fn solve_river_and_browse() {
        let app = router(AppState::default());
        let (c, v) = call(&app, "POST", "/api/solve", Some(example("river_polarized.toml"))).await;
        assert_eq!(c, StatusCode::OK, "{v}");
        let id = v["id"].as_u64().unwrap();
        assert_eq!(v["oop_combos"], 6);
        assert!(v["memory_gb"].as_f64().unwrap() < 0.01);

        let mut last = Value::Null;
        for _ in 0..600 {
            let (c, p) = call(&app, "GET", &format!("/api/solve/{id}"), None).await;
            assert_eq!(c, StatusCode::OK);
            if p["done"] == true {
                last = p;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(last["done"], true, "solve did not finish");
        let x = last["exploitability_pct"].as_f64().unwrap();
        assert!(x < 0.1, "exploitability {x}% not below 0.1%");
        assert!(last["ev"].is_array());

        // Root: OOP checks (index 0).
        let (c, n) = call(&app, "GET", &format!("/api/solve/{id}/node?path="), None).await;
        assert_eq!(c, StatusCode::OK);
        assert_eq!(n["kind"], "action");
        assert_eq!(n["player"], 0);

        // 0,1: OOP faces IP's bet; call is ~50%.
        let (c, n) = call(&app, "GET", &format!("/api/solve/{id}/node?path=0,1"), None).await;
        assert_eq!(c, StatusCode::OK, "{n}");
        assert_eq!(n["player"], 0);
        let actions = n["actions"].as_array().unwrap();
        let ci = actions.iter().position(|a| a["kind"] == "call").unwrap();
        let call_freq = n["frequencies"][ci].as_f64().unwrap();
        assert!((call_freq - 0.5).abs() < 0.03, "OOP call freq {call_freq}");
        assert_eq!(n["grid"].as_array().unwrap().len(), 169);
        assert!(!n["hands"].as_array().unwrap().is_empty());

        let (c, _) = call(&app, "POST", &format!("/api/solve/{id}/stop"), None).await;
        assert_eq!(c, StatusCode::OK);
        let (c, _) = call(&app, "GET", "/api/solve/999", None).await;
        assert_eq!(c, StatusCode::NOT_FOUND);
    }
}
