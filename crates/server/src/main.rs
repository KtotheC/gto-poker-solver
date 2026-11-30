//! Local web server for the poker solver. Binds 127.0.0.1 only.

mod app;

use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("POKER_SOLVER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(7878);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let router = app::router(app::AppState::default());
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    match app::web_dir() {
        Some(d) => println!("serving web app from {}", d.display()),
        None => println!("web/dist not found; API only (run `npm run dev` in web/ for the UI)"),
    }
    println!("poker-solver server listening on http://{addr}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .unwrap();
}
