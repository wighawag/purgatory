use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use purgatory::config::{Config, load_env};
use purgatory::server::{AppState, router};
use purgatory::storage::Storage;
use tokio::net::TcpListener;

fn fail(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .init();

    let cwd = std::env::current_dir().unwrap_or_default();
    let env = load_env(&cwd);
    let config = Config::resolve(std::env::args_os(), &env);

    let storage = Storage::open(&config.db)
        .unwrap_or_else(|e| fail(format!("cannot open db {:?}: {e}", config.db)));

    println!("setting up db...");
    match storage.setup().await {
        Ok(()) => {
            println!("true");
            println!(r#"{{"success":true}}"#);
        }
        Err(e) => fail(format!("db setup failed: {e}")),
    }

    if config.reset_db {
        println!("resetting  db...");
        if let Err(e) = storage.reset().await {
            fail(format!("db reset failed: {e}"));
        }
    }

    let port = config.port;
    let rpc_url = config.rpc_url.clone();
    let state = AppState::new(config, storage);

    // The db belongs to one chain: check the upstream's identity (chain id
    // and block 0's hash) now. On a different chain the db is wiped, as
    // --reset-db does. The same check runs again before requests and before
    // forwarding held transactions, so a node replaced while purgatory runs
    // is followed.
    match state
        .chain_identity
        .ensure(&state.storage, &rpc_url, true)
        .await
    {
        Ok(check) => println!("chain identity: {}", check.identity.format()),
        Err(error) => {
            println!("chain identity not checked yet ({error}); it will be on the first request")
        }
    }

    let app = router(state);

    // All interfaces: IPv6 (dual stack where the system allows it) and IPv4.
    let mut listeners = Vec::new();
    if let Ok(l) = TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port))).await {
        listeners.push(l);
    }
    match TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await {
        Ok(l) => listeners.push(l),
        Err(e) if listeners.is_empty() => fail(format!("cannot listen on port {port}: {e}")),
        Err(_) => {} // the IPv6 socket already accepts IPv4
    }

    println!("Server is running on http://localhost:{port}");
    println!("RPC proxy configured to: {rpc_url}");
    println!("Endpoints:");
    println!("  - POST /rpc - JSON-RPC proxy endpoint");
    println!("  - GET /health - Health check");
    println!("  - GET /health/upstream - Upstream node health check");

    let mut servers = tokio::task::JoinSet::new();
    for listener in listeners {
        let app = app.clone();
        servers.spawn(async move { axum::serve(listener, app).await });
    }
    tokio::select! {
        _ = shutdown_signal() => {}
        Some(result) = servers.join_next() => {
            if let Ok(Err(e)) = result {
                fail(format!("server error: {e}"));
            }
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("signal handler");
        tokio::select! {
            _ = ctrl_c => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
    }
}
