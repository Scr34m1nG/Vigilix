use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use async_trait::async_trait;
use axum::{http::StatusCode, routing::post, Json, Router};
use axum_login::{AuthUser, AuthnBackend, UserId};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use tower_sessions::session::{Id, Record};
use tower_sessions::{SessionStore, session_store};

use crate::db::Db;

pub const SESSION_TTL_SECS: i64 = 24 * 60 * 60;

const USERS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  username      TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL
);
";

const SESSIONS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS http_sessions (
  id     TEXT PRIMARY KEY,
  data   BLOB NOT NULL,
  expiry INTEGER
);
";

#[derive(Debug, Clone)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
}

impl AuthUser for User {
    type Id = i64;

    fn id(&self) -> Self::Id {
        self.id
    }

    fn session_auth_hash(&self) -> &[u8] {
        self.password_hash.as_bytes()
    }
}

#[derive(Clone, Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Clone)]
pub struct AuthBackend {
    pub db: Db,
}

impl AuthBackend {
    pub fn new(db: Db) -> rusqlite::Result<Self> {
        let schema = USERS_SCHEMA.to_string() + SESSIONS_SCHEMA;
        db.with(|conn| conn.execute_batch(&schema))?;
        Ok(Self { db })
    }

    pub fn bootstrap_user(&self, username: &str, password: &str) -> Result<bool, AuthError> {
        self.db.with(|conn| {
            let exists: Option<bool> = conn
                .query_row(
                    "SELECT 1 FROM users WHERE username = ?1",
                    [username],
                    |_| Ok(true),
                )
                .optional()?;
            if exists == Some(true) {
                return Ok(false);
            }
            let password_hash = hash_password(password)?;
            conn.execute(
                "INSERT INTO users (username, password_hash) VALUES (?1, ?2)",
                params![username, password_hash],
            )?;
            Ok(true)
        })
    }
}

#[derive(Debug)]
pub enum AuthError {
    Db(rusqlite::Error),
    Hash(argon2::password_hash::Error),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::Db(err) => write!(f, "auth db error: {err}"),
            AuthError::Hash(err) => write!(f, "password hashing error: {err}"),
        }
    }
}

impl std::error::Error for AuthError {}

impl From<rusqlite::Error> for AuthError {
    fn from(err: rusqlite::Error) -> Self {
        AuthError::Db(err)
    }
}

impl From<argon2::password_hash::Error> for AuthError {
    fn from(err: argon2::password_hash::Error) -> Self {
        AuthError::Hash(err)
    }
}

fn hash_password(password: &str) -> Result<String, AuthError> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

#[async_trait]
impl AuthnBackend for AuthBackend {
    type User = User;
    type Credentials = Credentials;
    type Error = AuthError;

    async fn authenticate(&self, creds: Self::Credentials) -> Result<Option<Self::User>, Self::Error> {
        let user: Option<User> = self.db.with(|conn| {
            conn.query_row(
                "SELECT id, username, password_hash FROM users WHERE username = ?1",
                [&creds.username],
                |row| {
                    Ok(User {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        password_hash: row.get(2)?,
                    })
                },
            )
            .optional()
        })?;

        match user {
            None => Ok(None),
            Some(user) => {
                let parsed = PasswordHash::new(&user.password_hash)?;
                let valid = Argon2::default()
                    .verify_password(creds.password.as_bytes(), &parsed)
                    .is_ok();
                Ok(valid.then_some(user))
            }
        }
    }

    async fn get_user(&self, user_id: &UserId<Self>) -> Result<Option<Self::User>, Self::Error> {
        Ok(self.db.with(|conn| {
            conn.query_row(
                "SELECT id, username, password_hash FROM users WHERE id = ?1",
                [user_id],
                |row| {
                    Ok(User {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        password_hash: row.get(2)?,
                    })
                },
            )
            .optional()
        })?)
    }
}

#[derive(Debug, Clone)]
pub struct SqliteSessionStore(Db);

impl SqliteSessionStore {
    pub fn new(db: Db) -> rusqlite::Result<Self> {
        db.with(|conn| conn.execute_batch(SESSIONS_SCHEMA))?;
        Ok(Self(db))
    }
}

fn session_id_text(id: &Id) -> String {
    format!("{:x}", id.0)
}

fn store_error(err: impl std::error::Error) -> session_store::Error {
    session_store::Error::Backend(err.to_string())
}

fn encode_error(err: serde_json::Error) -> session_store::Error {
    session_store::Error::Encode(err.to_string())
}

fn decode_error(err: serde_json::Error) -> session_store::Error {
    session_store::Error::Decode(err.to_string())
}

#[async_trait]
impl SessionStore for SqliteSessionStore {
    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let id = session_id_text(&record.id);
        let data = serde_json::to_vec(&record.data).map_err(encode_error)?;
        let expiry = record.expiry_date.unix_timestamp();
        self.0
            .with(|conn| -> rusqlite::Result<()> {
                conn.execute(
                    "INSERT INTO http_sessions (id, data, expiry) VALUES (?1, ?2, ?3)
                     ON CONFLICT(id) DO UPDATE SET data = excluded.data, expiry = excluded.expiry",
                    params![id, data, expiry],
                )?;
                conn.execute(
                    "DELETE FROM http_sessions WHERE expiry IS NOT NULL AND expiry < strftime('%s', 'now')",
                    [],
                )?;
                Ok(())
            })
            .map_err(store_error)
    }

    async fn load(&self, session_id: &Id) -> session_store::Result<Option<Record>> {
        let id = session_id_text(session_id);
        let row: Option<(Vec<u8>, Option<i64>)> = self
            .0
            .with(|conn| {
                conn.query_row(
                    "SELECT data, expiry FROM http_sessions WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
            })
            .map_err(store_error)?;

        match row {
            Some((data, expiry)) => {
                let expiry_date = match expiry {
                    Some(ts) => time::OffsetDateTime::from_unix_timestamp(ts)
                        .map_err(|err| session_store::Error::Decode(err.to_string()))?,
                    None => time::OffsetDateTime::UNIX_EPOCH,
                };
                let data = serde_json::from_slice(&data).map_err(decode_error)?;
                Ok(Some(Record {
                    id: *session_id,
                    data,
                    expiry_date,
                }))
            }
            None => Ok(None),
        }
    }

    async fn delete(&self, session_id: &Id) -> session_store::Result<()> {
        let id = session_id_text(session_id);
        self.0
            .with(|conn| conn.execute("DELETE FROM http_sessions WHERE id = ?1", params![id]))
            .map_err(store_error)?;
        Ok(())
    }
}

pub type AuthSession = axum_login::AuthSession<AuthBackend>;

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

async fn login(mut auth_session: AuthSession, Json(request): Json<LoginRequest>) -> StatusCode {
    let credentials = Credentials {
        username: request.username,
        password: request.password,
    };
    match auth_session.authenticate(credentials).await {
        Ok(Some(user)) => {
            auth_session.login(&user).await.ok();
            StatusCode::OK
        }
        _ => StatusCode::UNAUTHORIZED,
    }
}

async fn logout(mut auth_session: AuthSession) -> StatusCode {
    auth_session.logout().await.ok();
    StatusCode::OK
}

pub fn router() -> Router<AuthBackend> {
    Router::new()
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{Duration as TimeDuration, OffsetDateTime};

    fn backend() -> AuthBackend {
        let db = Db::open(":memory:").unwrap();
        AuthBackend::new(db).unwrap()
    }

    #[test]
    fn bootstrap_user_is_idempotent() {
        let backend = backend();
        assert!(backend.bootstrap_user("admin", "secret").unwrap());
        assert!(!backend.bootstrap_user("admin", "rotated").unwrap());
        let count: i64 = backend
            .db
            .with(|conn| conn.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn authenticate_checks_password() {
        let backend = backend();
        backend.bootstrap_user("admin", "secret").unwrap();

        let good = Credentials {
            username: "admin".into(),
            password: "secret".into(),
        };
        let bad = Credentials {
            username: "admin".into(),
            password: "wrong".into(),
        };
        let unknown = Credentials {
            username: "ghost".into(),
            password: "secret".into(),
        };

        assert!(backend.authenticate(good).await.unwrap().is_some());
        assert!(backend.authenticate(bad).await.unwrap().is_none());
        assert!(backend.authenticate(unknown).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn get_user_roundtrips_id() {
        let backend = backend();
        backend.bootstrap_user("admin", "secret").unwrap();
        let user = backend
            .authenticate(Credentials {
                username: "admin".into(),
                password: "secret".into(),
            })
            .await
            .unwrap()
            .unwrap();

        assert!(backend.get_user(&user.id).await.unwrap().is_some());
        assert!(backend.get_user(&9999).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn session_store_roundtrips_record() {
        let store = SqliteSessionStore::new(Db::open(":memory:").unwrap()).unwrap();
        let mut data = std::collections::HashMap::new();
        data.insert("user".to_string(), serde_json::json!({"id": 1}));
        let mut record = Record {
            id: Id(42),
            data,
            expiry_date: OffsetDateTime::now_utc() + TimeDuration::minutes(10),
        };

        store.save(&record).await.unwrap();
        let loaded = store.load(&record.id).await.unwrap().unwrap();
        assert_eq!(loaded.id, record.id);
        assert_eq!(loaded.data, record.data);

        record.expiry_date = OffsetDateTime::now_utc() - TimeDuration::minutes(1);
        store.save(&record).await.unwrap();
        assert!(store.load(&record.id).await.unwrap().is_none());

        store.delete(&Id(99)).await.unwrap();
    }
}
