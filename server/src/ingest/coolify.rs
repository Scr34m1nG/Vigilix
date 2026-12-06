use rusqlite::params;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::db::Db;

const API_PATH: &str = "/api/v1";
const CLIENT_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteApp {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Deserialize)]
struct CoolifyApp {
    #[serde(default)]
    uuid: String,
    name: Option<String>,
    fqdn: Option<String>,
}

#[derive(Deserialize)]
struct LogsResponse {
    #[serde(default)]
    logs: String,
}

pub struct CoolifyClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

impl CoolifyClient {
    pub fn new(base_url: &str, token: &str) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(CLIENT_TIMEOUT_SECS))
                .build()
                .expect("static client config"),
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.to_string(),
        }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> reqwest::Result<T> {
        self.http
            .get(format!("{}{API_PATH}{path}", self.base_url))
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }

    pub async fn applications(&self) -> reqwest::Result<Vec<RemoteApp>> {
        let apps: Vec<CoolifyApp> = self.get_json("/applications").await?;
        Ok(apps.into_iter().filter_map(remote_app).collect())
    }

    pub async fn application_logs(&self, uuid: &str, lines: u32) -> reqwest::Result<String> {
        let response: LogsResponse = self
            .get_json(&format!(
                "/applications/{uuid}/logs?lines={lines}&show_timestamps=true"
            ))
            .await?;
        Ok(response.logs)
    }
}

fn remote_app(app: CoolifyApp) -> Option<RemoteApp> {
    if app.uuid.trim().is_empty() {
        return None;
    }
    let name = app
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| app.uuid.clone());
    let url = app
        .fqdn
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .find(|domain| !domain.is_empty())
        .map(normalize_url)
        .unwrap_or_default();
    Some(RemoteApp {
        id: app.uuid,
        name,
        url,
    })
}

fn normalize_url(domain: &str) -> String {
    if domain.contains("://") {
        domain.to_string()
    } else {
        format!("https://{domain}")
    }
}

pub fn upsert_apps(db: &Db, apps: &[RemoteApp], now: i64) -> rusqlite::Result<()> {
    db.with(|conn| {
        let tx = conn.unchecked_transaction()?;
        for app in apps {
            tx.execute(
                "INSERT INTO apps (id, name, url, enabled, created_at) VALUES (?1, ?2, ?3, 1, ?4)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, url = excluded.url",
                params![app.id, app.name, app.url, now],
            )?;
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let db = Db::open(":memory:").unwrap();
        db.migrate().unwrap();
        db
    }

    fn app(id: &str, name: Option<&str>, fqdn: Option<&str>) -> CoolifyApp {
        CoolifyApp {
            uuid: id.to_string(),
            name: name.map(str::to_string),
            fqdn: fqdn.map(str::to_string),
        }
    }

    #[test]
    fn maps_fqdn_list_to_first_url() {
        let mapped = remote_app(app("u1", Some("site"), Some(" https://a.com , https://b.com ")))
            .unwrap();
        assert_eq!(mapped.id, "u1");
        assert_eq!(mapped.name, "site");
        assert_eq!(mapped.url, "https://a.com");
    }

    #[test]
    fn prepends_scheme_to_bare_domain() {
        let mapped = remote_app(app("u1", None, Some("a.com"))).unwrap();
        assert_eq!(mapped.name, "u1");
        assert_eq!(mapped.url, "https://a.com");
    }

    #[test]
    fn missing_fqdn_yields_empty_url() {
        assert_eq!(remote_app(app("u1", None, None)).unwrap().url, "");
    }

    #[test]
    fn empty_uuid_is_dropped() {
        assert!(remote_app(app("", None, None)).is_none());
    }

    #[test]
    fn upsert_inserts_updates_and_never_deletes() {
        let db = db();
        let now = 1000;
        upsert_apps(
            &db,
            &[
                RemoteApp {
                    id: "u1".into(),
                    name: "old".into(),
                    url: "https://old.com".into(),
                },
                RemoteApp {
                    id: "u2".into(),
                    name: "kept".into(),
                    url: "".into(),
                },
            ],
            now,
        )
        .unwrap();
        db.with(|conn| {
            conn.execute("UPDATE apps SET enabled = 0 WHERE id = 'u1'", [])
        })
        .unwrap();

        upsert_apps(
            &db,
            &[
                RemoteApp {
                    id: "u1".into(),
                    name: "new".into(),
                    url: "https://new.com".into(),
                },
                RemoteApp {
                    id: "u3".into(),
                    name: "added".into(),
                    url: "https://u3.com".into(),
                },
            ],
            now + 1,
        )
        .unwrap();

        let rows: Vec<(String, String, String, i64)> = db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, name, url, enabled FROM apps ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        });
        assert_eq!(
            rows,
            vec![
                ("u1".into(), "new".into(), "https://new.com".into(), 0),
                ("u2".into(), "kept".into(), "".into(), 1),
                ("u3".into(), "added".into(), "https://u3.com".into(), 1),
            ]
        );
    }
}
