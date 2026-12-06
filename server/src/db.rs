use std::sync::{Arc, Mutex};

use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE apps (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  url         TEXT NOT NULL,
  enabled     INTEGER NOT NULL DEFAULT 1,
  created_at  INTEGER NOT NULL
);

CREATE TABLE probe_results (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  app_id        TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  ts            INTEGER NOT NULL,
  status_code   INTEGER,
  response_ms   INTEGER,
  ok            INTEGER NOT NULL
);

CREATE TABLE request_logs (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  app_id        TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  ts            INTEGER NOT NULL,
  method        TEXT,
  path          TEXT,
  status        INTEGER,
  ip            TEXT,
  user_agent    TEXT
);

CREATE TABLE telemetry_daily (
  app_id          TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
  date            TEXT NOT NULL,
  requests        INTEGER NOT NULL,
  errors          INTEGER NOT NULL,
  unique_visitors INTEGER NOT NULL,
  avg_response_ms INTEGER,
  PRIMARY KEY (app_id, date)
);
"#, r#"
CREATE TABLE ingest_state (
  key   TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);
"#, r#"
ALTER TABLE request_logs ADD COLUMN response_ms INTEGER;
"#, r#"
ALTER TABLE request_logs ADD COLUMN country TEXT;
"#];

#[derive(Clone, Debug)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    path: String,
}

impl Db {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        if let Some(parent) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ErrorCode::CannotOpen as i32),
                    Some(err.to_string()),
                )
            })?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA auto_vacuum = INCREMENTAL;",
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_string(),
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn with<R>(&self, run: impl FnOnce(&Connection) -> R) -> R {
        let conn = self.conn.lock().unwrap();
        run(&conn)
    }

    pub fn migrate(&self) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", index + 1))?;
            tx.commit()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_create_design_tables() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        let count: i64 = db.with(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN ('apps', 'probe_results', 'request_logs', 'telemetry_daily')",
                [],
                |row| row.get(0),
            )
        })
        .unwrap();
        assert_eq!(count, 4);
    }

    #[test]
    fn migrations_are_idempotent() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.migrate().unwrap();
        let version: i64 = db.with(|conn| conn.query_row("PRAGMA user_version", [], |row| row.get(0))).unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
    }

    #[test]
    fn migration_adds_request_log_response_ms() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.migrate().unwrap();
        let columns: Vec<String> = db.with(|conn| {
            let mut stmt = conn.prepare("PRAGMA table_info(request_logs)").unwrap();
            stmt.query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<_, _>>()
        })
        .unwrap();
        assert_eq!(columns.iter().filter(|name| *name == "response_ms").count(), 1);
    }

    #[test]
    fn migration_adds_request_log_country() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.migrate().unwrap();
        let columns: Vec<String> = db.with(|conn| {
            let mut stmt = conn.prepare("PRAGMA table_info(request_logs)").unwrap();
            stmt.query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<_, _>>()
        })
        .unwrap();
        assert_eq!(columns.iter().filter(|name| *name == "country").count(), 1);
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        let inserted = db.with(|conn| {
            conn.execute(
                "INSERT INTO probe_results (app_id, ts, ok) VALUES ('missing', 0, 1)",
                [],
            )
        });
        assert!(inserted.is_err());
    }
}
