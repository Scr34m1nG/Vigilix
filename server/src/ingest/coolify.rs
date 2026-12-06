use rusqlite::params;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::db::Db;

const API_PATH: &str = "/api/v1";
const CLIENT_TIMEOUT_SECS: u64 = 30;

pub const KIND_APP: &str = "app";
pub const KIND_SERVICE: &str = "service";
pub const KIND_SELF: &str = "self";
pub const SELF_APP_ID: &str = "coolify-self";
pub const SELF_APP_NAME: &str = "coolify";

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteApp {
    pub id: String,
    pub name: String,
    pub url: String,
    pub kind: &'static str,
}

#[derive(Deserialize)]
struct CoolifyApp {
    #[serde(default)]
    uuid: String,
    name: Option<String>,
    fqdn: Option<String>,
    #[serde(default)]
    docker_compose_domains: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct CoolifyService {
    #[serde(default)]
    uuid: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct CoolifyServiceDetail {
    #[serde(default)]
    applications: Vec<CoolifyServiceContainer>,
}

#[derive(Deserialize)]
struct CoolifyServiceContainer {
    #[serde(default)]
    uuid: String,
    name: Option<String>,
    fqdn: Option<String>,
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

    pub async fn services(&self) -> reqwest::Result<Vec<RemoteApp>> {
        let services: Vec<CoolifyService> = self.get_json("/services").await?;
        let mut targets = Vec::new();
        for service in services {
            if service.uuid.trim().is_empty() {
                continue;
            }
            // One unreachable service detail must not hide the rest of the fleet.
            let detail: CoolifyServiceDetail = match self.get_json(&format!("/services/{}", service.uuid)).await {
                Ok(detail) => detail,
                Err(err) => {
                    tracing::warn!(uuid = %service.uuid, error = %err, "coolify service detail failed");
                    continue;
                }
            };
            let service_name = service.name.filter(|name| !name.trim().is_empty());
            targets.extend(
                detail
                    .applications
                    .into_iter()
                    .filter_map(|container| service_container(container, service_name.as_deref())),
            );
        }
        Ok(targets)
    }
}

// A service container with no domain can never receive logged traffic, so it is not a target.
fn service_container(container: CoolifyServiceContainer, service_name: Option<&str>) -> Option<RemoteApp> {
    if container.uuid.trim().is_empty() {
        return None;
    }
    let url = first_fqdn_url(container.fqdn.as_deref())?;
    let name = container
        .name
        .filter(|name| !name.trim().is_empty())
        .or_else(|| service_name.map(str::to_owned))
        .unwrap_or_else(|| container.uuid.clone());
    Some(RemoteApp {
        id: container.uuid,
        name,
        url,
        kind: KIND_SERVICE,
    })
}

pub fn self_app(coolify_url: &str) -> RemoteApp {
    RemoteApp {
        id: SELF_APP_ID.to_string(),
        name: SELF_APP_NAME.to_string(),
        url: coolify_url.trim_end_matches('/').to_string(),
        kind: KIND_SELF,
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
    let url = first_fqdn_url(app.fqdn.as_deref())
        .or_else(|| compose_domain(&app.docker_compose_domains).map(|domain| normalize_url(&domain)))
        .unwrap_or_default();
    Some(RemoteApp {
        id: app.uuid,
        name,
        url,
        kind: KIND_APP,
    })
}

fn first_fqdn_url(fqdn: Option<&str>) -> Option<String> {
    let domain = fqdn?
        .split(',')
        .map(str::trim)
        .find(|domain| !domain.is_empty())?;
    Some(normalize_url(domain))
}

fn compose_domain(domains: &Option<serde_json::Value>) -> Option<String> {
    let raw = domains.as_ref()?;
    let parsed = match raw {
        serde_json::Value::String(text) => serde_json::from_str(text).ok()?,
        other => other.clone(),
    };
    let object = parsed.as_object()?;
    object.values().find_map(|entry| {
        entry
            .get("domain")
            .and_then(|domain| domain.as_str())
            .map(str::trim)
            .filter(|domain| !domain.is_empty())
            .map(str::to_owned)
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
            // enabled is user intent, so only name/url/kind follow Coolify on conflict.
            tx.execute(
                "INSERT INTO apps (id, name, url, enabled, kind, created_at) VALUES (?1, ?2, ?3, 1, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, url = excluded.url, kind = excluded.kind",
                params![app.id, app.name, app.url, app.kind, now],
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
            docker_compose_domains: None,
        }
    }

    fn compose_app(id: &str, name: &str, domains: serde_json::Value) -> CoolifyApp {
        CoolifyApp {
            uuid: id.to_string(),
            name: Some(name.to_string()),
            fqdn: None,
            docker_compose_domains: Some(domains),
        }
    }

    fn container(id: &str, name: Option<&str>, fqdn: Option<&str>) -> CoolifyServiceContainer {
        CoolifyServiceContainer {
            uuid: id.to_string(),
            name: name.map(str::to_string),
            fqdn: fqdn.map(str::to_string),
        }
    }

    fn remote(id: &str, name: &str, url: &str, kind: &'static str) -> RemoteApp {
        RemoteApp {
            id: id.into(),
            name: name.into(),
            url: url.into(),
            kind,
        }
    }

    #[test]
    fn falls_back_to_compose_domain_when_fqdn_missing() {
        let mapped = compose_app(
            "u1",
            "web",
            serde_json::json!({"web": {"domain": "https://jevbeez.hityo.cloud"}}),
        );
        assert_eq!(
            remote_app(mapped).unwrap().url,
            "https://jevbeez.hityo.cloud"
        );
    }

    #[test]
    fn parses_compose_domain_encoded_as_json_string() {
        let mapped = compose_app(
            "u1",
            "web",
            serde_json::Value::String(
                "{\"web\":{\"domain\":\"https:\\/\\/jevbeez.hityo.cloud\"}}".into(),
            ),
        );
        assert_eq!(
            remote_app(mapped).unwrap().url,
            "https://jevbeez.hityo.cloud"
        );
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
    fn service_container_with_fqdn_is_a_service_target() {
        let mapped = service_container(container("s1", Some("couchdb"), Some("sync.hityo.cloud")), None).unwrap();
        assert_eq!(mapped.id, "s1");
        assert_eq!(mapped.name, "couchdb");
        assert_eq!(mapped.url, "https://sync.hityo.cloud");
        assert_eq!(mapped.kind, KIND_SERVICE);
    }

    #[test]
    fn service_container_takes_first_of_comma_separated_fqdn() {
        let mapped = service_container(container("s1", Some("web"), Some("a.com, b.com")), None).unwrap();
        assert_eq!(mapped.url, "https://a.com");
    }

    #[test]
    fn service_container_without_fqdn_is_skipped() {
        assert!(service_container(container("s1", Some("beszel-agent"), None), None).is_none());
        assert!(service_container(container("s1", Some("blank"), Some(" , ")), None).is_none());
        assert!(service_container(container("", Some("x"), Some("a.com")), None).is_none());
    }

    #[test]
    fn service_container_falls_back_to_service_name() {
        let mapped = service_container(container("s1", None, Some("omni.hityo.cloud")), Some("omniroute")).unwrap();
        assert_eq!(mapped.name, "omniroute");
    }

    #[test]
    fn self_app_uses_configured_coolify_url() {
        let target = self_app("https://coolify.hityo.cloud/");
        assert_eq!(target.id, SELF_APP_ID);
        assert_eq!(target.name, SELF_APP_NAME);
        assert_eq!(target.url, "https://coolify.hityo.cloud");
        assert_eq!(target.kind, KIND_SELF);
    }

    #[test]
    fn applications_are_kind_app() {
        assert_eq!(remote_app(app("u1", None, Some("a.com"))).unwrap().kind, KIND_APP);
    }

    #[test]
    fn upsert_inserts_updates_and_never_deletes() {
        let db = db();
        let now = 1000;
        upsert_apps(
            &db,
            &[
                remote("u1", "old", "https://old.com", KIND_APP),
                remote("u2", "kept", "", KIND_APP),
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
                remote("u1", "new", "https://new.com", KIND_SERVICE),
                remote("u3", "added", "https://u3.com", KIND_APP),
            ],
            now + 1,
        )
        .unwrap();

        let rows: Vec<(String, String, String, i64, String)> = db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, name, url, enabled, kind FROM apps ORDER BY id")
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
                ("u1".into(), "new".into(), "https://new.com".into(), 0, KIND_SERVICE.into()),
                ("u2".into(), "kept".into(), "".into(), 1, KIND_APP.into()),
                ("u3".into(), "added".into(), "https://u3.com".into(), 1, KIND_APP.into()),
            ]
        );
    }

    #[test]
    fn upsert_inserts_service_without_clobbering_user_enabled_flag() {
        let db = db();
        upsert_apps(&db, &[remote("u1", "omni", "https://omni.example", KIND_APP)], 1).unwrap();
        db.with(|conn| conn.execute("UPDATE apps SET enabled = 0 WHERE id = 'u1'", []))
            .unwrap();

        upsert_apps(&db, &[remote("s1", "omnichannel", "https://omni.example", KIND_SERVICE)], 2)
            .unwrap();

        let rows: Vec<(String, String, i64, String)> = db.with(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, name, enabled, kind FROM apps ORDER BY id")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        });
        assert_eq!(
            rows,
            vec![
                ("s1".into(), "omnichannel".into(), 1, KIND_SERVICE.into()),
                ("u1".into(), "omni".into(), 0, KIND_APP.into()),
            ]
        );
    }
}
