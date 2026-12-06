use std::time::{Duration, Instant};

use rusqlite::params;

use crate::db::Db;

const PROBE_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeOutcome {
    pub status_code: Option<i64>,
    pub response_ms: i64,
    pub ok: bool,
}

pub fn is_probe_ok(status_code: Option<u16>) -> bool {
    matches!(status_code, Some(code) if (200..300).contains(&code))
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
        assert!(is_probe_ok(Some(299)));
        assert!(!is_probe_ok(Some(301)));
        assert!(!is_probe_ok(Some(404)));
        assert!(!is_probe_ok(Some(500)));
        assert!(!is_probe_ok(None));
    }
}
