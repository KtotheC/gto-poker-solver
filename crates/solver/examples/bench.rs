//! Benchmark: `cargo run --release -p ps-solver --example bench -- <config.toml> <iters>`
//!
//! Prints build time, memory, ms/iteration (exploitability excluded) and the
//! cost of one exploitability pass.

use std::time::Instant;

use ps_solver::{Solver, SolverConfig};

/// Process CPU seconds (user + kernel); Windows only, 0 elsewhere. Wall time
/// is noisy on a busy machine, CPU time is a steadier signal.
#[cfg(windows)]
fn cpu_seconds() -> f64 {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(h: isize, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
    (k + u) as f64 * 100e-9
}
#[cfg(not(windows))]
fn cpu_seconds() -> f64 {
    0.0
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: bench <config.toml> <iters>");
    let iters: u32 = args.next().map(|s| s.parse().expect("iters")).unwrap_or(3);
    let cfg = SolverConfig::from_toml(&std::fs::read_to_string(&path).expect("read config")).expect("parse config");

    let t = Instant::now();
    let mut s = Solver::new(&cfg).expect("build");
    let build = t.elapsed();
    println!(
        "hands: oop {} ip {} | decision nodes {} | terminals {} | memory {:.2} GB | threads {}",
        s.hands(0).len(),
        s.hands(1).len(),
        s.stats.action_nodes,
        s.stats.terminal_nodes,
        s.memory_bytes() as f64 / 1e9,
        rayon::current_num_threads()
    );
    println!("build time: {:.2} s", build.as_secs_f64());

    let t = Instant::now();
    s.allocate();
    println!("allocate: {:.2} s", t.elapsed().as_secs_f64());

    let mut times = Vec::new();
    let cpu0 = cpu_seconds();
    for _ in 0..iters {
        let t = Instant::now();
        s.iterate();
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let cpu = (cpu_seconds() - cpu0) / iters as f64;
    let total: f64 = times.iter().sum();
    let mut sorted = times.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "ms/iteration: mean {:.1} median {:.1} min {:.1} | cpu-s/iter {:.2}",
        total / iters as f64,
        sorted[sorted.len() / 2],
        sorted[0],
        cpu
    );

    let t = Instant::now();
    let e = s.exploitability_pct();
    println!("exploitability pass: {:.0} ms -> {:.4}% pot", t.elapsed().as_secs_f64() * 1e3, e);
    let ev = s.expected_values();
    println!("EV oop {:.5} ip {:.5}", ev[0], ev[1]);
}
