use std::time::{Duration, Instant};

use rusqlite::params;

use crate::db::Db;

const PROBE_TIMEOUT_SECS: u64 = 10;
// Any response proves the host is reachable; these statuses are deliberate service answers, not outages.
// 401/403 (CouchDB-style auth), 429 (rate limited) and 503 (Beszel's normal state) included.
const PROBE_OK_STATUS: &[u16] = &[401, 403, 429, 503];
const PROBE_OK_RANGE: std::ops::Range<u16> = 200..400;

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeOutcome {
    pub status_code: Option<i64>,
    pub response_ms: i64,
    pub ok: bool,
}

// 3xx means the site answered; a canonical-URL or http->https redirect is not downtime.
pub fn is_probe_ok(status_code: Option<u16>) -> bool {
    matches!(status_code, Some(code) if PROBE_OK_RANGE.contains(&code) || PROBE_OK_STATUS.contains(&code))
}

pub async fn probe_and_record(
    db: &Db,
    http: &reqwest::Client,
    app_id: &str,
    url: &str,
    ts: i64,
) -> rusqlite::Result<ProbeOutcome> {
    let started = Instant::now();
    let response = http.get(url).timeout(Duration::from_secs(PROBE_TIMEOUT_SECS)).send().await;
    let elapsed_ms = started.elapsed().as_millis() as i64;
    let outcome = match response {
        Ok(response) => {
            let status = response.status();
            ProbeOutcome {
                status_code: Some(status.as_u16() as i64),
                response_ms: elapsed_ms,
                ok: is_probe_ok(Some(status.as_u16())),
            }
        }
        Err(_) => ProbeOutcome {
            status_code: None,
            response_ms: elapsed_ms,
            ok: false,
        },
    };
    db.with(|conn| {
        conn.execute(
            "INSERT INTO probe_results (app_id, ts, status_code, response_ms, ok)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                app_id,
                ts,
                outcome.status_code,
                outcome.response_ms,
                outcome.ok as i64
            ],
        )?;
        Ok(outcome)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_hundreds_are_ok() {
        assert!(is_probe_ok(Some(200)));
        assert!(is_probe_ok(Some(204)));
        assert!(is_probe_ok(Some(299)));
        assert!(!is_probe_ok(Some(404)));
        assert!(!is_probe_ok(Some(500)));
        assert!(!is_probe_ok(None));
    }

    #[test]
    fn redirects_are_ok() {
        for code in [301, 302, 303, 307, 308] {
            assert!(is_probe_ok(Some(code)), "{code} should count as up");
        }
    }

    #[test]
    fn deliberate_auth_and_unavailable_answers_are_ok() {
        // CouchDB answers 401 unauthenticated and Beszel answers 503; both hosts are healthy.
        for code in [401, 403, 429, 503] {
            assert!(is_probe_ok(Some(code)), "{code} should count as up");
        }
    }

    #[test]
    fn client_and_server_errors_are_down() {
        for code in [400, 404, 418, 451, 500, 501, 502, 504] {
            assert!(!is_probe_ok(Some(code)), "{code} should count as down");
        }
    }
}
