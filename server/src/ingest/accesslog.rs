use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::db::Db;
use crate::ingest::ua;

const OFFSET_KEY: &str = "access_log_offset";
const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;
pub const ROTATE_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
const NANOS_PER_MILLI: i64 = 1_000_000;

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

#[derive(Debug, Default, PartialEq)]
pub struct AccessLogSummary {
    pub ingested: u64,
    pub unparsed: u64,
}

pub fn ingest_file(db: &Db, path: &Path, apps: &[(String, String)]) -> std::io::Result<AccessLogSummary> {
    let size = std::fs::metadata(path)?.len();
    let mut offset = read_offset(db);
    if size < offset {
        offset = 0;
    }
    if size == offset {
        rotate_if_oversized(db, path)?;
        return Ok(AccessLogSummary::default());
    }

    let resume_offset = size.saturating_sub(MAX_READ_BYTES).max(offset);
    let mut reader = BufReader::new(File::open(path)?);
    if resume_offset > 0 {
        reader.seek(SeekFrom::Start(resume_offset))?;
        let mut discard = String::new();
        reader.read_line(&mut discard)?;
    }

    let mut summary = AccessLogSummary::default();
    let mut inserted: Vec<(String, AccessLine)> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        match parse_traefik_line(&line) {
            Some(parse) => {
                // Vigilix polls the Coolify API every cycle; recording its own calls would inflate
                // traffic, bot share and daily telemetry with monitoring noise.
                if is_self_request(parse.line.path.as_deref()) {
                    summary.unparsed += 1;
                    continue;
                }
                match match_app(apps, &parse.host, &parse.domain) {
                    Some(app_id) => {
                        summary.ingested += 1;
                        inserted.push((app_id, parse.line));
                    }
                    None => summary.unparsed += 1,
                }
            }
            None => summary.unparsed += 1,
        }
    }

    write_rows(db, &inserted, size)?;
    rotate_if_oversized(db, path)?;
    Ok(summary)
}

fn is_self_request(path: Option<&str>) -> bool {
    const COOLIFY_API_PREFIX: &str = "/api/v1/";
    path.is_some_and(|path| path.starts_with(COOLIFY_API_PREFIX))
}

fn rotate_if_oversized(db: &Db, path: &Path) -> std::io::Result<()> {
    if std::fs::metadata(path)?.len() <= ROTATE_THRESHOLD_BYTES {
        return Ok(());
    }
    // shortcut: lines Traefik writes between the size check and truncation are lost
    std::fs::OpenOptions::new().write(true).truncate(true).open(path)?;
    write_offset(db, 0)
}

pub struct ParsedEntry {
    pub host: Option<String>,
    pub domain: Option<String>,
    pub line: AccessLine,
}

pub fn parse_traefik_line(raw: &str) -> Option<ParsedEntry> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('{') {
        return parse_traefik_text(trimmed);
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let object = value.as_object()?;
    let nested = object.get("Request").and_then(|value| value.as_object());

    let field = |flat: &str, deep: &str| -> Option<&Value> {
        object.get(flat).or_else(|| nested.and_then(|request| request.get(deep)))
    };

    let ts = object
        .get("StartUTC")
        .or_else(|| object.get("time"))
        .and_then(|value| value.as_str())
        .and_then(parse_rfc3339)?;

    let method = field("RequestMethod", "Method")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let path = field("RequestPath", "Path")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let status = field("DownstreamStatus", "StatusCode")
        .or_else(|| object.get("OriginStatus"))
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()));
    let user_agent = field("request_User-Agent", "UserAgent")
        .or_else(|| field("UserAgent", "UserAgent"))
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let host = field("RequestHost", "Host")
        .or_else(|| field("request_Host", "Host"))
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let ip = client_ip(object, nested);
    let country = field("request_Cf-Ipcountry", "Cf-Ipcountry")
        .or_else(|| object.get("Cf-Ipcountry"))
        .and_then(|value| value.as_str())
        .and_then(normalize_country);
    let domain = object
        .get("RouterName")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let response_ms = object
        .get("Duration")
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()))
        .map(|nanos| nanos / NANOS_PER_MILLI);

    if method.is_none() && path.is_none() && status.is_none() {
        return None;
    }

    Some(ParsedEntry {
        host,
        domain,
        line: AccessLine {
            ts,
            method,
            path,
            status,
            ip,
            user_agent,
            response_ms,
            country,
        },
    })
}

const NULL_COUNTRIES: &[&str] = &["", "-", "XX", "T1"];

fn normalize_country(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    (!NULL_COUNTRIES.contains(&code.as_str())).then_some(code)
}

fn parse_rfc3339(raw: &str) -> Option<i64> {
    time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|value| value.unix_timestamp())
}

fn client_ip(object: &serde_json::Map<String, Value>, nested: Option<&serde_json::Map<String, Value>>) -> Option<String> {
    const HEADER_KEYS: &[&str] = &["Cf-Connecting-Ip", "CF-Connecting-IP", "X-Real-IP"];
    let header = |name: &str| {
        object
            .get(&format!("request_{name}"))
            .or_else(|| object.get(name))
            .or_else(|| nested.and_then(|request| request.get(name)))
            .and_then(|value| value.as_str())
    };

    HEADER_KEYS
        .iter()
        .find_map(|key| header(key))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            header("X-Forwarded-For")
                .and_then(|value| value.split(',').next())
                .map(str::trim)
                .filter(|first| !first.is_empty())
                .map(str::to_owned)
        })
        .or_else(|| {
            object
                .get("ClientAddr")
                .or_else(|| object.get("ClientHost"))
                .and_then(|value| value.as_str())
                .map(strip_port)
        })
}

fn strip_port(addr: &str) -> String {
    if addr.starts_with('[') {
        if let Some(end) = addr.find(']') {
            return addr[1..end].to_string();
        }
    }
    match addr.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            host.to_string()
        }
        _ => addr.to_string(),
    }
}

fn normalize_host(raw: &str) -> String {
    let without_scheme = match raw.split_once("://") {
        Some((_, rest)) => rest,
        None => raw,
    };
    let host = without_scheme.split('/').next().unwrap_or(without_scheme);
    let host = match host.rsplit_once(':') {
        Some((head, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => head,
        _ => host,
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn match_app(apps: &[(String, String)], host: &Option<String>, router: &Option<String>) -> Option<String> {
    let candidates: Vec<String> = [host, router]
        .into_iter()
        .flatten()
        .map(|value| normalize_host(value))
        .collect();
    for (app_id, url) in apps {
        let target = normalize_host(url);
        if target.is_empty() {
            continue;
        }
        let matched = candidates.iter().any(|candidate| {
            candidate == &target || candidate.ends_with(&format!(".{target}"))
        });
        if matched {
            return Some(app_id.clone());
        }
    }
    None
}

fn read_offset(db: &Db) -> u64 {
    db.with(|conn| {
        conn.query_row(
            "SELECT value FROM ingest_state WHERE key = ?1",
            [OFFSET_KEY],
            |row| row.get::<_, i64>(0),
        )
        .optional()
    })
    .ok()
    .flatten()
    .unwrap_or(0)
    .max(0) as u64
}

fn write_offset(db: &Db, offset: u64) -> std::io::Result<()> {
    db.with(|conn| set_offset(conn, offset))
        .map_err(|err| std::io::Error::other(err.to_string()))
}

fn parse_traefik_text(line: &str) -> Option<ParsedEntry> {
    let mut fields = line.split_whitespace();
    let ip = fields.next()?.to_owned();
    if ip == "-" || !ip.contains('.') && !ip.contains(':') {
        return None;
    }
    let rest = fields.collect::<Vec<_>>();
    if rest.len() < 3 {
        return None;
    }
    let ts = rest.iter().find_map(|field| apache_timestamp(field))?;
    let request_index = rest.iter().position(|field| {
        ["GET", "POST", "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH"]
            .iter()
            .any(|method| field.starts_with(method))
    });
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
    Some(ParsedEntry {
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

fn apache_date_format() -> &'static [time::format_description::FormatItem<'static>] {
    static FORMAT: std::sync::OnceLock<Vec<time::format_description::FormatItem<'static>>> =
        std::sync::OnceLock::new();
    FORMAT.get_or_init(|| {
        time::format_description::parse_borrowed::<2>(
            "[day]/[month repr:short]/[year]:[hour]:[minute]:[second] [offset_hour sign:mandatory][offset_minute]",
        )
        .expect("static apache date format")
    })
}

fn apache_timestamp(raw: &str) -> Option<i64> {
    time::OffsetDateTime::parse(raw, apache_date_format())
        .ok()
        .map(|ts| ts.unix_timestamp())
}

fn set_offset(conn: &Connection, offset: u64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO ingest_state (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![OFFSET_KEY, offset as i64],
    )?;
    Ok(())
}

// Rows and offset commit atomically: a lost offset would re-read and duplicate inserted lines.
fn write_rows(db: &Db, rows: &[(String, AccessLine)], offset: u64) -> std::io::Result<()> {
    db.with(|conn| {
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO request_logs
                   (app_id, ts, method, path, status, ip, user_agent, response_ms, country,
                    is_bot, device, browser, os, is_login)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for (app_id, line) in rows {
                let info = ua::parse(line.user_agent.as_deref());
                let is_login = line
                    .path
                    .as_deref()
                    .is_some_and(ua::is_login_path);
                stmt.execute(params![
                    app_id,
                    line.ts,
                    line.method,
                    line.path,
                    line.status,
                    line.ip,
                    line.user_agent,
                    line.response_ms,
                    line.country,
                    info.is_bot as i64,
                    info.device,
                    info.browser,
                    info.os,
                    is_login as i64
                ])?;
            }
        }
        set_offset(&tx, offset)?;
        tx.commit()
    })
    .map_err(|err| std::io::Error::other(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON_LINE: &str = r#"{"ClientAddr":"203.0.113.7:50123","RouterName":"web@docker","Request":{"Method":"GET","Path":"/artikel","Host":"jevbeez.hityo.cloud","UserAgent":"Mozilla/5.0","StatusCode":200},"StartUTC":"2026-12-06T11:00:00Z"}"#;

    const FLAT_LINE: &str = r#"{"ClientAddr":"104.22.66.181:26252","ClientHost":"104.22.66.181","DownstreamStatus":200,"OriginStatus":200,"RequestMethod":"GET","RequestPath":"/","RequestHost":"vigilix.hityo.cloud","request_User-Agent":"curl/8.9","RouterName":"vigilix@docker","StartUTC":"2026-12-06T12:19:00Z"}"#;

    #[test]
    fn prefers_forwarded_client_over_edge_address() {
        let raw = r#"{"ClientAddr":"172.70.1.1:1234","DownstreamStatus":200,"RequestMethod":"GET","RequestPath":"/","RequestHost":"vigilix.hityo.cloud","request_Cf-Connecting-Ip":"203.0.113.7","request_X-Forwarded-For":"203.0.113.7, 172.70.1.1","StartUTC":"2026-12-06T12:19:00Z"}"#;
        let parsed = parse_traefik_line(raw).unwrap();
        assert_eq!(parsed.line.ip.as_deref(), Some("203.0.113.7"));
    }

    #[test]
    fn parses_traefik_flat_v3_line() {
        let parsed = parse_traefik_line(FLAT_LINE).unwrap();
        assert_eq!(parsed.host.as_deref(), Some("vigilix.hityo.cloud"));
        assert_eq!(parsed.line.method.as_deref(), Some("GET"));
        assert_eq!(parsed.line.path.as_deref(), Some("/"));
        assert_eq!(parsed.line.status, Some(200));
        assert_eq!(parsed.line.ip.as_deref(), Some("104.22.66.181"));
        assert_eq!(parsed.line.user_agent.as_deref(), Some("curl/8.9"));
        assert!(parsed.line.ts > 0);
    }

    #[test]
    fn parses_traefik_json_line() {
        let parsed = parse_traefik_line(JSON_LINE).unwrap();
        assert_eq!(parsed.host.as_deref(), Some("jevbeez.hityo.cloud"));
        assert_eq!(parsed.line.method.as_deref(), Some("GET"));
        assert_eq!(parsed.line.path.as_deref(), Some("/artikel"));
        assert_eq!(parsed.line.status, Some(200));
        assert_eq!(parsed.line.ip.as_deref(), Some("203.0.113.7"));
        assert_eq!(parsed.line.user_agent.as_deref(), Some("Mozilla/5.0"));
        assert!(parsed.line.ts > 0);
    }

    #[test]
    fn rejects_non_access_lines() {
        assert!(parse_traefik_line("plain message").is_none());
        assert!(parse_traefik_line(r#"{"Msg":"starting server"}"#).is_none());
    }

    #[test]
    fn parses_duration_nanos_as_ms() {
        let raw = r#"{"ClientAddr":"203.0.113.7:50123","RouterName":"web@docker","Request":{"Method":"GET","Path":"/artikel","Host":"jevbeez.hityo.cloud","UserAgent":"Mozilla/5.0","StatusCode":200},"StartUTC":"2026-12-06T11:00:00Z","Duration":61809437}"#;
        assert_eq!(parse_traefik_line(raw).unwrap().line.response_ms, Some(61));
    }

    #[test]
    fn parses_go_canonical_ipcountry_key() {
        let raw = r#"{"ClientAddr":"1.2.3.4:1234","RequestMethod":"GET","RequestPath":"/","RequestHost":"vigilix.hityo.cloud","request_Cf-Ipcountry":"ID","StartUTC":"2026-12-06T12:19:00Z"}"#;
        assert_eq!(
            parse_traefik_line(raw).unwrap().line.country.as_deref(),
            Some("ID")
        );
    }

    #[test]
    fn parses_ipcountry_without_prefix_and_nested() {
        let flat = r#"{"ClientAddr":"1.2.3.4:1234","RequestMethod":"GET","RequestPath":"/","Cf-Ipcountry":"SG","StartUTC":"2026-12-06T12:19:00Z"}"#;
        assert_eq!(
            parse_traefik_line(flat).unwrap().line.country.as_deref(),
            Some("SG")
        );
        let nested = r#"{"ClientAddr":"1.2.3.4:1234","Request":{"Method":"GET","Path":"/","Cf-Ipcountry":"my"},"StartUTC":"2026-12-06T12:19:00Z"}"#;
        assert_eq!(
            parse_traefik_line(nested).unwrap().line.country.as_deref(),
            Some("MY")
        );
    }

    #[test]
    fn null_countries_become_none() {
        for value in ["", " ", "-", "XX", "T1", "t1"] {
            assert_eq!(normalize_country(value), None, "{value:?} should be null");
        }
    }

    #[test]
    fn lowercase_ipcountry_is_uppercased() {
        assert_eq!(normalize_country(" id "), Some("ID".to_string()));
    }

    fn temp_log(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("vigilix-{name}-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn db() -> Db {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db
    }

    fn count(db: &Db, sql: &str) -> i64 {
        db.with(|conn| conn.query_row(sql, [], |row| row.get(0))).unwrap()
    }

    #[test]
    fn rotates_oversized_log_and_resets_offset() {
        let db = db();
        let path = temp_log("rotate");
        File::create(&path).unwrap().set_len(ROTATE_THRESHOLD_BYTES + 1).unwrap();
        write_offset(&db, 4096).unwrap();

        rotate_if_oversized(&db, &path).unwrap();

        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        assert_eq!(read_offset(&db), 0);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn keeps_log_below_threshold() {
        let db = db();
        let path = temp_log("below");
        File::create(&path).unwrap().set_len(ROTATE_THRESHOLD_BYTES).unwrap();
        write_offset(&db, 4096).unwrap();

        rotate_if_oversized(&db, &path).unwrap();

        assert_eq!(std::fs::metadata(&path).unwrap().len(), ROTATE_THRESHOLD_BYTES);
        assert_eq!(read_offset(&db), 4096);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn self_requests_are_ignored() {
        assert!(is_self_request(Some("/api/v1/services/abc")));
        assert!(is_self_request(Some("/api/v1/applications")));
        assert!(!is_self_request(Some("/api/login")));
        assert!(!is_self_request(Some("/")));
        assert!(!is_self_request(None));
    }

    #[test]
    fn matches_app_by_host_and_router() {
        let apps = vec![
            ("a1".to_string(), "https://jevbeez.hityo.cloud".to_string()),
            ("a2".to_string(), "https://vigilix.hityo.cloud".to_string()),
        ];
        assert_eq!(
            match_app(&apps, &Some("jevbeez.hityo.cloud".into()), &None).as_deref(),
            Some("a1")
        );
        assert_eq!(
            match_app(&apps, &None, &Some("https://vigilix.hityo.cloud".into())).as_deref(),
            Some("a2")
        );
        assert_eq!(
            match_app(&apps, &Some("www.jevbeez.hityo.cloud".into()), &None).as_deref(),
            Some("a1")
        );
        assert_eq!(match_app(&apps, &Some("unknown.example".into()), &None), None);
    }

    #[test]
    fn normalizes_host_with_scheme_and_port() {
        assert_eq!(normalize_host("https://A.Example.com:443/x"), "a.example.com");
        assert_eq!(normalize_host("a.example.com"), "a.example.com");
    }

    #[test]
    fn ingest_commits_rows_and_offset_together() {
        let db = db();
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at)
                 VALUES ('a2', 'vigilix', 'https://vigilix.hityo.cloud', 1, 0)",
                [],
            )
        })
        .unwrap();
        let apps = vec![(
            "a2".to_string(),
            "https://vigilix.hityo.cloud".to_string(),
        )];
        let path = temp_log("commit");
        let content = format!("{FLAT_LINE}\n{FLAT_LINE}\n");
        std::fs::write(&path, &content).unwrap();

        let summary = ingest_file(&db, &path, &apps).unwrap();

        assert_eq!(summary.ingested, 2);
        assert_eq!(read_offset(&db), content.len() as u64);
        assert_eq!(count(&db, "SELECT COUNT(*) FROM request_logs"), 2);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn ingest_stores_parsed_user_agent_and_login_flag() {
        let db = db();
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at)
                 VALUES ('a2', 'vigilix', 'https://vigilix.hityo.cloud', 1, 0)",
                [],
            )
        })
        .unwrap();
        let apps = vec![(
            "a2".to_string(),
            "https://vigilix.hityo.cloud".to_string(),
        )];
        let path = temp_log("ua");
        let login = r#"{"ClientAddr":"1.2.3.4:1234","DownstreamStatus":200,"RequestMethod":"POST","RequestPath":"/login","RequestHost":"vigilix.hityo.cloud","request_User-Agent":"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36","StartUTC":"2026-12-06T12:19:00Z"}"#;
        std::fs::write(&path, format!("{FLAT_LINE}\n{login}\n")).unwrap();

        ingest_file(&db, &path, &apps).unwrap();

        let rows: Vec<(i64, String, String, String, i64)> = db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT is_bot, device, browser, os, is_login FROM request_logs ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        });
        assert_eq!(
            rows,
            vec![
                (1, "bot".into(), "curl".into(), "bot".into(), 0),
                (0, "desktop".into(), "chrome".into(), "windows".into(), 1),
            ]
        );
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn reingesting_same_file_does_not_duplicate_rows() {
        let db = db();
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at)
                 VALUES ('a2', 'vigilix', 'https://vigilix.hityo.cloud', 1, 0)",
                [],
            )
        })
        .unwrap();
        let apps = vec![(
            "a2".to_string(),
            "https://vigilix.hityo.cloud".to_string(),
        )];
        let path = temp_log("dupe");
        std::fs::write(&path, format!("{FLAT_LINE}\n{JSON_LINE}\n")).unwrap();

        ingest_file(&db, &path, &apps).unwrap();
        ingest_file(&db, &path, &apps).unwrap();

        assert_eq!(count(&db, "SELECT COUNT(*) FROM request_logs"), 1);
        std::fs::remove_file(&path).ok();
    }
}
