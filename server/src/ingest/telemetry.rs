use rusqlite::params;

use crate::db::Db;

const SECONDS_PER_DAY: i64 = 86_400;
const SECONDS_PER_HOUR: i64 = 3_600;
const DAY_OFFSET_ENV: &str = "VIGILIX_DAY_OFFSET_HOURS";
pub const AGGREGATE_DAYS: u32 = 7;

pub fn aggregate_recent_days(db: &Db, now: i64, days: u32) -> rusqlite::Result<()> {
    aggregate_with_offset(db, now, days, day_offset_hours())
}

// Read locally: config.rs does not own this knob yet, and the default must stay 0 (UTC).
fn day_offset_hours() -> i64 {
    std::env::var(DAY_OFFSET_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

fn aggregate_with_offset(db: &Db, now: i64, days: u32, offset_hours: i64) -> rusqlite::Result<()> {
    let shift = offset_hours * SECONDS_PER_HOUR;
    let today_start = now - (now + shift).rem_euclid(SECONDS_PER_DAY);
    let day = format!("strftime('%Y-%m-%d', ts, 'unixepoch', '{offset_hours} hours')");
    let sql = format!(
        "INSERT INTO telemetry_daily (app_id, date, requests, errors, unique_visitors, avg_response_ms)
         SELECT app_id,
                {day},
                COUNT(*),
                COALESCE(SUM(status >= 400), 0),
                COUNT(DISTINCT CASE
                    WHEN ip IS NOT NULL AND ip != ''
                    THEN ip || '|' || COALESCE(user_agent, '') END),
                CAST(ROUND(AVG(response_ms)) AS INTEGER)
         FROM request_logs
         WHERE ts >= ?1 AND ts < ?2
         GROUP BY app_id, {day}
         ON CONFLICT(app_id, date) DO UPDATE SET
           requests = excluded.requests,
           errors = excluded.errors,
           unique_visitors = excluded.unique_visitors,
           avg_response_ms = excluded.avg_response_ms"
    );
    for offset in 0..days as i64 {
        let start = today_start - offset * SECONDS_PER_DAY;
        db.with(|conn| conn.execute(&sql, params![start, start + SECONDS_PER_DAY]))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.with(|conn| {
            conn.execute_batch(
                "INSERT INTO apps (id, name, url, enabled, created_at) VALUES
                 ('a1', 'one', 'https://one.com', 1, 0),
                 ('a2', 'two', 'https://two.com', 1, 0);",
            )
        })
        .unwrap();
        db
    }

    fn dates(db: &Db) -> Vec<String> {
        db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT DISTINCT date FROM telemetry_daily ORDER BY date")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        })
    }

    #[test]
    fn aggregates_requests_errors_and_visitors() {
        let db = db();
        // today start for a fixed "now": pick now = 12:00 UTC on 2026-12-06
        let now = 1_796_532_000; // 2026-12-06T12:00:00Z
        db.with(|conn| {
            conn.execute_batch(
                "INSERT INTO request_logs (app_id, ts, method, path, status, ip, user_agent, response_ms) VALUES
                 ('a1', 1796532100, 'GET', '/a', 200, '1.1.1.1', 'ua-a', 100),
                 ('a1', 1796532101, 'GET', '/b', 404, '1.1.1.1', 'ua-a', 50),
                 ('a1', 1796532102, 'GET', '/c', 500, '2.2.2.2', 'ua-b', NULL),
                 ('a1', 1796532103, 'GET', '/d', NULL, NULL, 'ua-c', NULL),
                 ('a1', 1796532104, 'GET', '/e', 200, '3.3.3.3', NULL, 300),
                 ('a2', 1796532105, 'GET', '/f', 200, '1.1.1.1', 'ua-a', NULL);",
            )
        })
        .unwrap();

        aggregate_with_offset(&db, now, AGGREGATE_DAYS, 0).unwrap();

        let rows: Vec<(String, i64, i64, i64, Option<i64>)> = db.with(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT app_id, requests, errors, unique_visitors, avg_response_ms
                     FROM telemetry_daily ORDER BY app_id",
                )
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
                ("a1".into(), 5, 2, 3, Some(150)), // 1.1.1.1|ua-a, 2.2.2.2|ua-b, 3.3.3.3|
                ("a2".into(), 1, 0, 1, None),
            ]
        );
        assert_eq!(dates(&db), vec!["2026-12-06".to_string()]);
    }

    #[test]
    fn upsert_overwrites_same_day() {
        let db = db();
        let now = 1_796_532_000;
        aggregate_with_offset(&db, now, 1, 0).unwrap();
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, status) VALUES ('a1', 1796532100, 200)",
                [],
            )
        })
        .unwrap();
        aggregate_with_offset(&db, now, 1, 0).unwrap();
        let requests: i64 = db
            .with(|conn| {
                conn.query_row(
                    "SELECT requests FROM telemetry_daily WHERE app_id = 'a1'",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(requests, 1);
    }

    #[test]
    fn aggregates_rows_five_days_old() {
        let db = db();
        let now = 1_796_532_000; // 2026-12-06T12:00:00Z
        let five_days_ago = now - 5 * SECONDS_PER_DAY;
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, status) VALUES ('a1', ?1, 200)",
                params![five_days_ago],
            )
        })
        .unwrap();

        aggregate_with_offset(&db, now, AGGREGATE_DAYS, 0).unwrap();

        assert_eq!(dates(&db), vec!["2026-12-01".to_string()]);
    }

    #[test]
    fn positive_offset_moves_evening_utc_into_next_day() {
        let db = db();
        let now = 1_796_580_000; // 2026-12-06T18:00:00Z
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, status) VALUES ('a1', ?1, 200)",
                params![now],
            )
        })
        .unwrap();

        aggregate_with_offset(&db, now, AGGREGATE_DAYS, 7).unwrap();

        assert_eq!(dates(&db), vec!["2026-12-07".to_string()]);
    }
}
