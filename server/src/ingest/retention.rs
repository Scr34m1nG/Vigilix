use rusqlite::params;

use crate::db::Db;

const SECONDS_PER_DAY: i64 = 86_400;
const DELETE_BATCH: i64 = 500;
// Per-row size estimate = stored column lengths + fixed overhead; deterministic, ignores page/index overhead.
const ROW_OVERHEAD_BYTES: i64 = 24;
const LOG_POLICY: Policy = Policy {
    max_age_secs: 28 * SECONDS_PER_DAY,
    max_bytes: 20 * 1024 * 1024,
};
const TELEMETRY_POLICY: Policy = Policy {
    max_age_secs: 84 * SECONDS_PER_DAY,
    max_bytes: 10 * 1024 * 1024,
};
const LOG_COLUMNS: &[&str] = &[
    "app_id",
    "ts",
    "method",
    "path",
    "status",
    "ip",
    "user_agent",
    "response_ms",
    "country",
    "device",
    "browser",
    "os",
    "is_bot",
    "is_login",
];
const TELEMETRY_COLUMNS: &[&str] = &[
    "app_id",
    "date",
    "requests",
    "errors",
    "unique_visitors",
    "avg_response_ms",
];

#[derive(Clone, Copy)]
pub struct Policy {
    pub max_age_secs: i64,
    pub max_bytes: i64,
}

pub fn prune(db: &Db, now: i64) -> rusqlite::Result<()> {
    prune_request_logs(db, now, LOG_POLICY)?;
    prune_telemetry(db, now, TELEMETRY_POLICY)
}

fn prune_request_logs(db: &Db, now: i64, policy: Policy) -> rusqlite::Result<()> {
    db.with(|conn| {
        conn.execute(
            "DELETE FROM request_logs WHERE ts < ?1",
            params![now - policy.max_age_secs],
        )?;
        loop {
            let (bytes, rows) = table_stats(conn, "request_logs", LOG_COLUMNS)?;
            if bytes <= policy.max_bytes {
                break;
            }
            // Delete exactly the estimated excess, oldest-first; batch large tables.
            let avg_row = (bytes / rows.max(1)).max(1);
            let mut to_delete = (bytes - policy.max_bytes) / avg_row + 1;
            while to_delete > 0 {
                let batch = to_delete.min(DELETE_BATCH);
                let deleted = conn.execute(
                    "DELETE FROM request_logs WHERE id IN
                     (SELECT id FROM request_logs ORDER BY ts, id LIMIT ?1)",
                    params![batch],
                )?;
                if deleted == 0 {
                    break;
                }
                to_delete -= deleted as i64;
            }
            if rows == 0 {
                break;
            }
        }
        incremental_vacuum(conn)
    })
}

fn prune_telemetry(db: &Db, now: i64, policy: Policy) -> rusqlite::Result<()> {
    db.with(|conn| {
        conn.execute(
            "DELETE FROM telemetry_daily
             WHERE date < strftime('%Y-%m-%d', ?1, 'unixepoch')",
            params![now - policy.max_age_secs],
        )?;
        loop {
            let (bytes, rows) = table_stats(conn, "telemetry_daily", TELEMETRY_COLUMNS)?;
            if bytes <= policy.max_bytes {
                break;
            }
            let avg_row = (bytes / rows.max(1)).max(1);
            let mut to_delete = (bytes - policy.max_bytes) / avg_row + 1;
            while to_delete > 0 {
                let batch = to_delete.min(DELETE_BATCH);
                let deleted = conn.execute(
                    "DELETE FROM telemetry_daily WHERE (app_id, date) IN
                     (SELECT app_id, date FROM telemetry_daily ORDER BY date, app_id LIMIT ?1)",
                    params![batch],
                )?;
                if deleted == 0 {
                    break;
                }
                to_delete -= deleted as i64;
            }
            if rows == 0 {
                break;
            }
        }
        incremental_vacuum(conn)
    })
}

fn table_stats(
    conn: &rusqlite::Connection,
    table: &str,
    columns: &[&str],
) -> rusqlite::Result<(i64, i64)> {
    let lengths: Vec<String> = columns
        .iter()
        .map(|column| format!("COALESCE(LENGTH({column}), 0)"))
        .collect();
    let sql = format!(
        "SELECT COALESCE(SUM({}), 0), COUNT(*) FROM {table}",
        lengths.join(" + ") + &format!(" + {ROW_OVERHEAD_BYTES}")
    );
    conn.query_row(&sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
}

fn incremental_vacuum(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    // No-op unless auto_vacuum = INCREMENTAL is enabled (owned by db.rs).
    conn.execute_batch("PRAGMA incremental_vacuum;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at) VALUES ('a1', 'one', '', 1, 0)",
                [],
            )
        })
        .unwrap();
        db
    }

    fn insert_log(db: &Db, ts: i64, filler: &str) {
        db.with(|conn| {
            conn.execute(
                "INSERT INTO request_logs (app_id, ts, path, user_agent) VALUES ('a1', ?1, ?2, ?3)",
                params![ts, filler, filler],
            )
        })
        .unwrap();
    }

    fn count(db: &Db, sql: &str) -> i64 {
        db.with(|conn| conn.query_row(sql, [], |row| row.get(0))).unwrap()
    }

    #[test]
    fn age_prune_removes_old_rows() {
        let db = db();
        let policy = Policy {
            max_age_secs: 100,
            max_bytes: i64::MAX,
        };
        let now = 1_000_000;
        insert_log(&db, now - 101, "old");
        insert_log(&db, now - 100, "edge-kept");
        insert_log(&db, now, "new");
        prune_request_logs(&db, now, policy).unwrap();
        assert_eq!(count(&db, "SELECT COUNT(*) FROM request_logs"), 2);
        assert_eq!(
            count(&db, "SELECT COUNT(*) FROM request_logs WHERE ts >= 999900"),
            2
        );
    }

    #[test]
    fn size_prune_deletes_oldest_first_until_under_budget() {
        let db = db();
        // filler length 50 + path/ua/app overhead + 24 row overhead ≈ 150 bytes per row
        let policy = Policy {
            max_age_secs: i64::MAX,
            max_bytes: 600,
        };
        for i in 0..20 {
            insert_log(&db, 1000 + i, &"x".repeat(50));
        }
        prune_request_logs(&db, 1_000_000, policy).unwrap();
        let remaining = count(&db, "SELECT COUNT(*) FROM request_logs");
        assert!(remaining < 20, "expected prune, got {remaining}");
        assert!(remaining >= 1);
        let oldest_ts: i64 = db
            .with(|conn| {
                conn.query_row(
                    "SELECT MIN(ts) FROM request_logs",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(oldest_ts, 1000 + 20 - remaining, "oldest-first deletion");
        let bytes: i64 = db.with(|conn| {
            table_stats(conn, "request_logs", LOG_COLUMNS).map(|(bytes, _)| bytes)
        }).unwrap();
        assert!(bytes <= 600);
    }

    #[test]
    fn size_prune_accounts_for_response_ms_and_country() {
        let db = db();
        let policy = Policy {
            max_age_secs: i64::MAX,
            max_bytes: 1200,
        };
        for i in 0..20 {
            db.with(|conn| {
                conn.execute(
                    "INSERT INTO request_logs (app_id, ts, method, path, status, ip, user_agent, response_ms, country)
                     VALUES ('a1', ?1, 'GET', '/', 200, '1.1.1.1', ?2, 999999, 'ID')",
                    params![1000 + i, "x".repeat(60)],
                )
            })
            .unwrap();
        }
        prune_request_logs(&db, 1_000_000, policy).unwrap();
        let bytes = db
            .with(|conn| table_stats(conn, "request_logs", LOG_COLUMNS).map(|(bytes, _)| bytes))
            .unwrap();
        assert!(bytes <= policy.max_bytes, "measured {bytes} over budget");
        assert!(count(&db, "SELECT COUNT(*) FROM request_logs") > 0);
    }

    #[test]
    fn telemetry_prune_respects_age_and_size() {
        let db = db();
        let policy = Policy {
            max_age_secs: 10 * SECONDS_PER_DAY,
            max_bytes: 400,
        };
        let now = 1_796_515_200; // 2026-12-06T00:00:00Z
        db.with(|conn| {
            conn.execute_batch(
                "INSERT INTO telemetry_daily (app_id, date, requests, errors, unique_visitors) VALUES
                 ('a1', '1970-01-01', 1, 0, 1),
                 ('a1', '2026-12-01', 1, 0, 1),
                 ('a1', '2026-12-06', 1, 0, 1);",
            )
        })
        .unwrap();
        prune_telemetry(&db, now, policy).unwrap();
        let dates: Vec<String> = db.with(|conn| {
            let mut stmt = conn.prepare("SELECT date FROM telemetry_daily ORDER BY date").unwrap();
            stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
        });
        assert_eq!(dates, vec!["2026-12-01".to_string(), "2026-12-06".to_string()]);
    }
}
