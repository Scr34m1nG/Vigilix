// Owned by the ingest agent: Coolify client, prober, poller loop and retention live here.
mod accesslog;
mod coolify;
mod probe;
mod retention;
mod telemetry;
mod ua;

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::auth::AuthBackend;
use crate::config::Config;
use crate::db::Db;
use coolify::CoolifyClient;

const RETENTION_INTERVAL_SECS: u64 = 60 * 60;
const COOLIFY_URL_VAR: &str = "VIGILIX_COOLIFY_URL";
const COOLIFY_TOKEN_VAR: &str = "VIGILIX_COOLIFY_TOKEN";

// 0 means "no cycle has completed yet"; kept outside the DB so a hung loop is visible.
static LAST_POLL_TS: AtomicI64 = AtomicI64::new(0);

pub fn last_poll_ts() -> Option<i64> {
    match LAST_POLL_TS.load(Ordering::Relaxed) {
        0 => None,
        ts => Some(ts),
    }
}

pub async fn validate_coolify(config: &Config) -> Result<(), String> {
    CoolifyClient::new(&config.coolify_url, &config.coolify_token)
        .applications()
        .await
        .map(|_| ())
        .map_err(|err| validation_message(&err.to_string()))
}

fn validation_message(err: &str) -> String {
    format!("coolify unreachable or rejected the token; check {COOLIFY_URL_VAR} and {COOLIFY_TOKEN_VAR}: {err}")
}

pub async fn run_poller(state: AuthBackend, config: Config) {
    let client = CoolifyClient::new(&config.coolify_url, &config.coolify_token);
    let mut cycle = tokio::time::interval(Duration::from_secs(config.poll_interval_secs.max(1)));
    let mut retention =
        tokio::time::interval(Duration::from_secs(RETENTION_INTERVAL_SECS));

    loop {
        tokio::select! {
            _ = cycle.tick() => run_cycle(&client, &state.db, &config).await,
            _ = retention.tick() => {
                if let Err(err) = retention::prune(&state.db, now_secs()) {
                    tracing::warn!(error = %err, "retention prune failed");
                }
            }
        }
    }
}

async fn run_cycle(client: &CoolifyClient, db: &Db, config: &Config) {
    let started = Instant::now();
    let now = now_secs();
    let mut summary = CycleSummary::default();

    match client.applications().await {
        Ok(apps) => {
            summary.apps = apps.len();
            if let Err(err) = coolify::upsert_apps(db, &apps, now) {
                tracing::warn!(error = %err, "app sync failed");
            }
        }
        Err(err) => tracing::warn!(error = %err, "coolify app list failed"),
    }

    if let Err(err) = sync_services(db, client, now).await {
        tracing::warn!(error = %err, "service sync failed");
    }

    // The dashboard itself is a monitored target too; it needs the configured URL, not the API.
    let self_target = coolify::self_app(&config.coolify_url);
    if let Err(err) = coolify::upsert_apps(db, &[self_target], now) {
        tracing::warn!(error = %err, "self app sync failed");
    }

    for (app_id, url) in enabled_apps(db) {
        if url.is_empty() {
            continue;
        }
        match probe::probe_and_record(db, client.http(), &app_id, &url, now).await {
            Ok(outcome) => {
                summary.probed += 1;
                if !outcome.ok {
                    summary.down += 1;
                }
            }
            Err(err) => tracing::warn!(app_id, error = %err, "probe record failed"),
        }
    }

    if let Some(path) = config.access_log_path.as_deref() {
        match accesslog::ingest_file(db, path, &enabled_apps(db)) {
            Ok(summary) => tracing::debug!(ingested = summary.ingested, unparsed = summary.unparsed, "access log ingested"),
            Err(err) => tracing::warn!(error = %err, path = %path.display(), "access log read failed"),
        }
    }

    match telemetry::aggregate_recent_days(db, now, telemetry::AGGREGATE_DAYS) {
        Ok(()) => {}
        Err(err) => tracing::warn!(error = %err, "telemetry aggregation failed"),
    }

    tracing::info!(
        elapsed_ms = started.elapsed().as_millis() as u64,
        apps = summary.apps,
        probed = summary.probed,
        down = summary.down,
        "poll cycle complete"
    );

    LAST_POLL_TS.store(now_secs(), Ordering::Relaxed);
}

async fn sync_services(db: &Db, client: &CoolifyClient, now: i64) -> Result<(), String> {
    let services = client
        .services()
        .await
        .map_err(|err| format!("service list failed: {err}"))?;
    coolify::upsert_apps(db, &services, now).map_err(|err| err.to_string())
}

fn enabled_apps(db: &Db) -> Vec<(String, String)> {
    db.with(|conn| {
        let mut stmt = conn.prepare("SELECT id, url FROM apps WHERE enabled = 1")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()
    })
    .unwrap_or_default()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Default)]
struct CycleSummary {
    apps: usize,
    probed: u64,
    down: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_message_names_both_coolify_vars() {
        let message = validation_message("401 Unauthorized");
        assert!(message.contains(COOLIFY_URL_VAR));
        assert!(message.contains(COOLIFY_TOKEN_VAR));
        assert!(message.contains("401 Unauthorized"));
    }
}
