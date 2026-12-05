use std::path::PathBuf;

pub const TOOLSETS: [&str; 10] = [
    "core",
    "workflow",
    "helpers",
    "users",
    "automation",
    "documents",
    "mail",
    "sharing",
    "system",
    "search",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Stdio,
    Http,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub base_url: String,
    pub admin_token: String,
    pub api_version: String,
    pub transport: Transport,
    pub port: Option<u16>,
    pub embeddings_enabled: bool,
    pub allowed_origins: Vec<String>,
    pub allowed_hosts: Vec<String>,
    pub oauth_enabled: bool,
    pub toolsets: Vec<String>,
    pub read_only: bool,
    pub disabled_tools: Vec<String>,
    pub timeout_ms: u64,
    pub max_retries: u32,
    pub warnings: Vec<String>,
}

pub fn csv(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn flag(value: Option<&str>) -> bool {
    matches!(
        value.unwrap_or("").to_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

pub fn non_negative_int(value: Option<&str>, fallback: f64) -> f64 {
    let raw = value.unwrap_or("").trim();
    if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
        raw.parse::<f64>().unwrap_or(fallback)
    } else {
        fallback
    }
}

pub fn parse_int(value: &str) -> Option<i64> {
    let s = value.trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let n: i64 = digits.parse().unwrap_or(i64::MAX);
    Some(if neg { -n } else { n })
}

fn api_version_from(value: Option<&str>) -> String {
    let raw = value.unwrap_or("9").trim();
    if matches!(raw.to_lowercase().as_str(), "none" | "off" | "auto") {
        String::new()
    } else {
        raw.to_string()
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let non_empty = |k: &str| get(k).filter(|v| !v.is_empty());
        let base_url = non_empty("PAPERLESS_URL")
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_string();
        let admin_token = non_empty("PAPERLESS_TOKEN").unwrap_or_default();
        if base_url.is_empty() || admin_token.is_empty() {
            return Err(
                "PAPERLESS_URL and PAPERLESS_TOKEN environment variables are required".into(),
            );
        }
        let names: Vec<String> = csv(get("PAPERLESS_TOOLSETS").as_deref())
            .iter()
            .map(|s| s.to_lowercase())
            .collect();
        let toolsets = if names.is_empty() {
            TOOLSETS.iter().map(|s| s.to_string()).collect()
        } else {
            let unknown: Vec<&String> = names
                .iter()
                .filter(|n| !TOOLSETS.contains(&n.as_str()))
                .collect();
            if !unknown.is_empty() {
                return Err(format!(
                    "Unknown PAPERLESS_TOOLSETS: {}. Valid toolsets: {}",
                    unknown
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    TOOLSETS.join(", ")
                ));
            }
            names
        };
        let timeout = non_negative_int(get("PAPERLESS_TIMEOUT_MS").as_deref(), 60000.0);
        let embeddings_enabled = flag(get("EMBEDDINGS_ENABLED").as_deref());
        let mut warnings = Vec::new();
        if non_empty("PAPERLESS_TOOLSETS").is_some()
            && toolsets.iter().any(|t| t == "search")
            && !embeddings_enabled
        {
            warnings.push(
                "PAPERLESS_TOOLSETS includes search, but search tools need EMBEDDINGS_ENABLED=true"
                    .to_string(),
            );
        }
        let port_raw = non_empty("PORT").unwrap_or_else(|| "3001".into());
        Ok(Self {
            base_url,
            admin_token,
            api_version: api_version_from(get("PAPERLESS_API_VERSION").as_deref()),
            transport: if get("MCP_TRANSPORT").as_deref() == Some("http") {
                Transport::Http
            } else {
                Transport::Stdio
            },
            port: parse_int(&port_raw).and_then(|p| u16::try_from(p).ok()),
            embeddings_enabled,
            allowed_origins: csv(get("MCP_ALLOWED_ORIGINS").as_deref()),
            allowed_hosts: csv(get("MCP_ALLOWED_HOSTS").as_deref()),
            oauth_enabled: !get("MCP_OAUTH_ISSUER")
                .unwrap_or_default()
                .trim()
                .is_empty(),
            toolsets,
            read_only: flag(get("PAPERLESS_READ_ONLY").as_deref()),
            disabled_tools: csv(get("PAPERLESS_DISABLED_TOOLS").as_deref()),
            timeout_ms: if timeout > 2147483647.0 {
                60000
            } else {
                timeout as u64
            },
            max_retries: non_negative_int(get("PAPERLESS_MAX_RETRIES").as_deref(), 2.0).min(10.0)
                as u32,
            warnings,
        })
    }

    pub fn has_toolset(&self, name: &str) -> bool {
        self.toolsets.iter().any(|t| t == name)
    }

    pub fn is_http(&self) -> bool {
        self.transport == Transport::Http
    }
}

pub fn data_dir(get: impl Fn(&str) -> Option<String>) -> PathBuf {
    match get("PAPERLESS_MCP_DATA").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => home_dir().join(".paperless-mcp"),
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    const BASE: [(&str, &str); 2] = [
        ("PAPERLESS_URL", "http://localhost:8000/"),
        ("PAPERLESS_TOKEN", "t"),
    ];

    fn with(extra: &[(&'static str, &'static str)]) -> Result<Config, String> {
        let mut v = BASE.to_vec();
        v.extend_from_slice(extra);
        load(&v)
    }

    #[test]
    fn requires_url_and_token() {
        let e = load(&[("PAPERLESS_URL", "http://x")]).unwrap_err();
        assert_eq!(
            e,
            "PAPERLESS_URL and PAPERLESS_TOKEN environment variables are required"
        );
        assert!(load(&[("PAPERLESS_TOKEN", "t")]).is_err());
    }

    #[test]
    fn defaults() {
        let c = with(&[]).unwrap();
        assert_eq!(c.transport, Transport::Stdio);
        assert_eq!(c.port, Some(3001));
        assert!(!c.embeddings_enabled);
        assert_eq!(c.base_url, "http://localhost:8000");
        assert_eq!(c.api_version, "9");
        assert_eq!(c.timeout_ms, 60000);
        assert_eq!(c.max_retries, 2);
        assert_eq!(c.toolsets.len(), 10);
        assert!(!c.read_only && !c.oauth_enabled);
    }

    #[test]
    fn parses_lists_and_flags() {
        let c = with(&[
            (
                "MCP_ALLOWED_ORIGINS",
                "https://a.example, https://b.example,,",
            ),
            ("MCP_ALLOWED_HOSTS", " h1 ,h2"),
        ])
        .unwrap();
        assert_eq!(
            c.allowed_origins,
            ["https://a.example", "https://b.example"]
        );
        assert_eq!(c.allowed_hosts, ["h1", "h2"]);
        let c = with(&[
            ("MCP_TRANSPORT", "http"),
            ("PORT", "4000"),
            ("EMBEDDINGS_ENABLED", "TRUE"),
            ("MCP_OAUTH_ISSUER", " https://idp "),
        ])
        .unwrap();
        assert_eq!(c.transport, Transport::Http);
        assert_eq!(c.port, Some(4000));
        assert!(c.embeddings_enabled && c.oauth_enabled);
    }

    #[test]
    fn api_version_accepts_none_off_auto() {
        for v in ["none", "OFF", " auto "] {
            assert_eq!(
                with(&[("PAPERLESS_API_VERSION", v)]).unwrap().api_version,
                ""
            );
        }
        assert_eq!(
            with(&[("PAPERLESS_API_VERSION", " 10 ")])
                .unwrap()
                .api_version,
            "10"
        );
    }

    #[test]
    fn timeout_and_retries_fall_back_on_invalid_values() {
        let c = with(&[
            ("PAPERLESS_TIMEOUT_MS", "1500"),
            ("PAPERLESS_MAX_RETRIES", "5"),
        ])
        .unwrap();
        assert_eq!((c.timeout_ms, c.max_retries), (1500, 5));
        let c = with(&[
            ("PAPERLESS_TIMEOUT_MS", "abc"),
            ("PAPERLESS_MAX_RETRIES", "-1"),
        ])
        .unwrap();
        assert_eq!((c.timeout_ms, c.max_retries), (60000, 2));
        let c = with(&[("PAPERLESS_TIMEOUT_MS", "0")]).unwrap();
        assert_eq!(c.timeout_ms, 0);
        let c = with(&[
            ("PAPERLESS_TIMEOUT_MS", "99999999999"),
            ("PAPERLESS_MAX_RETRIES", "99"),
        ])
        .unwrap();
        assert_eq!((c.timeout_ms, c.max_retries), (60000, 10));
    }

    #[test]
    fn toolsets_are_validated_and_lowercased() {
        let c = with(&[("PAPERLESS_TOOLSETS", "Core, mail")]).unwrap();
        assert_eq!(c.toolsets, ["core", "mail"]);
        let e = with(&[("PAPERLESS_TOOLSETS", "core,bogus,nope")]).unwrap_err();
        assert_eq!(
            e,
            "Unknown PAPERLESS_TOOLSETS: bogus, nope. Valid toolsets: core, workflow, helpers, users, automation, documents, mail, sharing, system, search"
        );
    }

    #[test]
    fn warns_when_search_is_selected_without_embeddings() {
        let c = with(&[("PAPERLESS_TOOLSETS", "core,search")]).unwrap();
        assert_eq!(c.warnings.len(), 1);
        assert!(with(&[]).unwrap().warnings.is_empty());
        assert!(with(&[
            ("PAPERLESS_TOOLSETS", "core,search"),
            ("EMBEDDINGS_ENABLED", "1")
        ])
        .unwrap()
        .warnings
        .is_empty());
    }

    #[test]
    fn parse_int_follows_javascript() {
        assert_eq!(parse_int("3001"), Some(3001));
        assert_eq!(parse_int("12abc"), Some(12));
        assert_eq!(parse_int("abc"), None);
        assert_eq!(parse_int(" -5"), Some(-5));
    }
}
