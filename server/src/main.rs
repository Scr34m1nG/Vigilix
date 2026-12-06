mod api;
mod auth;
mod config;
mod db;
mod ingest;

use std::error::Error;

use axum::extract::Request;
use axum::http::header::{HeaderValue, CACHE_CONTROL};
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::{any, get};
use axum::Router;
use axum_login::{login_required, AuthManagerLayerBuilder};
use tower_http::services::{ServeDir, ServeFile};
use tower_sessions::{Expiry, SessionManagerLayer};
use time::Duration as TimeDuration;
use tracing_subscriber::EnvFilter;

use crate::auth::{AuthBackend, SqliteSessionStore};
use crate::config::Config;
use crate::db::Db;

const IMMUTABLE_ASSET_PREFIX: &str = "/_app/immutable/";
const IMMUTABLE_CACHE: &str = "public, max-age=31536000, immutable";
const NO_CACHE: &str = "no-cache";

fn cache_control(path: &str, success: bool) -> &'static str {
    // A hashed asset is content-addressed, so it is safe to cache forever; an error page is not.
    if success && path.starts_with(IMMUTABLE_ASSET_PREFIX) {
        IMMUTABLE_CACHE
    } else {
        NO_CACHE
    }
}

async fn static_cache_control(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let mut response = next.run(request).await;
    if !response.headers().contains_key(CACHE_CONTROL) {
        let value = cache_control(&path, response.status().is_success());
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static(value));
    }
    response
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env().unwrap_or_else(|err| panic!("startup failed: {err}"));

    // Warn, do not abort: Coolify also hosts this app, so a Coolify outage must not make Vigilix
    // unable to boot. The dashboard stays up and recovers once Coolify answers again.
    if let Err(err) = ingest::validate_coolify(&config).await {
        tracing::warn!(error = %err, "coolify preflight failed; starting anyway and retrying per poll cycle");
    }

    let db = Db::open(&config.db_path)?;
    db.migrate()?;

    let backend = AuthBackend::new(db.clone())?;
    if let Some((username, password)) = &config.admin {
        backend.bootstrap_user(username, password)?;
    }

    tokio::spawn(ingest::run_poller(backend.clone(), config.clone()));

    let session_layer = SessionManagerLayer::new(SqliteSessionStore::new(db.clone())?)
        .with_secure(!cfg!(debug_assertions))
        .with_expiry(Expiry::OnInactivity(TimeDuration::seconds(auth::SESSION_TTL_SECS)));

    let protected = Router::new()
        .merge(api::router())
        .layer(login_required!(AuthBackend));

    let app = Router::new()
        .route("/api", any(api::not_found))
        .route("/api/", any(api::not_found))
        .route("/api/*rest", any(api::not_found))
        .route("/api/health", get(api::health))
        .merge(auth::router())
        .merge(protected)
        .fallback_service(
            ServeDir::new(&config.web_dir)
                .fallback(ServeFile::new(config.web_dir.join("index.html"))),
        )
        .layer(AuthManagerLayerBuilder::new(backend.clone(), session_layer).build())
        .layer(axum::middleware::from_fn(static_cache_control))
        .layer(axum::middleware::from_fn(auth::security_headers))
        .with_state(backend);

    let listener = tokio::net::TcpListener::bind(&config.bind_addr).await?;
    tracing::info!(addr = %config.bind_addr, "vigilix listening");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn hashed_assets_are_immutable_and_everything_else_revalidates() {
        assert_eq!(
            cache_control("/_app/immutable/chunks/app.js", true),
            IMMUTABLE_CACHE
        );
        assert_eq!(cache_control("/_app/immutable/chunks/app.js", false), NO_CACHE);
        assert_eq!(cache_control("/", true), NO_CACHE);
        assert_eq!(cache_control("/logs/index.html", true), NO_CACHE);
        assert_eq!(cache_control("/api/overview", true), NO_CACHE);
    }

    // Exercises the real router because the risk in finding 1 is a wildcard silently
    // shadowing a defined route, which only a served request can prove.
    async fn spawn_app() -> String {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        let backend = AuthBackend::new(db.clone()).unwrap();
        let session_layer = SessionManagerLayer::new(SqliteSessionStore::new(db.clone()).unwrap());

        let protected = Router::new()
            .merge(api::router())
            .layer(login_required!(AuthBackend));

        let app = Router::new()
            .route("/api", any(api::not_found))
            .route("/api/", any(api::not_found))
            .route("/api/*rest", any(api::not_found))
            .route("/api/health", get(api::health))
            .merge(auth::router())
            .merge(protected)
            .layer(AuthManagerLayerBuilder::new(backend.clone(), session_layer).build())
            .layer(axum::middleware::from_fn(static_cache_control))
            .with_state(backend);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        base
    }

    #[tokio::test]
    async fn health_is_public_and_reports_db_and_freshness() {
        let base = spawn_app().await;
        let response = reqwest::get(format!("{base}/api/health")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["db"], true);
        assert!(body["last_poll_age_secs"].is_null() || body["last_poll_age_secs"].is_i64());
    }

    #[tokio::test]
    async fn unknown_api_path_is_json_404() {
        let base = spawn_app().await;
        for path in ["/api/does-not-exist", "/api/", "/api/a/b/c"] {
            let response = reqwest::get(format!("{base}{path}")).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{path} must be a JSON 404, not the SPA index"
            );
            assert_eq!(
                response
                    .headers()
                    .get(axum::http::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some("application/json"),
                "{path} must not be answered with HTML"
            );
            let body: serde_json::Value = response.json().await.unwrap();
            assert_eq!(body["error"], "not found");
        }
    }

    #[tokio::test]
    async fn defined_api_routes_still_reach_the_login_wall() {
        let base = spawn_app().await;
        for path in [
            "/api/overview",
            "/api/visitors",
            "/api/query",
            "/api/apps/abc/logs",
            "/api/apps/abc/toggle",
        ] {
            let response = reqwest::get(format!("{base}{path}")).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "{path} should be protected, not swallowed by the catch-all"
            );
        }
    }

    #[tokio::test]
    async fn login_route_is_not_swallowed_by_the_api_catch_all() {
        let base = spawn_app().await;
        let response = reqwest::Client::new()
            .post(format!("{base}/api/login"))
            .json(&serde_json::json!({"username": "nobody", "password": "wrong"}))
            .send()
            .await
            .unwrap();
        // 401 means the real handler ran; 404 would mean the catch-all stole it.
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    fn static_app(web_dir: std::path::PathBuf) -> Router {
        Router::<()>::new()
            .route("/api/*rest", any(api::not_found))
            .fallback_service(
                ServeDir::new(&web_dir).fallback(ServeFile::new(web_dir.join("index.html"))),
            )
            .layer(axum::middleware::from_fn(static_cache_control))
    }

    #[tokio::test]
    async fn spa_routes_and_asset_caching_behave_as_documented() {
        let web_dir = std::env::temp_dir().join(format!(
            "vigilix-static-test-{}",
            std::process::id()
        ));
        let immutable = web_dir.join("_app/immutable/chunks");
        std::fs::create_dir_all(&immutable).unwrap();
        std::fs::write(web_dir.join("index.html"), "<!doctype html>").unwrap();
        std::fs::write(immutable.join("app.js"), "console.log(1)").unwrap();

        let app = static_app(web_dir.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let header = |response: &reqwest::Response| {
            response
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };

        let hashed = reqwest::get(format!("{base}/_app/immutable/chunks/app.js"))
            .await
            .unwrap();
        assert_eq!(hashed.status(), StatusCode::OK);
        assert_eq!(header(&hashed).as_deref(), Some(IMMUTABLE_CACHE));

        // Deep SPA links are served the shell and must be revalidated, never cached for a year.
        let spa = reqwest::get(format!("{base}/logs")).await.unwrap();
        assert_eq!(spa.status(), StatusCode::OK);
        assert_eq!(header(&spa).as_deref(), Some(NO_CACHE));

        // The API subtree keeps its JSON 404 instead of falling back to the shell.
        let missing = reqwest::get(format!("{base}/api/missing")).await.unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(header(&missing).as_deref(), Some(NO_CACHE));

        std::fs::remove_dir_all(&web_dir).ok();
    }
}
