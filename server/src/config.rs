use std::path::PathBuf;

const COOLIFY_URL_ENV: &str = "VIGILIX_COOLIFY_URL";
const COOLIFY_TOKEN_ENV: &str = "VIGILIX_COOLIFY_TOKEN";
const USER_ENV: &str = "VIGILIX_USER";
const PASSWORD_ENV: &str = "VIGILIX_PASSWORD";
const DB_PATH_ENV: &str = "VIGILIX_DB_PATH";
const BIND_ADDR_ENV: &str = "VIGILIX_BIND_ADDR";
const WEB_DIR_ENV: &str = "VIGILIX_WEB_DIR";
const POLL_INTERVAL_ENV: &str = "VIGILIX_POLL_INTERVAL_SECS";
const ACCESS_LOG_PATH_ENV: &str = "VIGILIX_ACCESS_LOG_PATH";

const DEFAULT_WEB_DIR: &str = "web/build";
const DEFAULT_POLL_INTERVAL_SECS: u64 = 60;

#[derive(Debug, Clone)]
pub struct Config {
    pub coolify_url: String,
    pub coolify_token: String,
    pub db_path: String,
    pub bind_addr: String,
    pub web_dir: PathBuf,
    pub poll_interval_secs: u64,
    pub access_log_path: Option<PathBuf>,
    pub admin: Option<(String, String)>,
}

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    Missing(&'static str),
    Invalid { var: &'static str, reason: &'static str },
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Missing(var) => write!(f, "missing required env var {var}"),
            ConfigError::Invalid { var, reason } => write!(f, "invalid value for {var}: {reason}"),
        }
    }
}

impl std::error::Error for ConfigError {}

type Result<T> = std::result::Result<T, ConfigError>;

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::load(|var| std::env::var(var).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let required = |var: &'static str| {
            get(var)
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::Missing(var))
        };

        let coolify_url = required(COOLIFY_URL_ENV)?;
        let coolify_token = required(COOLIFY_TOKEN_ENV)?;
        let db_path = required(DB_PATH_ENV)?;
        let bind_addr = required(BIND_ADDR_ENV)?;

        let web_dir = get(WEB_DIR_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_WEB_DIR));

        let poll_interval_secs = match get(POLL_INTERVAL_ENV) {
            Some(raw) => raw.parse().map_err(|_| ConfigError::Invalid {
                var: POLL_INTERVAL_ENV,
                reason: "must be an integer number of seconds",
            })?,
            None => DEFAULT_POLL_INTERVAL_SECS,
        };

        let access_log_path = get(ACCESS_LOG_PATH_ENV)
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);

        let admin = match (get(USER_ENV), get(PASSWORD_ENV)) {
            (Some(user), Some(password)) => Some((user, password)),
            (None, None) => None,
            _ => {
                return Err(ConfigError::Invalid {
                    var: USER_ENV,
                    reason: "VIGILIX_USER and VIGILIX_PASSWORD must be set together",
                })
            }
        };

        Ok(Self {
            coolify_url,
            coolify_token,
            db_path,
            bind_addr,
            web_dir,
            poll_interval_secs,
            access_log_path,
            admin,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_map<'a>(entries: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        let map: HashMap<&str, String> = entries
            .iter()
            .map(|(k, v)| (*k, v.to_string()))
            .collect();
        move |key| map.get(key).cloned()
    }

    fn required_entries() -> Vec<(&'static str, &'static str)> {
        vec![
            (COOLIFY_URL_ENV, "https://coolify.example.com"),
            (COOLIFY_TOKEN_ENV, "token"),
            (DB_PATH_ENV, "data/vigilix.db"),
            (BIND_ADDR_ENV, "0.0.0.0:8080"),
        ]
    }

    #[test]
    fn missing_required_var_is_error() {
        let err = Config::load(|var| {
            if var == DB_PATH_ENV {
                Some("data/vigilix.db".to_string())
            } else {
                None
            }
        })
        .unwrap_err();
        assert_eq!(err, ConfigError::Missing(COOLIFY_URL_ENV));
        assert_eq!(err.to_string(), format!("missing required env var {COOLIFY_URL_ENV}"));
    }

    #[test]
    fn blank_required_var_is_error() {
        let mut entries = required_entries();
        entries[0].1 = "   ";
        let err = Config::load(env_map(&entries)).unwrap_err();
        assert_eq!(err, ConfigError::Missing(COOLIFY_URL_ENV));
    }

    #[test]
    fn valid_config_parses_with_defaults() {
        let config = Config::load(env_map(&required_entries())).unwrap();
        assert_eq!(config.coolify_url, "https://coolify.example.com");
        assert_eq!(config.web_dir, PathBuf::from(DEFAULT_WEB_DIR));
        assert_eq!(config.poll_interval_secs, DEFAULT_POLL_INTERVAL_SECS);
        assert!(config.admin.is_none());
    }

    #[test]
    fn optional_vars_parse() {
        let mut entries = required_entries();
        entries.push((WEB_DIR_ENV, "/srv/vigilix/web"));
        entries.push((POLL_INTERVAL_ENV, "30"));
        entries.push((USER_ENV, "admin"));
        entries.push((PASSWORD_ENV, "secret"));
        let config = Config::load(env_map(&entries)).unwrap();
        assert_eq!(config.poll_interval_secs, 30);
        assert_eq!(config.web_dir, PathBuf::from("/srv/vigilix/web"));
        assert_eq!(
            config.admin.as_ref().map(|(u, p)| (u.as_str(), p.as_str())),
            Some(("admin", "secret"))
        );
    }

    #[test]
    fn invalid_poll_interval_is_error() {
        let mut entries = required_entries();
        entries.push((POLL_INTERVAL_ENV, "soon"));
        let err = Config::load(env_map(&entries)).unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { .. }));
    }

    #[test]
    fn partial_admin_credentials_are_error() {
        let mut entries = required_entries();
        entries.push((USER_ENV, "admin"));
        let err = Config::load(env_map(&entries)).unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { .. }));
    }
}
