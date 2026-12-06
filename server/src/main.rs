mod api;
mod auth;
mod config;
mod db;
mod ingest;

use std::error::Error;

use axum::Router;
use axum_login::{login_required, AuthManagerLayerBuilder};
use tower_http::services::{ServeDir, ServeFile};
use tower_sessions::{Expiry, SessionManagerLayer};
use time::Duration as TimeDuration;
use tracing_subscriber::EnvFilter;

use crate::auth::{AuthBackend, SqliteSessionStore};
use crate::config::Config;
use crate::db::Db;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env().unwrap_or_else(|err| panic!("startup failed: {err}"));
    let db = Db::open(&config.db_path)?;
    db.migrate()?;

    let backend = AuthBackend::new(db.clone())?;
    if let Some((username, password)) = &config.admin {
        backend.bootstrap_user(username, password)?;
    }

    tokio::spawn(ingest::run_poller(backend.clone()));

    let session_layer = SessionManagerLayer::new(SqliteSessionStore::new(db.clone())?)
        .with_secure(!cfg!(debug_assertions))
        .with_expiry(Expiry::OnInactivity(TimeDuration::seconds(auth::SESSION_TTL_SECS)));

    let protected = Router::new()
        .merge(api::router())
        .layer(login_required!(AuthBackend));

    let app = Router::new()
        .merge(auth::router())
        .merge(protected)
        .fallback_service(
            ServeDir::new(&config.web_dir)
                .fallback(ServeFile::new(config.web_dir.join("index.html"))),
        )
        .layer(AuthManagerLayerBuilder::new(backend.clone(), session_layer).build())
        .layer(axum::middleware::from_fn(auth::security_headers))
        .with_state(backend);

    let listener = tokio::net::TcpListener::bind(&config.bind_addr).await?;
    tracing::info!(addr = %config.bind_addr, "vigilix listening");
    axum::serve(listener, app).await?;
    Ok(())
}
