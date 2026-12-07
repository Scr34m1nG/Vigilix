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
"#, r#"
CREATE INDEX IF NOT EXISTS idx_logs_ts ON request_logs(ts);
CREATE INDEX IF NOT EXISTS idx_logs_app_ts ON request_logs(app_id, ts);
"#, r#"
PRAGMA auto_vacuum = INCREMENTAL;
VACUUM;
"#, r#"
ALTER TABLE apps ADD COLUMN kind TEXT NOT NULL DEFAULT 'app';
"#, r#"
ALTER TABLE request_logs ADD COLUMN is_bot INTEGER NOT NULL DEFAULT 0;
"#, r#"
ALTER TABLE request_logs ADD COLUMN device TEXT;
ALTER TABLE request_logs ADD COLUMN browser TEXT;
ALTER TABLE request_logs ADD COLUMN os TEXT;
"#, r#"
ALTER TABLE request_logs ADD COLUMN is_login INTEGER NOT NULL DEFAULT 0;
"#, r#"
UPDATE request_logs
   SET is_bot = 1, device = 'bot'
 WHERE is_bot = 0
   AND user_agent IS NOT NULL
   AND (
     LOWER(user_agent) LIKE '%bot%'
     OR LOWER(user_agent) LIKE '%crawler%'
     OR LOWER(user_agent) LIKE '%spider%'
     OR LOWER(user_agent) LIKE '%scanner%'
     OR LOWER(user_agent) LIKE '%scan/%'
     OR LOWER(user_agent) LIKE '%curl/%'
     OR LOWER(user_agent) LIKE '%wget/%'
     OR LOWER(user_agent) LIKE '%python-requests%'
     OR LOWER(user_agent) LIKE '%python-urllib%'
     OR LOWER(user_agent) LIKE '%python-httpx%'
     OR LOWER(user_agent) LIKE '%httpx/%'
     OR LOWER(user_agent) LIKE '%aiohttp%'
     OR LOWER(user_agent) LIKE '%go-http-client%'
     OR LOWER(user_agent) LIKE '%java/%'
     OR LOWER(user_agent) LIKE '%okhttp%'
     OR LOWER(user_agent) LIKE '%axios%'
     OR LOWER(user_agent) LIKE '%node-fetch%'
     OR LOWER(user_agent) LIKE '%undici%'
     OR LOWER(user_agent) LIKE '%libwww%'
     OR LOWER(user_agent) LIKE '%httpclient%'
     OR LOWER(user_agent) LIKE '%nmap%'
     OR LOWER(user_agent) LIKE '%zgrab%'
     OR LOWER(user_agent) LIKE '%masscan%'
     OR LOWER(user_agent) LIKE '%nuclei%'
     OR LOWER(user_agent) LIKE '%sqlmap%'
     OR LOWER(user_agent) LIKE '%nikto%'
   );
"#, r#"
DELETE FROM request_logs WHERE path LIKE '/api/v1/%';
"#, r#"
UPDATE request_logs SET is_bot = 0, device = 'unknown' WHERE is_bot = 1 AND user_agent IS NULL;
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
            let bump = format!("PRAGMA user_version = {}", index + 1);
            // VACUUM converts an existing DB to incremental auto_vacuum and cannot run in a transaction.
            if sql.to_ascii_uppercase().contains("VACUUM") {
                conn.execute_batch(sql)?;
                conn.execute_batch(&bump)?;
                continue;
            }
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute_batch(&bump)?;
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
    fn migration_adds_app_kind() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db.migrate().unwrap();
        let columns: Vec<String> = db.with(|conn| {
            let mut stmt = conn.prepare("PRAGMA table_info(apps)").unwrap();
            stmt.query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<Result<_, _>>()
        })
        .unwrap();
        assert_eq!(columns.iter().filter(|name| *name == "kind").count(), 1);
        db.with(|conn| {
            conn.execute(
                "INSERT INTO apps (id, name, url, created_at) VALUES ('a', 'x', '', 0)",
                [],
            )
        })
        .unwrap();
        let kind: String = db
            .with(|conn| conn.query_row("SELECT kind FROM apps WHERE id = 'a'", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(kind, "app", "existing rows must default to kind='app'");
    }

    #[test]
    fn migration_adds_request_log_device_columns() {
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
        for name in ["is_bot", "device", "browser", "os", "is_login"] {
            assert_eq!(columns.iter().filter(|column| *column == name).count(), 1, "{name}");
        }
    }

    #[test]
    fn migration_creates_request_log_indexes() {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        let names: Vec<String> = db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'request_logs'")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
        })
        .unwrap();
        assert!(names.contains(&"idx_logs_ts".to_string()), "{names:?}");
        assert!(names.contains(&"idx_logs_app_ts".to_string()), "{names:?}");
    }

    #[test]
    fn migration_enables_incremental_auto_vacuum() {
        let path = std::env::temp_dir().join(format!("vigilix-vacuum-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(path.to_str().unwrap()).unwrap();
        db.migrate().unwrap();
        let mode: i64 = db.with(|conn| conn.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))).unwrap();
        assert_eq!(mode, 2, "existing DBs must be converted to incremental auto_vacuum");
        drop(db);
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(path.with_extension("db-wal")).ok();
        std::fs::remove_file(path.with_extension("db-shm")).ok();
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
