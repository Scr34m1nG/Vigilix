use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
use argon2::{Argon2, PasswordHash, PasswordVerifier};
use async_trait::async_trait;
use axum::extract::connect_info::ConnectInfo;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use axum_login::{AuthUser, AuthnBackend, UserId};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tower_sessions::session::{Id, Record};
use tower_sessions::{session_store, SessionStore};

use crate::db::Db;

pub const SESSION_TTL_SECS: i64 = 24 * 60 * 60;
const LOGIN_MAX_ATTEMPTS: u32 = 5;
const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
const MAX_TRACKED_CLIENTS: usize = 4096;
const FORWARDED_FOR_HEADER: &str = "x-forwarded-for";
const CF_CONNECTING_IP_HEADER: &str = "cf-connecting-ip";
const UNKNOWN_CLIENT: &str = "unknown";
// argon2id hash of a throwaway string, used only to spend the same CPU time when the user does
// not exist, so login timing cannot reveal whether a username is valid.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$7hgH0BscEp8spBU3glCN7Q$rIsO4mkKCNm4BtA2uDuBl31vyHt/E8O8Uy6VuILgymE";
const INVALID_CREDENTIALS: &str = "invalid credentials";
const RATE_LIMITED: &str = "too many failed login attempts, try again later";
const LOGIN_FAILED: &str = "login failed";
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; \
     object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

const SECURITY_HEADERS: [(&str, &str); 4] = [
    ("x-content-type-options", "nosniff"),
    ("x-frame-options", "DENY"),
    ("referrer-policy", "no-referrer"),
    ("content-security-policy", CONTENT_SECURITY_POLICY),
];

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
    pub limiter: LoginLimiter,
}

impl AuthBackend {
    pub fn new(db: Db) -> rusqlite::Result<Self> {
        let schema = USERS_SCHEMA.to_string() + SESSIONS_SCHEMA;
        db.with(|conn| conn.execute_batch(&schema))?;
        Ok(Self {
            db,
            limiter: LoginLimiter::default(),
        })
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

// shortcut: in-memory and per process — resets on restart and does not span instances; move to a
// shared store (e.g. the sessions table) if Vigilix ever runs more than one replica.
#[derive(Clone, Debug, Default)]
pub struct LoginLimiter {
    attempts: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited;

impl LoginLimiter {
    pub fn check(&self, client: &str) -> Result<(), RateLimited> {
        self.check_at(client, Instant::now())
    }

    pub fn record_failure(&self, client: &str) {
        self.record_failure_at(client, Instant::now());
    }

    pub fn clear(&self, client: &str) {
        self.attempts.lock().unwrap().remove(client);
    }

    fn check_at(&self, client: &str, now: Instant) -> Result<(), RateLimited> {
        let mut attempts = self.attempts.lock().unwrap();
        match attempts.get(client) {
            Some((count, since)) if *count >= LOGIN_MAX_ATTEMPTS => {
                if now.duration_since(*since) < LOGIN_WINDOW {
                    Err(RateLimited)
                } else {
                    attempts.remove(client);
                    Ok(())
                }
            }
            Some((_, since)) if now.duration_since(*since) >= LOGIN_WINDOW => {
                attempts.remove(client);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn record_failure_at(&self, client: &str, now: Instant) {
        let mut attempts = self.attempts.lock().unwrap();
        attempts.retain(|_, (_, since)| now.duration_since(*since) < LOGIN_WINDOW);
        if attempts.len() >= MAX_TRACKED_CLIENTS && !attempts.contains_key(client) {
            if let Some(oldest) = attempts
                .iter()
                .min_by_key(|(_, (_, since))| *since)
                .map(|(key, _)| key.clone())
            {
                attempts.remove(&oldest);
            }
        }
        let entry = attempts.entry(client.to_string()).or_insert((0, now));
        if now.duration_since(entry.1) >= LOGIN_WINDOW {
            *entry = (0, now);
        }
        entry.0 = entry.0.saturating_add(1);
    }
}

// Cloudflare sits in front of Traefik, so the peer and the trailing X-Forwarded-For entry are both
// Cloudflare edge IPs that rotate per request. CF-Connecting-IP carries the real client.
// shortcut: assumes traffic arrives through Cloudflare; a direct-to-origin client can rotate the
// key, so this limiter is defense in depth rather than the only control.
fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    headers
        .get(HeaderName::from_static(CF_CONNECTING_IP_HEADER))
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            headers
                .get(HeaderName::from_static(FORWARDED_FOR_HEADER))
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(',').next())
                .map(str::trim)
                .filter(|first| !first.is_empty())
                .map(str::to_string)
        })
        .or_else(|| peer.map(|addr| addr.ip().to_string()))
        .unwrap_or_else(|| UNKNOWN_CLIENT.to_string())
}

fn dummy_hash() -> &'static str {
    DUMMY_HASH
}

pub async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    for (name, value) in SECURITY_HEADERS {
        response.headers_mut().insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
    response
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

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

#[async_trait]
impl AuthnBackend for AuthBackend {
    type User = User;
    type Credentials = Credentials;
    type Error = AuthError;

    async fn authenticate(
        &self,
        creds: Self::Credentials,
    ) -> Result<Option<Self::User>, Self::Error> {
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
            None => {
                verify_password(&creds.password, dummy_hash());
                Ok(None)
            }
            Some(user) => {
                let valid = verify_password(&creds.password, &user.password_hash);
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

#[derive(Serialize)]
struct LoginError {
    error: &'static str,
}

async fn login(
    mut auth_session: AuthSession,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> Response {
    let limiter = auth_session.backend.limiter.clone();
    let client = client_ip(&headers, connect_info.map(|ConnectInfo(addr)| addr));
    let limited = limiter.check(&client).is_err();

    let credentials = Credentials {
        username: request.username,
        password: request.password,
    };
    match auth_session.authenticate(credentials).await {
        // Correct credentials always succeed. Otherwise an attacker could lock the owner out of
        // their own dashboard with 5 failed attempts, and the only recovery is a container restart.
        Ok(Some(user)) => {
            if auth_session.login(&user).await.is_ok() {
                limiter.clear(&client);
                return StatusCode::OK.into_response();
            }
            tracing::error!("session login failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(LoginError {
                    error: LOGIN_FAILED,
                }),
            )
                .into_response()
        }
        Ok(None) if limited => {
            limiter.record_failure(&client);
            (
                StatusCode::TOO_MANY_REQUESTS,
                Json(LoginError {
                    error: RATE_LIMITED,
                }),
            )
                .into_response()
        }
        Ok(None) => {
            limiter.record_failure(&client);
            (
                StatusCode::UNAUTHORIZED,
                Json(LoginError {
                    error: INVALID_CREDENTIALS,
                }),
            )
                .into_response()
        }
        Err(err) => {
            tracing::error!(error = %err, "authentication backend error");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(LoginError {
                    error: LOGIN_FAILED,
                }),
            )
                .into_response()
        }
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
        .layer(axum::middleware::from_fn(security_headers))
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

    #[test]
    fn login_limiter_blocks_after_max_attempts() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..LOGIN_MAX_ATTEMPTS {
            assert_eq!(limiter.check_at("1.2.3.4", start), Ok(()));
            limiter.record_failure_at("1.2.3.4", start);
        }
        assert_eq!(limiter.check_at("1.2.3.4", start), Err(RateLimited));
        assert_eq!(limiter.check_at("5.6.7.8", start), Ok(()));
    }

    #[test]
    fn login_limiter_clears_on_success() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..LOGIN_MAX_ATTEMPTS {
            limiter.record_failure_at("1.2.3.4", start);
        }
        assert_eq!(limiter.check_at("1.2.3.4", start), Err(RateLimited));
        limiter.clear("1.2.3.4");
        assert_eq!(limiter.check_at("1.2.3.4", start), Ok(()));
    }

    #[test]
    fn login_limiter_window_expires() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..LOGIN_MAX_ATTEMPTS {
            limiter.record_failure_at("1.2.3.4", start);
        }
        let later = start + LOGIN_WINDOW - Duration::from_secs(1);
        assert_eq!(limiter.check_at("1.2.3.4", later), Err(RateLimited));
        let expired = start + LOGIN_WINDOW;
        assert_eq!(limiter.check_at("1.2.3.4", expired), Ok(()));
    }

    #[test]
    fn client_ip_prefers_cloudflare_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static(FORWARDED_FOR_HEADER),
            HeaderValue::from_static("203.0.113.7, 172.70.1.1"),
        );
        headers.insert(
            HeaderName::from_static(CF_CONNECTING_IP_HEADER),
            HeaderValue::from_static("198.51.100.4"),
        );
        let peer: SocketAddr = "10.0.0.9:5000".parse().unwrap();
        assert_eq!(client_ip(&headers, Some(peer)), "198.51.100.4");
    }

    #[test]
    fn client_ip_uses_first_forwarded_hop_when_cloudflare_header_absent() {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static(FORWARDED_FOR_HEADER),
            HeaderValue::from_static("203.0.113.7, 172.70.1.1"),
        );
        let peer: SocketAddr = "10.0.0.9:5000".parse().unwrap();
        assert_eq!(client_ip(&headers, Some(peer)), "203.0.113.7");
    }

    #[test]
    fn client_ip_falls_back_to_peer() {
        let headers = HeaderMap::new();
        let peer: SocketAddr = "10.0.0.9:5000".parse().unwrap();
        assert_eq!(client_ip(&headers, Some(peer)), "10.0.0.9");

        let mut blank = HeaderMap::new();
        blank.insert(
            HeaderName::from_static(FORWARDED_FOR_HEADER),
            HeaderValue::from_static("  "),
        );
        assert_eq!(client_ip(&blank, None), UNKNOWN_CLIENT);
    }

    #[test]
    fn dummy_hash_rejects_any_password() {
        assert!(PasswordHash::new(dummy_hash()).is_ok());
        assert!(!verify_password("", dummy_hash()));
        assert!(!verify_password("secret", dummy_hash()));
    }

    #[test]
    fn csp_keeps_every_origin_first_party() {
        assert!(CONTENT_SECURITY_POLICY.contains("default-src 'self'"));
        assert!(CONTENT_SECURITY_POLICY.contains("frame-ancestors 'none'"));
        assert!(!CONTENT_SECURITY_POLICY.contains("http:"));
        assert!(!CONTENT_SECURITY_POLICY.contains("https:"));
        for (name, value) in SECURITY_HEADERS {
            assert!(HeaderName::from_static(name).as_str() == name);
            assert!(HeaderValue::from_static(value).to_str().is_ok());
        }
    }
}
