use std::net::SocketAddr;

use anyhow::{Result, bail};
use sqlx::postgres::PgPoolOptions;
use tabidachi_server::auth::Role;
use tabidachi_server::config::Config;
use tabidachi_server::{AppState, MIGRATOR, router, users};
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage:
  tabidachi [serve]
  tabidachi create-admin <email>   (then set its password)
  tabidachi set-password <email>   (reads the password from stdin)
  tabidachi import-v1 --check <file>   (counts only; no database)";

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let ["import-v1", "--check", file] = args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        return check_v1(file);
    }
    let cfg = Config::from_env()?;
    let pool = PgPoolOptions::new().max_connections(10).connect(&cfg.database_url).await?;
    MIGRATOR.run(&pool).await?;

    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["serve"] => {
            tabidachi_server::images::check_dir(&cfg.data_dir)?;
            let state = AppState {
                cookie_secure: cfg.cookie_secure,
                public_url: cfg.public_url.clone(),
                behind_proxy: cfg.behind_proxy,
                geo: match &cfg.nominatim_url {
                    Some(u) => Some(std::sync::Arc::new(tabidachi_server::geo::Geo::new(u)?)),
                    None => None,
                },
                data_dir: cfg.data_dir.clone(),
                maps: match &cfg.tile_url {
                    Some(u) => Some(std::sync::Arc::new(tabidachi_server::maps::Maps::new(u, &cfg.data_dir)?)),
                    None => None,
                },
                photos: if cfg.cover_search {
                    Some(tabidachi_server::photos::Photos::start(
                        pool.clone(),
                        cfg.data_dir.clone(),
                        std::sync::Arc::new(tabidachi_server::covers::Covers::new(cfg.pexels_key.clone())?),
                        std::time::Duration::from_secs(1),
                    ))
                } else {
                    None
                },
                desk: std::sync::Arc::new(tabidachi_server::desk::Desk::new(cfg.sources.clone())?),
                ..AppState::new(pool, &cfg.secret_key)
            };
            // Expired import previews, hourly (and at start).
            let p = state.pool.clone();
            tokio::spawn(async move {
                let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
                loop {
                    every.tick().await;
                    if let Err(e) = tabidachi_server::exchange::sweep(&p).await {
                        tracing::warn!(error = %e, "sweeping expired imports failed");
                    }
                }
            });
            // Asks a restart left behind: Hermes runs are followed again.
            let st = state.clone();
            tokio::spawn(async move {
                if let Err(e) = tabidachi_server::desk::run::settle_all(&st).await {
                    tracing::warn!(error = %e, "settling asks left by a restart failed");
                }
            });
            let listener = tokio::net::TcpListener::bind(&cfg.bind).await?;
            tracing::info!(bind = %cfg.bind, "listening");
            axum::serve(listener, router(state).into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(shutdown())
                .await?;
        }
        ["create-admin", email] => {
            let id = users::create(&pool, email, Role::Admin).await?;
            println!("created admin {email} ({id}); now run set-password {email}");
        }
        ["set-password", email] => {
            // stdin, never argv: argv lands in shell history and `ps`.
            eprint!("New password for {email}: ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            users::set_password(&pool, email, line.trim_end_matches(['\r', '\n'])).await?;
            println!("password set; sessions for {email} were ended");
        }
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

/// What an import would make of a v1 file, as structure only: counts
/// and report kinds, never names, notes or values, so the output can be
/// pasted into an issue.
fn check_v1(file: &str) -> Result<()> {
    let json = std::fs::read_to_string(file)?;
    let mut new_id = uuid::Uuid::new_v4;
    let zone_ok = |z: &str| tabidachi_server::clock::zone(z).is_some();
    let env = tabidachi_core::ops::Env { new_id: &mut new_id, zone_ok: &zone_ok };
    let built =
        tabidachi_core::import_v1::convert(&json, uuid::Uuid::new_v4(), env).map_err(|e| anyhow::anyhow!("{e}"))?;
    let c = &built.report.counts;
    println!(
        "stops {}  days {}  plans {}  places {}  private {}  phrasebooks {}",
        c.stops, c.days, c.plans, c.places, c.private, c.phrasebooks
    );
    for (kind, n) in built.report.tally() {
        println!("{:<17} {n}", kind.label());
    }
    println!("{:<17} {}", "Suggested private", built.report.suggestions.len());
    Ok(())
}

/// Ctrl-C, or SIGTERM from `docker stop`: in-flight requests finish first.
async fn shutdown() {
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term => {}
    }
}
