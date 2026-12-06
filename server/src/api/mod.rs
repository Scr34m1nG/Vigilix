use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::types::ValueRef;
use rusqlite::{params, params_from_iter, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::{Date, Duration, OffsetDateTime};
use tokio::task::spawn_blocking;

use crate::auth::AuthBackend;

const LOGS_PAGE_SIZE: i64 = 50;
const DAY_SECS: i64 = 24 * 60 * 60;
const MAX_QUERY_BYTES: usize = 100_000;
const VISITORS_PAGE_SIZE: i64 = 50;
const VISITORS_DEFAULT_DAYS: i64 = 7;
const VISITORS_MIN_DAYS: i64 = 1;
const VISITORS_MAX_DAYS: i64 = 90;
const ATTEMPT_PAGE_SIZE: i64 = 50;
const SHARE_PRECISION: f64 = 1_000.0;
const MAX_RESULT_ROWS: usize = 5_000;
const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;
const BLOB_PLACEHOLDER_LIMIT: usize = 256;
const NOT_FOUND_MESSAGE: &str = "not found";
const HEALTH_OK: &str = "ok";
const HEALTH_DEGRADED: &str = "degraded";

#[derive(Debug, Serialize)]
struct OverviewApp {
    id: String,
    name: String,
    url: String,
    kind: String,
    enabled: bool,
    status: Status,
    response_ms: Option<i64>,
    uptime_24h: Option<f64>,
    uptime_7d: Option<f64>,
    last_error: Option<LastError>,
    visitors_7d: Vec<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Up,
    Down,
    Unknown,
}

#[derive(Debug, Serialize)]
struct LastError {
    ts: i64,
    message: String,
}

#[derive(Debug, Serialize)]
struct LogEntry {
    ts: i64,
    method: Option<String>,
    path: Option<String>,
    status: Option<i64>,
    ip: Option<String>,
    user_agent: Option<String>,
    response_ms: Option<i64>,
    country: Option<String>,
    is_bot: bool,
    device: Option<String>,
    browser: Option<String>,
    os: Option<String>,
    is_login: bool,
}

#[derive(Debug, Serialize)]
struct LogsPage {
    total: i64,
    page: i64,
    page_size: i64,
    entries: Vec<LogEntry>,
}

#[derive(Debug, Serialize)]
struct VisitorsPage {
    total: usize,
    page: i64,
    page_size: i64,
    entries: Vec<VisitorEntry>,
}

#[derive(Debug, Serialize)]
struct VisitorEntry {
    ip: String,
    country: Option<String>,
    hits: i64,
    bots: i64,
    is_bot: bool,
    app_count: i64,
    apps: Vec<VisitorApp>,
    first_seen: i64,
    last_seen: i64,
    user_agent: Option<String>,
}

#[derive(Debug, Serialize)]
struct VisitorApp {
    id: String,
    name: String,
    hits: i64,
}

#[derive(Debug, Serialize)]
struct DevicesReport {
    days: i64,
    requests: i64,
    humans: i64,
    bots: i64,
    devices: Vec<DeviceBucket>,
    browsers: Vec<BrowserBucket>,
    os: Vec<OsBucket>,
}

#[derive(Debug, Serialize)]
struct DeviceBucket {
    device: String,
    requests: i64,
    share: f64,
    bots: i64,
}

#[derive(Debug, Serialize)]
struct BrowserBucket {
    browser: String,
    requests: i64,
    share: f64,
}

#[derive(Debug, Serialize)]
struct OsBucket {
    os: String,
    requests: i64,
    share: f64,
}

#[derive(Debug, Serialize)]
struct AttemptsPage {
    total: i64,
    page: i64,
    page_size: i64,
    summary: AttemptsSummary,
    entries: Vec<AttemptEntry>,
}

#[derive(Debug, Serialize)]
struct AttemptsSummary {
    failed: i64,
    success: i64,
    unique_ips: i64,
    bot_attempts: i64,
}

#[derive(Debug, Serialize)]
struct AttemptEntry {
    ts: i64,
    app_id: String,
    app_name: String,
    path: Option<String>,
    status: Option<i64>,
    ip: Option<String>,
    country: Option<String>,
    user_agent: Option<String>,
    browser: Option<String>,
    os: Option<String>,
    device: Option<String>,
    is_bot: bool,
}

#[derive(Debug, Serialize)]
struct QueryResult {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    row_count: i64,
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct ToggleResponse {
    enabled: bool,
}

#[derive(Debug, Serialize)]
struct HealthBody {
    status: &'static str,
    db: bool,
    last_poll_age_secs: Option<i64>,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(err: rusqlite::Error) -> Self {
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
    }
}

#[derive(Debug, Deserialize)]
struct LogsParams {
    from: Option<String>,
    status: Option<String>,
    q: Option<String>,
    page: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VisitorsParams {
    days: Option<String>,
    q: Option<String>,
    page: Option<String>,
    country: Option<String>,
}

#[derive(Debug)]
struct VisitorsQuery {
    since: i64,
    term: Option<String>,
    country: Option<String>,
    page: i64,
}

#[derive(Debug, Deserialize)]
struct DevicesParams {
    days: Option<String>,
    app_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AttemptsParams {
    days: Option<String>,
    page: Option<String>,
    app_id: Option<String>,
    only_failed: Option<String>,
}

#[derive(Debug)]
struct DevicesQuery {
    days: i64,
    since: i64,
    app_id: Option<String>,
}

#[derive(Debug)]
struct AttemptsQuery {
    since: i64,
    page: i64,
    app_id: Option<String>,
    only_failed: bool,
}

#[derive(Debug)]
struct LogQuery {
    from_ts: Option<i64>,
    from_date: Option<String>,
    status: Option<i64>,
    q: Option<String>,
    page: i64,
}

fn present(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

#[derive(Debug)]
enum QueryError {
    Bad(String),
    Internal(String),
}

impl QueryError {
    fn message(&self) -> &str {
        match self {
            QueryError::Bad(message) | QueryError::Internal(message) => message,
        }
    }
}

impl From<QueryError> for ApiError {
    fn from(err: QueryError) -> Self {
        let status = match err {
            QueryError::Bad(_) => StatusCode::BAD_REQUEST,
            QueryError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError(status, err.message().to_string())
    }
}

#[derive(Debug, Deserialize)]
struct QueryRequest {
    sql: String,
}

pub fn router() -> Router<AuthBackend> {
    Router::new()
        .route("/api/overview", get(overview))
        .route("/api/apps/:id/toggle", post(toggle))
        .route("/api/apps/:id/logs", get(logs))
        .route("/api/visitors", get(visitors))
        .route("/api/telemetry/devices", get(devices))
        .route("/api/security/attempts", get(attempts))
        .route("/api/query", post(query))
        .layer(axum::middleware::from_fn(crate::auth::security_headers))
}

/// Catches any `/api/*` path with no matching route so a typo cannot return the SPA index as 200.
pub async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(ErrorBody {
            error: NOT_FOUND_MESSAGE.to_string(),
        }),
    )
        .into_response()
}

pub async fn health(State(backend): State<AuthBackend>) -> Response {
    let db_ts = backend.db.with(latest_probe_ts);
    let age = match &db_ts {
        // The in-memory cycle stamp covers a cycle that ran with nothing left to probe.
        Ok(ts) => ts
            .iter()
            .copied()
            .chain(crate::ingest::last_poll_ts())
            .max()
            .map(|newest| now_ts() - newest),
        Err(_) => None,
    };
    let healthy = db_ts.is_ok();
    let body = HealthBody {
        status: if healthy { HEALTH_OK } else { HEALTH_DEGRADED },
        db: healthy,
        last_poll_age_secs: age,
    };
    let status = if healthy {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body)).into_response()
}

fn latest_probe_ts(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT MAX(ts) FROM probe_results", [], |row| row.get(0))
}

fn now_ts() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}


async fn overview(State(backend): State<AuthBackend>) -> Result<Json<Vec<OverviewApp>>, ApiError> {
    let now = OffsetDateTime::now_utc();
    let (now, today) = (now.unix_timestamp(), now.date());
    let apps = backend.db.with(|conn| overview_apps(conn, now, today))?;
    Ok(Json(apps))
}

fn overview_apps(conn: &Connection, now: i64, today: Date) -> rusqlite::Result<Vec<OverviewApp>> {
    let days: Vec<String> = (0..7)
        .rev()
        .map(|offset| (today - Duration::days(offset)).to_string())
        .collect();
    let week_start = days[0].clone();

    let apps: Vec<(String, String, String, String, bool)> = conn
        .prepare("SELECT id, name, url, kind, enabled FROM apps ORDER BY name")?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get::<_, i64>(4)? != 0,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut latest_stmt = conn.prepare(
        "SELECT ok, response_ms FROM probe_results WHERE app_id = ?1 ORDER BY ts DESC, id DESC LIMIT 1",
    )?;
    let mut window_stmt = conn.prepare(
        "SELECT COUNT(*), COALESCE(SUM(ok), 0) FROM probe_results WHERE app_id = ?1 AND ts >= ?2",
    )?;
    let mut last_error_stmt = conn.prepare(
        "SELECT ts, status_code FROM probe_results WHERE app_id = ?1 AND ok = 0 ORDER BY ts DESC, id DESC LIMIT 1",
    )?;
    let mut visits_stmt = conn.prepare(
        "SELECT date, unique_visitors FROM telemetry_daily WHERE app_id = ?1 AND date >= ?2",
    )?;

    let mut result = Vec::with_capacity(apps.len());
    for (id, name, url, kind, enabled) in apps {
        let latest = latest_stmt
            .query_row([&id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?))
            })
            .optional()?;
        let status = match latest.as_ref().map(|(ok, _)| *ok != 0) {
            Some(true) => Status::Up,
            Some(false) => Status::Down,
            None => Status::Unknown,
        };
        let response_ms = latest.as_ref().and_then(|(_, ms)| *ms);

        let mut uptime = |since: i64| -> rusqlite::Result<Option<f64>> {
            let (total, ok): (i64, i64) =
                window_stmt.query_row(params![&id, since], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok((total > 0).then(|| 100.0 * ok as f64 / total as f64))
        };
        let uptime_24h = uptime(now - DAY_SECS)?;
        let uptime_7d = uptime(now - 7 * DAY_SECS)?;

        let last_error = last_error_stmt
            .query_row([&id], |row| {
                Ok(LastError {
                    ts: row.get(0)?,
                    message: match row.get::<_, Option<i64>>(1)? {
                        Some(code) => format!("HTTP {code}"),
                        None => "unreachable".to_string(),
                    },
                })
            })
            .optional()?;

        let visitor_map: HashMap<String, i64> = visits_stmt
            .query_map(params![&id, &week_start], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let visitors_7d = days
            .iter()
            .map(|day| visitor_map.get(day).copied().unwrap_or(0))
            .collect();

        result.push(OverviewApp {
            id,
            name,
            url,
            kind,
            enabled,
            status,
            response_ms,
            uptime_24h,
            uptime_7d,
            last_error,
            visitors_7d,
        });
    }
    Ok(result)
}

async fn toggle(
    Path(id): Path<String>,
    State(backend): State<AuthBackend>,
) -> Result<Json<ToggleResponse>, ApiError> {
    let enabled = backend.db.with(|conn| toggle_app(conn, &id))?;
    match enabled {
        Some(value) => Ok(Json(ToggleResponse {
            enabled: value != 0,
        })),
        None => Err(ApiError(StatusCode::NOT_FOUND, "app not found".into())),
    }
}

fn toggle_app(conn: &Connection, id: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "UPDATE apps SET enabled = 1 - enabled WHERE id = ?1 RETURNING enabled",
        [id],
        |row| row.get(0),
    )
    .optional()
}

async fn logs(
    State(backend): State<AuthBackend>,
    Path(id): Path<String>,
    Query(params): Query<LogsParams>,
) -> Result<Json<LogsPage>, ApiError> {
    let query = parse_log_query(
        params.from.as_deref(),
        params.status.as_deref(),
        params.q.as_deref(),
        params.page.as_deref(),
    )?;
    let page = backend.db.with(|conn| logs_page(conn, &id, &query))?;
    Ok(Json(page))
}

fn parse_log_query(
    from: Option<&str>,
    status: Option<&str>,
    q: Option<&str>,
    page: Option<&str>,
) -> Result<LogQuery, ApiError> {
    let mut from_ts = None;
    let mut from_date = None;
    if let Some(raw) = present(from) {
        if let Ok(ts) = raw.parse::<i64>() {
            from_ts = Some(ts);
        } else if is_iso_date(raw) {
            from_date = Some(raw.to_string());
        } else {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "invalid 'from': expected unix seconds or YYYY-MM-DD".into(),
            ));
        }
    }

    let status = present(status)
        .map(|raw| {
            raw.parse::<i64>().map_err(|_| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "invalid 'status': expected a status code".into(),
                )
            })
        })
        .transpose()?;
    let page = present(page)
        .map(|raw| {
            raw.parse::<i64>().map_err(|_| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "invalid 'page': expected an integer".into(),
                )
            })
        })
        .transpose()?
        .filter(|value| *value >= 1)
        .unwrap_or(1);

    Ok(LogQuery {
        from_ts,
        from_date,
        status,
        q: present(q).map(str::to_string),
        page,
    })
}

fn is_iso_date(raw: &str) -> bool {
    let parts: Vec<&str> = raw.split('-').collect();
    match parts.as_slice() {
        [year, month, day] => match (
            year.parse::<i64>(),
            month.parse::<i64>(),
            day.parse::<i64>(),
        ) {
            (Ok(y), Ok(m), Ok(d)) => y >= 1000 && (1..=12).contains(&m) && (1..=31).contains(&d),
            _ => false,
        },
        _ => false,
    }
}

fn logs_page(conn: &Connection, app_id: &str, query: &LogQuery) -> rusqlite::Result<LogsPage> {
    let mut conditions = vec!["app_id = ?".to_string()];
    let mut values: Vec<String> = vec![app_id.to_string()];

    if let Some(ts) = query.from_ts {
        conditions.push("ts >= CAST(? AS INTEGER)".to_string());
        values.push(ts.to_string());
    }
    if let Some(date) = &query.from_date {
        conditions.push("ts >= CAST(strftime('%s', ?) AS INTEGER)".to_string());
        values.push(date.clone());
    }
    if let Some(status) = query.status {
        conditions.push("status = CAST(? AS INTEGER)".to_string());
        values.push(status.to_string());
    }
    if let Some(term) = &query.q {
        conditions.push("(path LIKE ? OR ip LIKE ? OR user_agent LIKE ?)".to_string());
        let pattern = format!("%{term}%");
        values.extend([pattern.clone(), pattern.clone(), pattern]);
    }

    let where_clause = conditions.join(" AND ");
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM request_logs WHERE {where_clause}"),
        params_from_iter(values.iter()),
        |row| row.get(0),
    )?;

    let offset = (query.page - 1).saturating_mul(LOGS_PAGE_SIZE);
    let entries: Vec<LogEntry> = conn
        .prepare(&format!(
            "SELECT ts, method, path, status, ip, user_agent, response_ms, country,
                    COALESCE(is_bot, 0), device, browser, os, COALESCE(is_login, 0)
             FROM request_logs
             WHERE {where_clause} ORDER BY ts DESC, id DESC LIMIT {LOGS_PAGE_SIZE} OFFSET {offset}"
        ))?
        .query_map(params_from_iter(values.iter()), |row| {
            Ok(LogEntry {
                ts: row.get(0)?,
                method: row.get(1)?,
                path: row.get(2)?,
                status: row.get(3)?,
                ip: row.get(4)?,
                user_agent: row.get(5)?,
                response_ms: row.get(6)?,
                country: row.get(7)?,
                is_bot: row.get::<_, i64>(8)? != 0,
                device: row.get(9)?,
                browser: row.get(10)?,
                os: row.get(11)?,
                is_login: row.get::<_, i64>(12)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    Ok(LogsPage {
        total,
        page: query.page,
        page_size: LOGS_PAGE_SIZE,
        entries,
    })
}

async fn visitors(
    State(backend): State<AuthBackend>,
    Query(params): Query<VisitorsParams>,
) -> Result<Json<VisitorsPage>, ApiError> {
    let query = parse_visitors_query(
        params.days.as_deref(),
        params.q.as_deref(),
        params.page.as_deref(),
        params.country.as_deref(),
        OffsetDateTime::now_utc().unix_timestamp(),
    )?;
    let page = backend.db.with(|conn| visitors_page(conn, &query))?;
    Ok(Json(page))
}

fn parse_days(days: Option<&str>) -> Result<i64, ApiError> {
    Ok(present(days)
        .map(|raw| {
            raw.parse::<i64>().map_err(|_| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "invalid 'days': expected an integer".into(),
                )
            })
        })
        .transpose()?
        .unwrap_or(VISITORS_DEFAULT_DAYS)
        .clamp(VISITORS_MIN_DAYS, VISITORS_MAX_DAYS))
}

fn parse_visitors_query(
    days: Option<&str>,
    q: Option<&str>,
    page: Option<&str>,
    country: Option<&str>,
    now: i64,
) -> Result<VisitorsQuery, ApiError> {
    let days = parse_days(days)?;
    let page = present(page)
        .map(|raw| {
            raw.parse::<i64>().map_err(|_| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "invalid 'page': expected an integer".into(),
                )
            })
        })
        .transpose()?
        .filter(|value| *value >= 1)
        .unwrap_or(1);

    Ok(VisitorsQuery {
        since: now - days * DAY_SECS,
        term: present(q).map(str::to_string),
        country: present(country).map(|raw| raw.trim().to_ascii_uppercase()),
        page,
    })
}

fn visitors_page(conn: &Connection, query: &VisitorsQuery) -> rusqlite::Result<VisitorsPage> {
    let mut conditions = vec!["ip IS NOT NULL".to_string(), "ts >= ?".to_string()];
    let mut values: Vec<String> = vec![query.since.to_string()];

    if let Some(term) = &query.term {
        conditions.push("ip LIKE ?".to_string());
        values.push(format!("%{term}%"));
    }
    if let Some(country) = &query.country {
        conditions.push("country = ?".to_string());
        values.push(country.clone());
    }
    let where_clause = conditions.join(" AND ");

    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(DISTINCT ip) FROM request_logs WHERE {where_clause}"),
        params_from_iter(values.iter()),
        |row| row.get(0),
    )?;

    let offset = (query.page - 1).saturating_mul(VISITORS_PAGE_SIZE);
    let rows: Vec<VisitorRow> = conn
        .prepare(&format!(
            "SELECT ip, COUNT(*), COUNT(DISTINCT app_id), MIN(ts), MAX(ts),
                    COALESCE(SUM(is_bot), 0), COALESCE(MAX(is_bot), 0)
             FROM request_logs
             WHERE {where_clause}
             GROUP BY ip ORDER BY COUNT(*) DESC, MAX(ts) DESC, ip
             LIMIT {VISITORS_PAGE_SIZE} OFFSET {offset}"
        ))?
        .query_map(params_from_iter(values.iter()), |row| {
            Ok(VisitorRow {
                ip: row.get(0)?,
                hits: row.get(1)?,
                app_count: row.get(2)?,
                first_seen: row.get(3)?,
                last_seen: row.get(4)?,
                bots: row.get(5)?,
                is_bot: row.get::<_, i64>(6)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let page = VisitorsPage {
        total: total.max(0) as usize,
        page: query.page,
        page_size: VISITORS_PAGE_SIZE,
        entries: Vec::new(),
    };
    if rows.is_empty() {
        return Ok(page);
    }

    let ips: Vec<&str> = rows.iter().map(|row| row.ip.as_str()).collect();
    let mut apps = visitor_apps(conn, query.since, &ips)?;
    let countries = visitor_countries(conn, query.since, &ips)?;
    let agents = visitor_agents(conn, query.since, &ips)?;

    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        let entry_apps = apps.remove(row.ip.as_str()).unwrap_or_default();
        entries.push(VisitorEntry {
            country: countries.get(&row.ip).cloned(),
            user_agent: agents.get(&row.ip).cloned(),
            apps: entry_apps,
            ip: row.ip,
            hits: row.hits,
            bots: row.bots,
            is_bot: row.is_bot,
            app_count: row.app_count,
            first_seen: row.first_seen,
            last_seen: row.last_seen,
        });
    }
    Ok(VisitorsPage { entries, ..page })
}

fn in_clause(count: usize) -> String {
    std::iter::repeat("?").take(count).collect::<Vec<_>>().join(",")
}

fn visitor_apps(conn: &Connection, since: i64, ips: &[&str]) -> rusqlite::Result<HashMap<String, Vec<VisitorApp>>> {
    let sql = format!(
        "SELECT r.ip, r.app_id, COALESCE(a.name, r.app_id), COUNT(*)
         FROM request_logs r LEFT JOIN apps a ON a.id = r.app_id
         WHERE r.ts >= ? AND r.ip IN ({})
         GROUP BY r.ip, r.app_id ORDER BY COUNT(*) DESC, COALESCE(a.name, r.app_id)",
        in_clause(ips.len())
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(
        std::iter::once(&since as &dyn rusqlite::ToSql).chain(ips.iter().map(|ip| ip as &dyn rusqlite::ToSql)),
    ))?;
    let mut out: HashMap<String, Vec<VisitorApp>> = HashMap::new();
    while let Some(row) = rows.next()? {
        out.entry(row.get(0)?).or_default().push(VisitorApp {
            id: row.get(1)?,
            name: row.get(2)?,
            hits: row.get(3)?,
        });
    }
    Ok(out)
}

fn visitor_countries(conn: &Connection, since: i64, ips: &[&str]) -> rusqlite::Result<HashMap<String, String>> {
    let sql = format!(
        "SELECT ip, country FROM request_logs
         WHERE ts >= ? AND ip IN ({}) AND country IS NOT NULL
         GROUP BY ip, country ORDER BY COUNT(*) DESC, country",
        in_clause(ips.len())
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(
        std::iter::once(&since as &dyn rusqlite::ToSql).chain(ips.iter().map(|ip| ip as &dyn rusqlite::ToSql)),
    ))?;
    let mut out: HashMap<String, String> = HashMap::new();
    while let Some(row) = rows.next()? {
        out.entry(row.get(0)?).or_insert(row.get(1)?);
    }
    Ok(out)
}

fn visitor_agents(conn: &Connection, since: i64, ips: &[&str]) -> rusqlite::Result<HashMap<String, String>> {
    let sql = format!(
        "SELECT ip, user_agent FROM (
           SELECT ip, user_agent, ROW_NUMBER() OVER (PARTITION BY ip ORDER BY ts DESC, id DESC) AS rn
           FROM request_logs
           WHERE ts >= ? AND ip IN ({}) AND user_agent IS NOT NULL AND TRIM(user_agent) <> ''
         ) WHERE rn = 1",
        in_clause(ips.len())
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(
        std::iter::once(&since as &dyn rusqlite::ToSql).chain(ips.iter().map(|ip| ip as &dyn rusqlite::ToSql)),
    ))?;
    let mut out: HashMap<String, String> = HashMap::new();
    while let Some(row) = rows.next()? {
        out.insert(row.get(0)?, row.get(1)?);
    }
    Ok(out)
}

struct VisitorRow {
    ip: String,
    hits: i64,
    bots: i64,
    is_bot: bool,
    app_count: i64,
    first_seen: i64,
    last_seen: i64,
}

async fn devices(
    State(backend): State<AuthBackend>,
    Query(params): Query<DevicesParams>,
) -> Result<Json<DevicesReport>, ApiError> {
    let query = parse_devices_query(
        params.days.as_deref(),
        params.app_id.as_deref(),
        OffsetDateTime::now_utc().unix_timestamp(),
    )?;
    let report = backend.db.with(|conn| devices_report(conn, &query))?;
    Ok(Json(report))
}

fn parse_devices_query(
    days: Option<&str>,
    app_id: Option<&str>,
    now: i64,
) -> Result<DevicesQuery, ApiError> {
    let days = parse_days(days)?;
    Ok(DevicesQuery {
        days,
        since: now - days * DAY_SECS,
        app_id: present(app_id).map(str::to_string),
    })
}

fn devices_report(conn: &Connection, query: &DevicesQuery) -> rusqlite::Result<DevicesReport> {
    let (requests, humans, bots) = totals(conn, query.since, query.app_id.as_deref())?;
    let devices = device_buckets(conn, query.since, query.app_id.as_deref())?;
    let browsers = browser_buckets(conn, query.since, query.app_id.as_deref())?;
    let os = os_buckets(conn, query.since, query.app_id.as_deref())?;
    let share = |count: i64| round_share(count, requests);
    Ok(DevicesReport {
        days: query.days,
        requests,
        humans,
        bots,
        devices: devices
            .into_iter()
            .map(|(device, count, bots)| DeviceBucket {
                device,
                requests: count,
                share: share(count),
                bots,
            })
            .collect(),
        browsers: browsers
            .into_iter()
            .map(|(browser, count)| BrowserBucket {
                browser,
                requests: count,
                share: share(count),
            })
            .collect(),
        os: os
            .into_iter()
            .map(|(name, count)| OsBucket {
                os: name,
                requests: count,
                share: share(count),
            })
            .collect(),
    })
}

fn round_share(value: i64, total: i64) -> f64 {
    if total <= 0 {
        return 0.0;
    }
    (SHARE_PRECISION * value as f64 / total as f64).round() / SHARE_PRECISION
}

fn totals(conn: &Connection, since: i64, app_id: Option<&str>) -> rusqlite::Result<(i64, i64, i64)> {
    let mut conditions = vec!["ts >= ?".to_string()];
    let mut values = vec![since.to_string()];
    if let Some(app_id) = app_id {
        conditions.push("app_id = ?".to_string());
        values.push(app_id.to_string());
    }
    conn.query_row(
        &format!(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN is_bot = 0 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(is_bot), 0)
             FROM request_logs WHERE {}",
            conditions.join(" AND ")
        ),
        params_from_iter(values.iter()),
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

fn device_buckets(
    conn: &Connection,
    since: i64,
    app_id: Option<&str>,
) -> rusqlite::Result<Vec<(String, i64, i64)>> {
    let mut conditions = vec!["ts >= ?".to_string(), "device IS NOT NULL".to_string()];
    let mut values = vec![since.to_string()];
    if let Some(app_id) = app_id {
        conditions.push("app_id = ?".to_string());
        values.push(app_id.to_string());
    }
    conn.prepare(&format!(
        "SELECT device, COUNT(*), COALESCE(SUM(is_bot), 0) FROM request_logs
         WHERE {} GROUP BY device ORDER BY COUNT(*) DESC, device",
        conditions.join(" AND ")
    ))?
    .query_map(params_from_iter(values.iter()), |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?
    .collect()
}

fn browser_buckets(
    conn: &Connection,
    since: i64,
    app_id: Option<&str>,
) -> rusqlite::Result<Vec<(String, i64)>> {
    dimension_buckets(conn, "browser", since, app_id)
}

fn os_buckets(
    conn: &Connection,
    since: i64,
    app_id: Option<&str>,
) -> rusqlite::Result<Vec<(String, i64)>> {
    dimension_buckets(conn, "os", since, app_id)
}

fn dimension_buckets(
    conn: &Connection,
    column: &str,
    since: i64,
    app_id: Option<&str>,
) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut conditions = vec![
        "ts >= ?".to_string(),
        format!("{column} IS NOT NULL"),
    ];
    let mut values = vec![since.to_string()];
    if let Some(app_id) = app_id {
        conditions.push("app_id = ?".to_string());
        values.push(app_id.to_string());
    }
    conn.prepare(&format!(
        "SELECT {column}, COUNT(*) FROM request_logs
         WHERE {} GROUP BY {column} ORDER BY COUNT(*) DESC, {column}",
        conditions.join(" AND ")
    ))?
    .query_map(params_from_iter(values.iter()), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?
    .collect()
}

async fn attempts(
    State(backend): State<AuthBackend>,
    Query(params): Query<AttemptsParams>,
) -> Result<Json<AttemptsPage>, ApiError> {
    let query = parse_attempts_query(
        params.days.as_deref(),
        params.page.as_deref(),
        params.app_id.as_deref(),
        params.only_failed.as_deref(),
        OffsetDateTime::now_utc().unix_timestamp(),
    )?;
    let page = backend.db.with(|conn| attempts_page(conn, &query))?;
    Ok(Json(page))
}

fn parse_attempts_query(
    days: Option<&str>,
    page: Option<&str>,
    app_id: Option<&str>,
    only_failed: Option<&str>,
    now: i64,
) -> Result<AttemptsQuery, ApiError> {
    let days = parse_days(days)?;
    let page = present(page)
        .map(|raw| {
            raw.parse::<i64>().map_err(|_| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "invalid 'page': expected an integer".into(),
                )
            })
        })
        .transpose()?
        .filter(|value| *value >= 1)
        .unwrap_or(1);
    let only_failed = match present(only_failed) {
        None => true,
        Some("true") | Some("1") => true,
        Some("false") | Some("0") => false,
        Some(_) => {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "invalid 'only_failed': expected true or false".into(),
            ))
        }
    };
    Ok(AttemptsQuery {
        since: now - days * DAY_SECS,
        page,
        app_id: present(app_id).map(str::to_string),
        only_failed,
    })
}

fn attempts_page(conn: &Connection, query: &AttemptsQuery) -> rusqlite::Result<AttemptsPage> {
    let mut base = vec!["r.is_login = 1".to_string(), "r.ts >= ?".to_string()];
    let mut values = vec![query.since.to_string()];
    if let Some(app_id) = &query.app_id {
        base.push("r.app_id = ?".to_string());
        values.push(app_id.clone());
    }
    let base_clause = base.join(" AND ");

    let mut entry_conditions = base.clone();
    if query.only_failed {
        entry_conditions.push("r.status >= 400".to_string());
    }
    let entry_clause = entry_conditions.join(" AND ");

    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM request_logs r WHERE {entry_clause}"),
        params_from_iter(values.iter()),
        |row| row.get(0),
    )?;

    let summary = conn.query_row(
        &format!(
            "SELECT
               COALESCE(SUM(CASE WHEN r.status >= 400 THEN 1 ELSE 0 END), 0),
               COALESCE(SUM(CASE WHEN r.status < 400 THEN 1 ELSE 0 END), 0),
               COUNT(DISTINCT r.ip),
               COALESCE(SUM(r.is_bot), 0)
             FROM request_logs r WHERE {base_clause}"
        ),
        params_from_iter(values.iter()),
        |row| {
            Ok(AttemptsSummary {
                failed: row.get(0)?,
                success: row.get(1)?,
                unique_ips: row.get(2)?,
                bot_attempts: row.get(3)?,
            })
        },
    )?;

    let offset = (query.page - 1).saturating_mul(ATTEMPT_PAGE_SIZE);
    let entries: Vec<AttemptEntry> = conn
        .prepare(&format!(
            "SELECT r.ts, r.app_id, COALESCE(a.name, r.app_id), r.path, r.status, r.ip,
                    r.country, r.user_agent, r.browser, r.os, r.device, COALESCE(r.is_bot, 0)
             FROM request_logs r LEFT JOIN apps a ON a.id = r.app_id
             WHERE {entry_clause} ORDER BY r.ts DESC, r.id DESC
             LIMIT {ATTEMPT_PAGE_SIZE} OFFSET {offset}"
        ))?
        .query_map(params_from_iter(values.iter()), |row| {
            Ok(AttemptEntry {
                ts: row.get(0)?,
                app_id: row.get(1)?,
                app_name: row.get(2)?,
                path: row.get(3)?,
                status: row.get(4)?,
                ip: row.get(5)?,
                country: row.get(6)?,
                user_agent: row.get(7)?,
                browser: row.get(8)?,
                os: row.get(9)?,
                device: row.get(10)?,
                is_bot: row.get::<_, i64>(11)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    Ok(AttemptsPage {
        total,
        page: query.page,
        page_size: ATTEMPT_PAGE_SIZE,
        summary,
        entries,
    })
}

async fn query(
    State(backend): State<AuthBackend>,
    Json(request): Json<QueryRequest>,
) -> Result<Json<QueryResult>, ApiError> {
    let db_path = backend.db.path().to_string();
    let sql = request.sql;
    let result = spawn_blocking(move || run_query(&db_path, &sql))
        .await
        .map_err(|err| ApiError(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    Ok(Json(result?))
}

fn run_query(db_path: &str, sql: &str) -> Result<QueryResult, QueryError> {
    if sql.trim().is_empty() {
        return Err(QueryError::Bad("empty query".into()));
    }
    if sql.len() > MAX_QUERY_BYTES {
        return Err(QueryError::Bad(format!(
            "query exceeds {MAX_QUERY_BYTES} bytes"
        )));
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| QueryError::Internal(err.to_string()))?;
    conn.pragma_update(None, "query_only", true)
        .map_err(|err| QueryError::Internal(err.to_string()))?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| QueryError::Bad(err.to_string()))?;
    let columns: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(str::to_string)
        .collect();

    if columns.is_empty() {
        stmt.execute([])
            .map_err(|err| QueryError::Bad(err.to_string()))?;
        return Ok(QueryResult {
            columns,
            rows: Vec::new(),
            row_count: 0,
            truncated: false,
        });
    }

    let mut rows = stmt
        .query([])
        .map_err(|err| QueryError::Bad(err.to_string()))?;
    let mut collected = Vec::new();
    let mut approx_bytes = 0usize;
    let mut truncated = false;
    while let Some(row) = rows
        .next()
        .map_err(|err| QueryError::Bad(err.to_string()))?
    {
        if collected.len() >= MAX_RESULT_ROWS || approx_bytes >= MAX_RESULT_BYTES {
            truncated = true;
            break;
        }
        let mut values = Vec::with_capacity(columns.len());
        for (index, _) in columns.iter().enumerate() {
            let value = match row
                .get_ref(index as usize)
                .map_err(|err| QueryError::Bad(err.to_string()))?
            {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => Value::from(number),
                ValueRef::Real(number) => Value::from(number),
                ValueRef::Text(text) => {
                    approx_bytes = approx_bytes.saturating_add(text.len());
                    Value::from(String::from_utf8_lossy(text).into_owned())
                }
                // Blobs serialised byte-per-number amplify a request ~3x; describe them instead.
                ValueRef::Blob(bytes) => {
                    if bytes.len() > BLOB_PLACEHOLDER_LIMIT {
                        approx_bytes = approx_bytes.saturating_add(bytes.len());
                        Value::from(format!("<blob {} bytes>", bytes.len()))
                    } else {
                        approx_bytes = approx_bytes.saturating_add(bytes.len());
                        bytes
                            .iter()
                            .map(|&byte| Value::from(byte))
                            .collect::<Vec<_>>()
                            .into()
                    }
                }
            };
            values.push(value);
        }
        collected.push(values);
    }
    let row_count = collected.len() as i64;
    Ok(QueryResult {
        columns,
        rows: collected,
        row_count,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn test_db() -> Db {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db
    }

    fn temp_db(tag: &str) -> (Db, String) {
        let path = std::env::temp_dir()
            .join(format!(
                "vigilix-api-test-{}-{}-{tag}.db",
                std::process::id(),
                OffsetDateTime::now_utc().nanosecond()
            ))
            .to_string_lossy()
            .into_owned();
        let db = Db::open(&path).unwrap();
        db.migrate().unwrap();
        (db, path)
    }

    fn insert_app(db: &Db, id: &str, enabled: i64) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at) VALUES (?1, ?2, ?3, ?4, 0)",
                params![
                    id,
                    format!("App {id}"),
                    format!("https://{id}.example.com"),
                    enabled
                ],
            )
            .unwrap();
        });
    }

    fn insert_app_kind(db: &Db, id: &str, kind: &str) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, kind, enabled, created_at) VALUES (?1, ?2, ?3, ?4, 1, 0)",
                params![id, format!("App {id}"), format!("https://{id}.example.com"), kind],
            )
            .unwrap();
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_rich_log(
        db: &Db,
        app_id: &str,
        ts: i64,
        path: &str,
        status: i64,
        ip: &str,
        device: Option<&str>,
        browser: Option<&str>,
        os: Option<&str>,
        is_bot: i64,
        is_login: i64,
    ) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs
                   (app_id, ts, method, path, status, ip, user_agent, device, browser, os, is_bot, is_login)
                 VALUES (?1, ?2, 'POST', ?3, ?4, ?5, 'ua', ?6, ?7, ?8, ?9, ?10)",
                params![app_id, ts, path, status, ip, device, browser, os, is_bot, is_login],
            )
            .unwrap();
        });
    }

    fn insert_probe(db: &Db, app_id: &str, ts: i64, status: Option<i64>, ms: Option<i64>, ok: i64) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO probe_results (app_id, ts, status_code, response_ms, ok) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![app_id, ts, status, ms, ok],
            )
            .unwrap();
        });
    }

    fn insert_telemetry(db: &Db, app_id: &str, date: &str, visitors: i64) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO telemetry_daily (app_id, date, requests, errors, unique_visitors, avg_response_ms)
                 VALUES (?1, ?2, 10, 0, ?3, 100)",
                params![app_id, date, visitors],
            )
            .unwrap();
        });
    }

    fn insert_log(db: &Db, ts: i64, method: &str, path: &str, status: i64, ip: &str, ua: &str) {
        insert_log_with_response(db, ts, method, path, status, ip, ua, None);
    }

    fn insert_visitor_log(db: &Db, app_id: &str, ts: i64, ip: &str, ua: Option<&str>, country: Option<&str>) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, method, path, status, ip, user_agent, response_ms, country)
                 VALUES (?1, ?2, 'GET', '/', 200, ?3, ?4, NULL, ?5)",
                params![app_id, ts, ip, ua, country],
            )
            .unwrap();
        });
    }

    fn insert_log_with_response(
        db: &Db,
        ts: i64,
        method: &str,
        path: &str,
        status: i64,
        ip: &str,
        ua: &str,
        response_ms: Option<i64>,
    ) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, method, path, status, ip, user_agent, response_ms)
                 VALUES ('a', ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![ts, method, path, status, ip, ua, response_ms],
            )
            .unwrap();
        });
    }

    #[test]
    fn overview_computes_status_uptime_and_visitors() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        let now = 1_700_000_000i64;
        let today = OffsetDateTime::from_unix_timestamp(now).unwrap().date();
        let date_offset = |days: i64| (today - Duration::days(days)).to_string();

        insert_probe(&db, "a", now - 3_600, Some(200), Some(120), 1);
        insert_probe(&db, "a", now - 7_200, Some(500), Some(300), 0);
        insert_probe(&db, "a", now - 86_200, Some(200), Some(100), 1);
        insert_probe(&db, "a", now - 100_000, Some(200), Some(90), 1);
        insert_probe(&db, "a", now - 500_000, Some(500), Some(400), 0);

        insert_telemetry(&db, "a", &date_offset(9), 99);
        insert_telemetry(&db, "a", &date_offset(2), 11);
        insert_telemetry(&db, "a", &date_offset(0), 7);

        let apps = db.with(|conn| overview_apps(conn, now, today)).unwrap();
        assert_eq!(apps.len(), 2);
        let (a, b) = (&apps[0], &apps[1]);
        assert_eq!(a.id, "a");
        assert!(matches!(a.status, Status::Up));
        assert_eq!(a.response_ms, Some(120));
        assert!((a.uptime_24h.unwrap() - 200.0 / 3.0).abs() < 1e-9);
        assert!((a.uptime_7d.unwrap() - 60.0).abs() < 1e-9);
        let err = a.last_error.as_ref().unwrap();
        assert_eq!(err.ts, now - 7_200);
        assert_eq!(err.message, "HTTP 500");
        assert_eq!(a.visitors_7d, vec![0, 0, 0, 0, 11, 0, 7]);

        assert!(matches!(b.status, Status::Unknown));
        assert_eq!(b.response_ms, None);
        assert_eq!(b.uptime_24h, None);
        assert_eq!(b.uptime_7d, None);
        assert!(b.last_error.is_none());
        assert_eq!(b.visitors_7d, vec![0; 7]);
    }

    #[test]
    fn toggle_flips_enabled_and_reports_missing() {
        let db = test_db();
        insert_app(&db, "a", 1);
        // enabled starts at 1, so the first flip returns 0 (now disabled)
        assert_eq!(db.with(|conn| toggle_app(conn, "a")).unwrap(), Some(0));
        assert_eq!(db.with(|conn| toggle_app(conn, "a")).unwrap(), Some(1));
        assert_eq!(db.with(|conn| toggle_app(conn, "zz")).unwrap(), None);
    }

    #[test]
    fn logs_paginate_in_stable_order() {
        let db = test_db();
        insert_app(&db, "a", 1);
        for index in 0..55 {
            insert_log(
                &db,
                1_700_000_000 + index,
                "GET",
                &format!("/p{index}"),
                200,
                "1.2.3.4",
                "ua",
            );
        }

        let query = parse_log_query(None, None, None, Some("2")).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &query)).unwrap();
        assert_eq!(page.total, 55);
        assert_eq!(page.page, 2);
        assert_eq!(page.page_size, 50);
        // page 2 holds the 5 oldest rows (ts DESC, id DESC)
        assert_eq!(page.entries.len(), 5);
        assert_eq!(page.entries[0].path.as_deref(), Some("/p4"));

        let query = parse_log_query(None, None, None, Some("3")).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &query)).unwrap();
        assert_eq!(page.total, 55);
        assert!(page.entries.is_empty());
    }

    #[test]
    fn logs_apply_filters() {
        let db = test_db();
        insert_app(&db, "a", 1);
        let ts = 1_700_000_123i64;
        let midnight = ts - ts % DAY_SECS;
        let day = OffsetDateTime::from_unix_timestamp(ts)
            .unwrap()
            .date()
            .to_string();
        insert_log(&db, ts, "GET", "/api/users", 200, "10.0.0.1", "Mozilla");
        insert_log(&db, ts + 100, "POST", "/api/users", 500, "10.0.0.2", "curl");
        insert_log(
            &db,
            midnight - 100,
            "GET",
            "/health",
            200,
            "10.0.0.3",
            "Mozilla",
        );

        let by_status = parse_log_query(None, Some("500"), None, None).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &by_status)).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].status, Some(500));

        let by_q = parse_log_query(None, None, Some("users"), None).unwrap();
        assert_eq!(
            db.with(|conn| logs_page(conn, "a", &by_q)).unwrap().total,
            2
        );
        let by_q_ci = parse_log_query(None, None, Some("USERS"), None).unwrap();
        assert_eq!(
            db.with(|conn| logs_page(conn, "a", &by_q_ci))
                .unwrap()
                .total,
            2
        );

        let by_from = parse_log_query(Some(&day), None, None, None).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &by_from)).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.entries[0].ts, ts + 100);

        let by_from_ts = parse_log_query(Some(&ts.to_string()), None, None, None).unwrap();
        assert_eq!(
            db.with(|conn| logs_page(conn, "a", &by_from_ts))
                .unwrap()
                .total,
            2
        );

        let unknown_app = db.with(|conn| logs_page(conn, "zz", &by_from)).unwrap();
        assert_eq!(unknown_app.total, 0);

        let error = parse_log_query(Some("nope"), None, None, None).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        let error = parse_log_query(None, Some("abc"), None, None).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn logs_return_response_ms_and_keep_nulls() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_log_with_response(
            &db,
            1_700_000_100,
            "GET",
            "/fast",
            200,
            "1.2.3.4",
            "ua",
            Some(42),
        );
        insert_log_with_response(
            &db,
            1_700_000_200,
            "GET",
            "/unknown",
            200,
            "1.2.3.4",
            "ua",
            None,
        );

        let query = parse_log_query(None, None, None, None).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &query)).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.entries[0].path.as_deref(), Some("/unknown"));
        assert_eq!(page.entries[0].response_ms, None);
        assert_eq!(page.entries[1].path.as_deref(), Some("/fast"));
        assert_eq!(page.entries[1].response_ms, Some(42));

        let json = serde_json::to_value(&page.entries[1]).unwrap();
        assert_eq!(json.get("response_ms"), Some(&Value::from(42)));
        let json = serde_json::to_value(&page.entries[0]).unwrap();
        assert_eq!(json.get("response_ms"), Some(&Value::Null));
    }

    #[test]
    fn run_query_rejects_oversized_sql() {
        let (db, path) = temp_db("toolong");
        insert_app(&db, "a", 1);
        let sql = format!("SELECT 1 -- {}", "x".repeat(MAX_QUERY_BYTES));
        assert!(sql.len() > MAX_QUERY_BYTES);
        match run_query(&path, &sql) {
            Err(QueryError::Bad(message)) => assert!(message.contains("exceeds")),
            other => panic!("unexpected result: {other:?}"),
        }
        let exact = format!(
            "SELECT 1 -- {}",
            "x".repeat(MAX_QUERY_BYTES - "SELECT 1 -- ".len())
        );
        assert_eq!(exact.len(), MAX_QUERY_BYTES);
        assert!(run_query(&path, &exact).is_ok());
    }

    #[test]
    fn run_query_returns_columns_rows_and_count() {
        let (db, path) = temp_db("select");
        insert_app(&db, "a", 1);
        let result = run_query(&path, "SELECT name, url FROM apps WHERE id = 'a'").unwrap();
        assert_eq!(result.columns, vec!["name", "url"]);
        assert_eq!(result.row_count, 1);
        assert_eq!(
            result.rows,
            vec![vec![
                Value::from("App a"),
                Value::from("https://a.example.com")
            ]]
        );
    }

    #[test]
    fn run_query_truncates_oversized_results() {
        let (_db, path) = temp_db("truncate");
        let sql = format!(
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < {}) SELECT x FROM c",
            MAX_RESULT_ROWS + 100
        );
        let result = run_query(&path, &sql).unwrap();
        assert!(result.truncated, "expected truncation flag");
        assert_eq!(result.rows.len(), MAX_RESULT_ROWS);
        assert_eq!(result.row_count, MAX_RESULT_ROWS as i64);
    }

    #[test]
    fn run_query_describes_large_blobs_instead_of_expanding_them() {
        let (_db, path) = temp_db("blob");
        let result = run_query(&path, "SELECT zeroblob(1000000) AS b").unwrap();
        assert!(!result.truncated);
        assert_eq!(result.rows, vec![vec![Value::from("<blob 1000000 bytes>")]]);
    }

    #[test]
    fn run_query_keeps_small_blobs_as_bytes() {
        let (_db, path) = temp_db("smallblob");
        let result = run_query(&path, "SELECT zeroblob(3) AS b").unwrap();
        assert_eq!(
            result.rows,
            vec![vec![Value::from(vec![0, 0, 0])]]
        );
    }

    #[test]
    fn run_query_does_not_flag_normal_result_as_truncated() {
        let (db, path) = temp_db("notrunc");
        insert_app(&db, "a", 1);
        let result = run_query(&path, "SELECT name FROM apps").unwrap();
        assert!(!result.truncated);
    }

    #[test]
    fn run_query_rejects_writes_on_readonly_connection() {
        let (db, path) = temp_db("readonly");
        insert_app(&db, "a", 1);
        let err = run_query(
            &path,
            "INSERT INTO apps (id, name, url, enabled, created_at) VALUES ('b', 'x', 'y', 1, 0)",
        )
        .unwrap_err();
        match err {
            QueryError::Bad(message) => assert!(message.to_lowercase().contains("readonly")),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn run_query_rejects_bad_sql() {
        let (db, path) = temp_db("badsql");
        insert_app(&db, "a", 1);
        assert!(matches!(
            run_query(&path, "SELECT * FROM missing_table"),
            Err(QueryError::Bad(_))
        ));
        assert!(matches!(run_query(&path, "   "), Err(QueryError::Bad(_))));
        // rusqlite's single prepare/execute runs only the first statement of the string
        let result = run_query(&path, "SELECT 1; SELECT 2").unwrap();
        assert_eq!(result.row_count, 1);
        assert_eq!(result.rows, vec![vec![Value::from(1)]]);
    }

    #[test]
    fn logs_include_country() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_visitor_log(&db, "a", NOW - 10, "1.2.3.4", Some("ua"), Some("ID"));
        insert_visitor_log(&db, "a", NOW - 20, "1.2.3.5", Some("ua"), None);

        let query = parse_log_query(None, None, None, None).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &query)).unwrap();
        assert_eq!(page.entries[0].country.as_deref(), Some("ID"));
        assert_eq!(page.entries[1].country, None);
    }

    const NOW: i64 = 1_700_000_000;

    fn visitor_fixture() -> Db {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        for (ts, ip, ua, country) in [
            (NOW - 300, "1.1.1.1", Some("old-ua"), Some("US")),
            (NOW - 200, "1.1.1.1", Some("new-ua"), Some("DE")),
            (NOW - 100, "1.1.1.1", Some("new-ua"), Some("DE")),
        ] {
            insert_visitor_log(&db, "a", ts, ip, ua, country);
        }
        for ts in [NOW - 150, NOW - 50] {
            insert_visitor_log(&db, "b", ts, "1.1.1.1", Some("new-ua"), Some("DE"));
        }
        for ts in [NOW - 400, NOW - 350] {
            insert_visitor_log(&db, "a", ts, "2.2.2.2", Some("bot"), Some("SG"));
        }
        insert_visitor_log(&db, "b", NOW - 20, "3.3.3.3", None, None);
        insert_visitor_log(&db, "a", NOW - 40 * DAY_SECS, "9.9.9.9", Some("old"), Some("US"));
        db
    }

    #[test]
    fn visitors_aggregate_hits_apps_country_and_agent() {
        let db = visitor_fixture();
        let query = parse_visitors_query(None, None, None, None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &query)).unwrap();

        assert_eq!(page.total, 3);
        assert_eq!(page.page, 1);
        assert_eq!(page.page_size, VISITORS_PAGE_SIZE);
        assert_eq!(page.entries.len(), 3);

        let top = &page.entries[0];
        assert_eq!(top.ip, "1.1.1.1");
        assert_eq!(top.hits, 5);
        assert_eq!(top.app_count, 2);
        assert_eq!(top.country.as_deref(), Some("DE"));
        assert_eq!(top.user_agent.as_deref(), Some("new-ua"));
        assert_eq!(top.first_seen, NOW - 300);
        assert_eq!(top.last_seen, NOW - 50);
        assert_eq!(
            top.apps
                .iter()
                .map(|app| (app.id.as_str(), app.name.as_str(), app.hits))
                .collect::<Vec<_>>(),
            vec![("a", "App a", 3), ("b", "App b", 2)]
        );

        assert_eq!(page.entries[1].ip, "2.2.2.2");
        assert_eq!(page.entries[1].apps.len(), 1);
        assert_eq!(page.entries[2].ip, "3.3.3.3");
        assert_eq!(page.entries[2].country, None);
        assert_eq!(page.entries[2].user_agent, None);
    }

    #[test]
    fn visitors_clamp_days_and_respect_window() {
        let db = visitor_fixture();
        assert_eq!(
            parse_visitors_query(None, None, None, None, NOW).unwrap().since,
            NOW - VISITORS_DEFAULT_DAYS * DAY_SECS
        );
        assert_eq!(
            parse_visitors_query(Some("0"), None, None, None, NOW).unwrap().since,
            NOW - VISITORS_MIN_DAYS * DAY_SECS
        );
        assert_eq!(
            parse_visitors_query(Some("500"), None, None, None, NOW).unwrap().since,
            NOW - VISITORS_MAX_DAYS * DAY_SECS
        );
        assert_eq!(
            parse_visitors_query(Some("abc"), None, None, None, NOW).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        let query = parse_visitors_query(Some("1"), None, None, None, NOW).unwrap();
        assert_eq!(db.with(|conn| visitors_page(conn, &query)).unwrap().total, 3);

        let wide = parse_visitors_query(Some("90"), None, None, None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &wide)).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.entries[3].ip, "9.9.9.9");
    }

    #[test]
    fn visitors_page_and_total_track_distinct_ips() {
        let db = test_db();
        insert_app(&db, "a", 1);
        let count = VISITORS_PAGE_SIZE + 5;
        for index in 0..count {
            insert_visitor_log(&db, "a", NOW - 10, &format!("10.0.0.{index}"), Some("ua"), Some("ID"));
        }

        let first = parse_visitors_query(None, None, None, None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &first)).unwrap();
        assert_eq!(page.total, count as usize);
        assert_eq!(page.entries.len(), VISITORS_PAGE_SIZE as usize);

        let second = parse_visitors_query(None, None, Some("2"), None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &second)).unwrap();
        assert_eq!(page.total, count as usize);
        assert_eq!(page.page, 2);
        assert_eq!(page.entries.len(), 5);
    }

    #[test]
    fn visitors_filter_by_country_and_q() {
        let db = visitor_fixture();
        let de = parse_visitors_query(None, None, None, Some("de"), NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &de)).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].ip, "1.1.1.1");

        let sg = parse_visitors_query(None, None, None, Some("SG"), NOW).unwrap();
        assert_eq!(db.with(|conn| visitors_page(conn, &sg)).unwrap().total, 1);

        let q = parse_visitors_query(None, Some("2.2.2"), None, None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &q)).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].ip, "2.2.2.2");
    }

    #[test]
    fn devices_aggregate_browsers_os_and_bot_split() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        for (ts, device, browser, os, is_bot) in [
            (NOW - 10, Some("mobile"), Some("chrome"), Some("windows"), 0),
            (NOW - 20, Some("mobile"), Some("chrome"), Some("windows"), 0),
            (NOW - 30, Some("desktop"), Some("firefox"), Some("linux"), 0),
            (NOW - 40, Some("desktop"), Some("firefox"), Some("linux"), 1),
            (NOW - 50, None, None, None, 0),
        ] {
            insert_rich_log(&db, "a", ts, "/x", 200, "1.1.1.1", device, browser, os, is_bot, 0);
        }
        insert_rich_log(
            &db, "b", NOW - 5, "/x", 200, "2.2.2.2", Some("tablet"), Some("safari"), Some("ios"), 0, 0,
        );

        let query = parse_devices_query(None, None, NOW).unwrap();
        let report = db.with(|conn| devices_report(conn, &query)).unwrap();

        assert_eq!(report.days, VISITORS_DEFAULT_DAYS);
        assert_eq!(report.requests, 6);
        assert_eq!(report.humans, 5);
        assert_eq!(report.bots, 1);

        let devices: Vec<(&str, i64, i64)> = report
            .devices
            .iter()
            .map(|bucket| (bucket.device.as_str(), bucket.requests, bucket.bots))
            .collect();
        assert_eq!(devices, vec![("desktop", 2, 1), ("mobile", 2, 0), ("tablet", 1, 0)]);
        assert!((report.devices[0].share - 0.333).abs() < 1e-9);
        assert!((report.devices[2].share - 0.167).abs() < 1e-9);

        let browsers: Vec<(&str, i64)> = report
            .browsers
            .iter()
            .map(|bucket| (bucket.browser.as_str(), bucket.requests))
            .collect();
        assert_eq!(browsers, vec![("chrome", 2), ("firefox", 2), ("safari", 1)]);

        let os: Vec<(&str, i64)> = report
            .os
            .iter()
            .map(|bucket| (bucket.os.as_str(), bucket.requests))
            .collect();
        assert_eq!(os, vec![("linux", 2), ("windows", 2), ("ios", 1)]);
        assert!((report.os[0].share - 0.333).abs() < 1e-9);
    }

    #[test]
    fn devices_narrow_by_app_and_clamp_days() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        insert_rich_log(&db, "a", NOW - 10, "/x", 200, "1.1.1.1", Some("mobile"), Some("chrome"), Some("android"), 0, 0);
        insert_rich_log(&db, "b", NOW - 20, "/x", 200, "2.2.2.2", Some("desktop"), Some("firefox"), Some("linux"), 1, 0);
        insert_rich_log(&db, "a", NOW - 40 * DAY_SECS, "/x", 200, "1.1.1.1", Some("mobile"), Some("chrome"), Some("android"), 0, 0);

        let query = parse_devices_query(Some("7"), Some("a"), NOW).unwrap();
        let report = db.with(|conn| devices_report(conn, &query)).unwrap();
        assert_eq!(report.requests, 1);
        assert_eq!(report.devices.len(), 1);
        assert_eq!(report.devices[0].device, "mobile");
        assert!((report.devices[0].share - 1.0).abs() < 1e-9);

        assert_eq!(parse_devices_query(None, None, NOW).unwrap().days, VISITORS_DEFAULT_DAYS);
        assert_eq!(parse_devices_query(Some("0"), None, NOW).unwrap().days, VISITORS_MIN_DAYS);
        assert_eq!(parse_devices_query(Some("500"), None, NOW).unwrap().days, VISITORS_MAX_DAYS);
        assert_eq!(
            parse_devices_query(Some("abc"), None, NOW).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        let empty = parse_devices_query(None, Some("missing"), NOW).unwrap();
        let report = db.with(|conn| devices_report(conn, &empty)).unwrap();
        assert_eq!(report.requests, 0);
        assert!(report.devices.is_empty());
        assert!((report.devices.iter().map(|b| b.share).sum::<f64>()).abs() < 1e-9);
    }

    #[test]
    fn attempts_filter_summary_and_paginate() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        insert_rich_log(&db, "a", NOW - 10, "/login", 401, "1.1.1.1", Some("desktop"), Some("chrome"), Some("linux"), 0, 1);
        insert_rich_log(&db, "a", NOW - 20, "/login", 200, "1.1.1.1", Some("desktop"), Some("chrome"), Some("linux"), 0, 1);
        insert_rich_log(&db, "b", NOW - 30, "/login", 403, "2.2.2.2", Some("bot"), Some("bot"), Some("bot"), 1, 1);
        insert_rich_log(&db, "a", NOW - 40, "/login", 500, "2.2.2.2", Some("desktop"), Some("firefox"), Some("linux"), 0, 1);
        insert_rich_log(&db, "a", NOW - 5, "/page", 401, "3.3.3.3", Some("desktop"), Some("chrome"), Some("linux"), 0, 0);
        insert_rich_log(&db, "a", NOW - 40 * DAY_SECS, "/login", 401, "4.4.4.4", Some("desktop"), Some("chrome"), Some("linux"), 0, 1);

        let query = parse_attempts_query(None, None, None, None, NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &query)).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.page, 1);
        assert_eq!(page.page_size, ATTEMPT_PAGE_SIZE);
        assert_eq!(page.summary.failed, 3);
        assert_eq!(page.summary.success, 1);
        assert_eq!(page.summary.unique_ips, 2);
        assert_eq!(page.summary.bot_attempts, 1);
        assert_eq!(page.entries.len(), 3);
        assert_eq!(page.entries[0].ts, NOW - 10);
        assert_eq!(page.entries[0].app_name, "App a");
        assert_eq!(page.entries[0].status, Some(401));
        assert!(!page.entries[0].is_bot);
        assert_eq!(page.entries[1].app_id, "b");
        assert_eq!(page.entries[1].app_name, "App b");
        assert!(page.entries[1].is_bot);
        assert_eq!(page.entries[2].status, Some(500));

        let all = parse_attempts_query(None, None, None, Some("false"), NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &all)).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.entries[0].ts, NOW - 10);

        let scoped = parse_attempts_query(None, None, Some("a"), None, NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &scoped)).unwrap();
        assert_eq!(page.total, 2);

        let beyond = parse_attempts_query(None, Some("99"), None, None, NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &beyond)).unwrap();
        assert_eq!(page.total, 3);
        assert!(page.entries.is_empty());

        assert_eq!(
            parse_attempts_query(None, None, None, Some("maybe"), NOW).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            parse_attempts_query(Some("x"), None, None, None, NOW).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn attempts_pagination_walks_pages() {
        let db = test_db();
        insert_app(&db, "a", 1);
        let count = ATTEMPT_PAGE_SIZE + 3;
        for index in 0..count {
            insert_rich_log(&db, "a", NOW - index, "/login", 401, "1.1.1.1", None, None, None, 0, 1);
        }
        let first = parse_attempts_query(None, None, None, None, NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &first)).unwrap();
        assert_eq!(page.total, count);
        assert_eq!(page.entries.len(), ATTEMPT_PAGE_SIZE as usize);

        let second = parse_attempts_query(None, Some("2"), None, None, NOW).unwrap();
        let page = db.with(|conn| attempts_page(conn, &second)).unwrap();
        assert_eq!(page.total, count);
        assert_eq!(page.page, 2);
        assert_eq!(page.entries.len(), 3);
    }

    #[test]
    fn logs_include_derived_client_fields() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_rich_log(&db, "a", NOW - 10, "/login", 401, "1.1.1.1", Some("mobile"), Some("chrome"), Some("android"), 1, 1);
        insert_rich_log(&db, "a", NOW - 20, "/page", 200, "1.1.1.1", None, None, None, 0, 0);

        let query = parse_log_query(None, None, None, None).unwrap();
        let page = db.with(|conn| logs_page(conn, "a", &query)).unwrap();
        let newest = &page.entries[0];
        assert!(newest.is_bot);
        assert!(newest.is_login);
        assert_eq!(newest.device.as_deref(), Some("mobile"));
        assert_eq!(newest.browser.as_deref(), Some("chrome"));
        assert_eq!(newest.os.as_deref(), Some("android"));

        let json = serde_json::to_value(newest).unwrap();
        assert_eq!(json["is_bot"], Value::from(true));
        assert_eq!(json["is_login"], Value::from(true));
        assert_eq!(json["device"], Value::from("mobile"));

        let oldest = &page.entries[1];
        assert!(!oldest.is_bot);
        assert!(!oldest.is_login);
        let json = serde_json::to_value(oldest).unwrap();
        assert_eq!(json["device"], Value::Null);
        assert_eq!(json["browser"], Value::Null);
        assert_eq!(json["os"], Value::Null);
    }

    #[test]
    fn visitors_report_bot_hits_per_ip() {
        let db = test_db();
        insert_app(&db, "a", 1);
        insert_rich_log(&db, "a", NOW - 10, "/", 200, "1.1.1.1", Some("desktop"), Some("chrome"), Some("linux"), 1, 0);
        insert_rich_log(&db, "a", NOW - 20, "/", 200, "1.1.1.1", Some("desktop"), Some("chrome"), Some("linux"), 1, 0);
        insert_rich_log(&db, "a", NOW - 30, "/", 200, "1.1.1.1", Some("desktop"), Some("chrome"), Some("linux"), 0, 0);
        insert_rich_log(&db, "a", NOW - 40, "/", 200, "2.2.2.2", Some("mobile"), Some("safari"), Some("ios"), 0, 0);

        let query = parse_visitors_query(None, None, None, None, NOW).unwrap();
        let page = db.with(|conn| visitors_page(conn, &query)).unwrap();
        let top = &page.entries[0];
        assert_eq!(top.ip, "1.1.1.1");
        assert_eq!(top.hits, 3);
        assert_eq!(top.bots, 2);
        assert!(top.is_bot);
        assert_eq!(page.entries[1].bots, 0);
        assert!(!page.entries[1].is_bot);

        let json = serde_json::to_value(top).unwrap();
        assert_eq!(json["bots"], Value::from(2));
        assert_eq!(json["is_bot"], Value::from(true));
        assert_eq!(json["hits"], Value::from(3));
    }

    #[test]
    fn overview_reports_app_kind() {
        let db = test_db();
        insert_app_kind(&db, "a", "service");
        let now = 1_700_000_000i64;
        let today = OffsetDateTime::from_unix_timestamp(now).unwrap().date();
        let apps = db.with(|conn| overview_apps(conn, now, today)).unwrap();
        assert_eq!(apps[0].kind, "service");
        let json = serde_json::to_value(&apps[0]).unwrap();
        assert_eq!(json["kind"], Value::from("service"));

        insert_app_kind(&db, "b", "self");
        let apps = db.with(|conn| overview_apps(conn, now, today)).unwrap();
        assert_eq!(apps[1].kind, "self");
    }

    #[test]
    fn latest_probe_ts_reports_newest_across_apps_and_none_when_empty() {
        let db = test_db();
        assert_eq!(db.with(latest_probe_ts).unwrap(), None);

        insert_app(&db, "a", 1);
        insert_app(&db, "b", 1);
        insert_probe(&db, "a", NOW - 500, Some(200), Some(10), 1);
        insert_probe(&db, "b", NOW - 100, Some(200), Some(10), 1);
        insert_probe(&db, "a", NOW - 300, Some(200), Some(10), 1);

        assert_eq!(db.with(latest_probe_ts).unwrap(), Some(NOW - 100));
    }

    #[test]
    fn health_payload_reports_freshness_and_status() {
        let body = HealthBody {
            status: HEALTH_OK,
            db: true,
            last_poll_age_secs: Some(42),
        };
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["status"], Value::from("ok"));
        assert_eq!(json["db"], Value::from(true));
        assert_eq!(json["last_poll_age_secs"], Value::from(42));

        let body = HealthBody {
            status: HEALTH_DEGRADED,
            db: false,
            last_poll_age_secs: None,
        };
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["status"], Value::from("degraded"));
        assert_eq!(json["db"], Value::from(false));
        assert_eq!(json["last_poll_age_secs"], Value::Null);
    }

    #[tokio::test]
    async fn unknown_api_route_is_json_404_not_the_spa() {
        let response = not_found().await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
    }
}
