use std::sync::OnceLock;

use rusqlite::params;
use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::{format_description, OffsetDateTime};

use crate::db::Db;

use super::coolify::CoolifyClient;

const LOG_LINES_PER_APP: u32 = 1000;
pub const NANOS_PER_MILLI: i64 = 1_000_000;

#[derive(Debug, Default, PartialEq)]
pub struct LogIngestSummary {
    pub ingested: u64,
    pub skipped: u64,
}

#[derive(Debug)]
pub enum IngestError {
    Http(reqwest::Error),
    Db(rusqlite::Error),
}

impl std::fmt::Display for IngestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IngestError::Http(err) => write!(f, "coolify logs request failed: {err}"),
            IngestError::Db(err) => write!(f, "log ingest db error: {err}"),
        }
    }
}

impl std::error::Error for IngestError {}

impl From<reqwest::Error> for IngestError {
    fn from(err: reqwest::Error) -> Self {
        IngestError::Http(err)
    }
}

impl From<rusqlite::Error> for IngestError {
    fn from(err: rusqlite::Error) -> Self {
        IngestError::Db(err)
    }
}

#[derive(Debug, PartialEq)]
pub struct AccessLine {
    pub ts: i64,
    pub method: Option<String>,
    pub path: Option<String>,
    pub status: Option<i64>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub response_ms: Option<i64>,
    pub country: Option<String>,
}

pub async fn ingest_app_logs(
    client: &CoolifyClient,
    db: &Db,
    app_id: &str,
) -> Result<LogIngestSummary, IngestError> {
    let watermark: i64 = db.with(|conn| {
        conn.query_row(
            "SELECT COALESCE(MAX(ts), 0) FROM request_logs WHERE app_id = ?1",
            [app_id],
            |row| row.get(0),
        )
    })?;
    let raw = client.application_logs(app_id, LOG_LINES_PER_APP).await?;

    let total = raw.lines().count() as u64;
    let mut parsed: Vec<AccessLine> = raw
        .lines()
        .filter_map(parse_line)
        .filter(|line| line.ts > watermark)
        .collect();
    parsed.sort_by_key(|line| line.ts);

    db.with(|conn| {
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO request_logs (app_id, ts, method, path, status, ip, user_agent, response_ms, country)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for line in &parsed {
                stmt.execute(params![
                    app_id,
                    line.ts,
                    line.method,
                    line.path,
                    line.status,
                    line.ip,
                    line.user_agent,
                    line.response_ms,
                    line.country
                ])?;
            }
        }
        tx.commit()?;
        Ok::<LogIngestSummary, rusqlite::Error>(LogIngestSummary {
            ingested: parsed.len() as u64,
            skipped: total - parsed.len() as u64,
        })
    })
    .map_err(IngestError::from)
}

pub fn parse_line(line: &str) -> Option<AccessLine> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    match strip_docker_timestamp(line) {
        Some((ts, rest)) => {
            let rest = rest.trim_start();
            if rest.starts_with('{') {
                parse_json(rest, ts)
            } else {
                parse_text(rest, Some(ts))
            }
        }
        None => parse_text(line, None),
    }
}

fn strip_docker_timestamp(line: &str) -> Option<(i64, &str)> {
    let (token, rest) = line.split_once(' ')?;
    let ts = OffsetDateTime::parse(token, &Rfc3339).ok()?.unix_timestamp();
    Some((ts, rest))
}

pub fn parse_traefik_text(line: &str) -> Option<super::accesslog::ParsedEntry> {
    let mut fields = line.split_whitespace();
    let ip = fields.next()?.to_owned();
    if ip == "-" || !ip.contains('.') && !ip.contains(':') {
        return None;
    }
    let rest = fields.collect::<Vec<_>>();
    if rest.len() < 3 {
        return None;
    }
    let timestamped = rest.iter().find(|field| apache_timestamp(field).is_some());
    let ts = match timestamped.and_then(|field| apache_timestamp(field)) {
        Some(ts) => ts,
        None => return None,
    };
    let request_index = rest
        .iter()
        .position(|field| field.starts_with("GET") || field.starts_with("POST") || field.starts_with("PUT") || field.starts_with("DELETE") || field.starts_with("HEAD") || field.starts_with("OPTIONS") || field.starts_with("PATCH"));
    let mut method = None;
    let mut path = None;
    let mut status = None;
    if let Some(index) = request_index {
        let mut parts = rest[index].split_whitespace();
        method = parts.next().map(str::to_owned);
        path = parts.next().map(str::to_owned);
        status = rest.get(index + 1).and_then(|value| value.parse::<i64>().ok());
    }
    if method.is_none() && path.is_none() {
        return None;
    }
    Some(super::accesslog::ParsedEntry {
        host: None,
        domain: None,
        line: AccessLine {
            ts,
            method,
            path,
            status,
            ip: Some(ip),
            user_agent: None,
            response_ms: None,
            country: None,
        },
    })
}

fn apache_date_format() -> &'static [format_description::FormatItem<'static>] {
    static FORMAT: OnceLock<Vec<format_description::FormatItem<'static>>> = OnceLock::new();
    FORMAT.get_or_init(|| {
        format_description::parse_borrowed::<2>(
            "[day]/[month repr:short]/[year]:[hour]:[minute]:[second] [offset_hour sign:mandatory][offset_minute]",
        )
        .expect("static apache date format")
    })
}

fn apache_timestamp(raw: &str) -> Option<i64> {
    OffsetDateTime::parse(raw, apache_date_format())
        .ok()
        .map(|ts| ts.unix_timestamp())
}

fn parse_text(rest: &str, docker_ts: Option<i64>) -> Option<AccessLine> {
    let open = rest.find('[')?;
    let close = rest[open..].find(']')? + open;
    let ts = match docker_ts {
        Some(ts) => ts,
        None => apache_timestamp(&rest[open + 1..close])?,
    };
    let ip = rest[..open]
        .trim()
        .split_whitespace()
        .next()
        .filter(|ip| *ip != "-")
        .map(str::to_owned);
    let tokens = scan_tokens(&rest[close + 1..]);
    let request = tokens.first()?;
    if !request.starts_with('"') {
        return None;
    }
    let mut fields = request.trim_matches('"').split_whitespace();
    let method = fields.next().map(str::to_owned)?;
    let path = fields.next().map(str::to_owned);
    let status = tokens
        .get(1)
        .and_then(|token| token.parse::<i64>().ok())
        .filter(|status| (100..600).contains(status));
    let user_agent = tokens
        .get(4)
        .map(|token| token.trim_matches('"').to_owned())
        .filter(|ua| !ua.is_empty());
    Some(AccessLine {
        ts,
        method: Some(method),
        path,
        status,
        ip,
        user_agent,
        response_ms: None,
        country: None,
    })
}

fn scan_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = input.trim_start();
    while !rest.is_empty() {
        let (token, remainder) = next_token(rest);
        tokens.push(token.to_string());
        rest = remainder.trim_start();
    }
    tokens
}

fn next_token(input: &str) -> (&str, &str) {
    if let Some(after_quote) = input.strip_prefix('"') {
        match after_quote.find('"') {
            Some(end) => (&input[..end + 2], &after_quote[end + 1..]),
            None => (input, ""),
        }
    } else {
        match input.find(' ') {
            Some(space) => (&input[..space], &input[space + 1..]),
            None => (input, ""),
        }
    }
}

fn parse_json(line: &str, ts: i64) -> Option<AccessLine> {
    let value: Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    let method = pick_text(object, &["RequestMethod", "method", "Method"]);
    let path = pick_text(object, &["RequestPath", "path", "Path", "request_uri", "url"]);
    let status = pick(object, &["DownstreamStatus", "status", "Status"])
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()));
    let ip = pick_text(object, &["ClientAddr", "client_ip", "ip", "remote_addr"]).map(strip_port);
    let user_agent = pick_text(object, &[
        "request_User-Agent",
        "User-Agent",
        "user_agent",
        "http_user_agent",
    ]);
    let response_ms = pick(object, &["Duration", "duration"])
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()))
        .map(|nanos| nanos / NANOS_PER_MILLI);
    let has_request = method.is_some() || path.is_some() || status.is_some();
    has_request.then_some(AccessLine {
        ts,
        method,
        path,
        status,
        ip,
        user_agent,
        response_ms,
        country: None,
    })
}

fn pick<'a>(object: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| object.get(*key))
}

fn pick_text(object: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    pick(object, keys)
        .and_then(|value| value.as_str())
        .map(str::to_owned)
}

fn strip_port(addr: String) -> String {
    if addr.starts_with('[') {
        if let Some(end) = addr.find(']') {
            return addr[1..end].to_string();
        }
    }
    match addr.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            host.to_string()
        }
        _ => addr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ts: i64, method: &str, path: &str, status: i64, ip: &str, ua: &str) -> AccessLine {
        AccessLine {
            ts,
            method: Some(method.into()),
            path: Some(path.into()),
            status: Some(status),
            ip: Some(ip.into()),
            user_agent: Some(ua.into()),
            response_ms: None,
            country: None,
        }
    }

    #[test]
    fn parses_combined_with_docker_prefix() {
        let input = "2026-12-06T09:15:42.123456789Z 203.0.113.7 - alice [06/Dec/2026:09:15:42 +0000] \
                      \"GET /page?a=1 HTTP/1.1\" 200 1234 \"https://ref.com\" \"Mozilla/5.0\"";
        assert_eq!(
            parse_line(input),
            Some(line(
                1_796_548_542,
                "GET",
                "/page?a=1",
                200,
                "203.0.113.7",
                "Mozilla/5.0"
            ))
        );
    }

    #[test]
    fn parses_combined_without_docker_prefix() {
        let input = "203.0.113.7 - - [06/Dec/2026:10:15:42 +0100] \"POST /api/login HTTP/2.0\" 404 89";
        assert_eq!(
            parse_line(input),
            Some(AccessLine {
                ts: 1_796_548_542,
                method: Some("POST".into()),
                path: Some("/api/login".into()),
                status: Some(404),
                ip: Some("203.0.113.7".into()),
                user_agent: None,
                response_ms: None,
                country: None,
            })
        );
    }

    #[test]
    fn parses_json_access_log() {
        let input = "2026-12-06T09:15:42.123456789Z {\"ClientAddr\":\"203.0.113.7:50123\",\
                     \"DownstreamStatus\":200,\"RequestMethod\":\"GET\",\"RequestPath\":\"/x/y\",\
                     \"request_User-Agent\":\"curl/8.0\"}";
        assert_eq!(
            parse_line(input),
            Some(line(
                1_796_548_542,
                "GET",
                "/x/y",
                200,
                "203.0.113.7",
                "curl/8.0"
            ))
        );
    }

    #[test]
    fn parses_json_duration_as_milliseconds() {
        let input = "2026-12-06T09:15:42.123456789Z {\"ClientAddr\":\"203.0.113.7:50123\",\
                     \"DownstreamStatus\":200,\"RequestMethod\":\"GET\",\"RequestPath\":\"/x/y\",\
                     \"Duration\":61809437}";
        assert_eq!(parse_line(input).and_then(|line| line.response_ms), Some(61));
    }

    #[test]
    fn unparseable_lines_return_none() {
        assert_eq!(parse_line(""), None);
        assert_eq!(parse_line("plain stdout message"), None);
        assert_eq!(parse_line("2026-12-06T09:15:42.123456789Z server started"), None);
        assert_eq!(
            parse_line("2026-12-06T09:15:42.123456789Z {\"msg\":\"not access\"}"),
            None
        );
    }

    #[test]
    fn malformed_request_line_returns_none() {
        assert_eq!(
            parse_line("2026-12-06T09:15:42.123456789Z [06/Dec/2026:10:15:42 +0000] 200"),
            None
        );
    }
}
