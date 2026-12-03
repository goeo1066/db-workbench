use crate::{CoreError, CoreResult, jdbc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretPolicy {
    #[default]
    Never,
    UntilExit,
    OsStore,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverJar {
    pub path: PathBuf,
    pub sha256: String,
    /// Original path used to derive an existing credential key. Never a file to load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_path: Option<PathBuf>,
}
impl DriverJar {
    pub fn register(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path = path
            .as_ref()
            .canonicalize()
            .map_err(|_| validation("Driver JAR is not readable"))?;
        if path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("jar"))
        {
            return Err(validation("Select a JDBC .jar file"));
        }
        let mut file = File::open(&path).map_err(|_| validation("Driver JAR is not readable"))?;
        let size = file
            .metadata()
            .map_err(|_| validation("Cannot inspect driver JAR"))?
            .len();
        if !(4..=256 * 1024 * 1024).contains(&size) {
            return Err(validation("Driver JAR must be between 4 bytes and 256 MiB"));
        }
        let mut prefix = [0; 4];
        file.read_exact(&mut prefix)
            .map_err(|_| validation("Cannot read driver JAR"))?;
        if prefix != [b'P', b'K', 3, 4] {
            return Err(validation("Driver file is not a JAR/ZIP archive"));
        }
        let mut hash = Sha256::new();
        hash.update(prefix);
        let mut buffer = [0_u8; 65536];
        loop {
            let count = file
                .read(&mut buffer)
                .map_err(|_| validation("Cannot hash driver JAR"))?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        Ok(Self {
            path,
            sha256: format!("{:x}", hash.finalize()),
            credential_path: None,
        })
    }
    pub fn verify(&self) -> CoreResult<()> {
        if Self::register(&self.path)?.sha256 != self.sha256 {
            return Err(validation(
                "Driver JAR changed since registration. Register it again before connecting.",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub jdbc_url: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_id: Option<String>,
    #[serde(default)]
    pub driver_revision: u64,
    pub driver_class: String,
    pub driver_jars: Vec<DriverJar>,
    pub public_properties: BTreeMap<String, String>,
    pub secret_policy: SecretPolicy,
    pub connect_timeout_secs: u64,
    pub query_timeout_secs: u64,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: "New connection".into(),
            jdbc_url: "jdbc:postgresql://localhost:5432/postgres".into(),
            username: "postgres".into(),
            driver_id: None,
            driver_revision: 0,
            driver_class: "org.postgresql.Driver".into(),
            driver_jars: vec![],
            public_properties: BTreeMap::from([("sslmode".into(), "verify-full".into())]),
            secret_policy: SecretPolicy::Never,
            connect_timeout_secs: 10,
            query_timeout_secs: 30,
        }
    }
}
impl fmt::Debug for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Profile")
            .field("id", &self.id)
            .field("connection", &"[REDACTED]")
            .finish()
    }
}
fn validation(message: &str) -> CoreError {
    CoreError::Validation(message.into())
}
fn public_property(name: &str) -> bool {
    matches!(
        name,
        "sslmode"
            | "sslrootcert"
            | "connectTimeout"
            | "socketTimeout"
            | "ApplicationName"
            | "currentSchema"
            | "tcpKeepAlive"
            | "readTimeout"
            | "loginTimeout"
            | "assumeMinServerVersion"
            | "defaultRowFetchSize"
            | "preferQueryMode"
    )
}
impl Profile {
    pub fn validate(&self) -> CoreResult<()> {
        if uuid::Uuid::parse_str(&self.id).is_err()
            || self
                .driver_id
                .as_ref()
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err(validation("Invalid profile identity"));
        }
        if self.name.trim().is_empty() || self.name.len() > 200 {
            return Err(validation("Connection name must contain 1–200 bytes"));
        }
        if self.username.len() > 512 || self.jdbc_url.len() > 8192 {
            return Err(validation("Connection field is too long"));
        }
        self.validate_endpoint()?;
        if !(1..=120).contains(&self.connect_timeout_secs) || self.query_timeout_secs > 86400 {
            return Err(validation(
                "Connection timeout must be 1–120 seconds; query timeout 0–86400 seconds",
            ));
        }
        if self.driver_class.len() > 512
            || !self.driver_class.split('.').all(|segment| {
                let mut chars = segment.chars();
                chars
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_' || ch == '$')
                    && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
            })
        {
            return Err(validation("Enter a fully qualified JDBC driver class name"));
        }
        if self.driver_jars.is_empty() || self.driver_jars.len() > 8 {
            return Err(validation("Register 1–8 JDBC driver JARs"));
        }
        for jar in &self.driver_jars {
            if jar.sha256.len() != 64 || !jar.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(validation("Driver registration is missing its SHA-256"));
            }
        }
        if self.dialect() == jdbc::SqlDialect::PostgreSql
            && !matches!(
                self.ssl_mode().as_str(),
                "disable" | "allow" | "prefer" | "require" | "verify-ca" | "verify-full"
            )
        {
            return Err(validation("Unknown PostgreSQL TLS mode"));
        }
        Ok(())
    }
    pub fn dbms(&self) -> String {
        self.jdbc_url
            .strip_prefix("jdbc:")
            .and_then(|url| url.split_once(':'))
            .map(|(dbms, _)| dbms.to_ascii_lowercase())
            .unwrap_or_default()
    }
    pub fn dialect(&self) -> jdbc::SqlDialect {
        jdbc::SqlDialect::from_jdbc_url(&self.jdbc_url)
    }
    fn validate_endpoint(&self) -> CoreResult<()> {
        use jdbc::SqlDialect::*;
        let input = self
            .jdbc_url
            .strip_prefix("jdbc:")
            .ok_or_else(|| validation("A JDBC URL must start with jdbc:"))?;
        if input.chars().any(char::is_control) || self.public_properties.len() > 32 {
            return Err(validation("Invalid JDBC URL or too many properties"));
        }
        let dialect = self.dialect();
        let url = match dialect {
            SQLite => {
                let file = input.strip_prefix("sqlite:").unwrap_or_default();
                if file != ":memory:"
                    && (!Path::new(file).is_absolute() || file.contains(['?', '#']))
                {
                    return Err(validation(
                        "Choose an absolute SQLite file path or :memory:",
                    ));
                }
                None
            }
            Oracle => {
                let tail = input.strip_prefix("oracle:thin:@").ok_or_else(|| {
                    validation("Enter an Oracle Thin URL with separate credentials")
                })?;
                let network = if let Some(tail) = tail.strip_prefix("//") {
                    format!("tcp://{tail}")
                } else if tail.starts_with("tcp://") || tail.starts_with("tcps://") {
                    tail.to_owned()
                } else {
                    let sid = crate::NetworkEndpoint::from_profile(self).ok_or_else(|| {
                        validation("Enter an Oracle TCP host:port:SID or TCP/TCPS service URL")
                    })?;
                    format!("tcp://{}:{}/{}", sid.host, sid.port, sid.database)
                };
                let url = url::Url::parse(&network)
                    .map_err(|_| validation("Enter an Oracle TCP or TCPS host and service name"))?;
                if !matches!(url.scheme(), "tcp" | "tcps")
                    || url.path().trim_matches('/').is_empty()
                {
                    return Err(validation(
                        "Enter an Oracle TCP or TCPS host and service name",
                    ));
                }
                Some(url)
            }
            PostgreSql | Generic => {
                let url = url::Url::parse(input).map_err(|_| {
                    validation("Enter a network JDBC URL with separate credentials")
                })?;
                if !input.starts_with(&format!("{}://", url.scheme())) {
                    return Err(validation("Use a JDBC host URL with separate credentials"));
                }
                Some(url)
            }
        };
        let allowed = |key: &str, value: &str| match dialect {
            PostgreSql => public_property(key),
            SQLite => matches!(key, "busy_timeout" | "foreign_keys" | "journal_mode"),
            Oracle => match key {
                "oracle.net.CONNECT_TIMEOUT" | "oracle.jdbc.ReadTimeout" => {
                    value.parse::<u32>().is_ok()
                }
                "oracle.net.ssl_server_dn_match" => value.eq_ignore_ascii_case("true"),
                "oracle.net.wallet_location" => {
                    self.jdbc_url.starts_with("jdbc:oracle:thin:@tcps://")
                        && oracle_pem_path(value).is_some()
                }
                _ => false,
            },
            Generic => match key {
                "localdatacenter" => {
                    self.jdbc_url.starts_with("jdbc:cassandra://")
                        && !value.is_empty()
                        && value.len() <= 255
                        && value
                            .chars()
                            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
                }
                "enableSQLTranslation" => matches!(value, "true" | "false"),
                _ => false,
            },
        };
        if let Some(url) = url {
            if url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || url.path().contains([';', '@'])
            {
                return Err(validation(
                    "Enter the host and database separately from credentials and properties",
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            for (key, value) in url.query_pairs() {
                if !allowed(&key, &value)
                    || value.len() > 8192
                    || !seen.insert(key.to_ascii_lowercase())
                {
                    return Err(validation(
                        "Remove duplicate, sensitive or unsupported JDBC URL properties",
                    ));
                }
                if let Some((_, explicit)) = self
                    .public_properties
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&key))
                    && explicit != value.as_ref()
                {
                    return Err(validation(
                        "A JDBC URL property conflicts with its connection field",
                    ));
                }
            }
        }
        for (key, value) in &self.public_properties {
            if !allowed(key, value) || value.len() > 8192 || value.chars().any(char::is_control) {
                return Err(validation(
                    "Only documented non-secret properties for this driver may be stored",
                ));
            }
        }
        Ok(())
    }
    pub fn oracle_pem(&self) -> Option<PathBuf> {
        self.public_properties
            .get("oracle.net.wallet_location")
            .and_then(|s| oracle_pem_path(s))
    }
    /// A profile stores the path, never the contents of the user's PEM file.
    pub fn set_oracle_pem(&mut self, path: Option<&Path>) -> CoreResult<()> {
        if let Some(path) = path {
            let url = url::Url::from_file_path(path)
                .map_err(|_| validation("Choose an absolute Oracle PEM file path"))?;
            if oracle_pem_path(url.as_str()).is_none() {
                return Err(validation("Choose a local .pem file for Oracle TCPS"));
            }
            self.public_properties
                .insert("oracle.net.wallet_location".into(), url.to_string());
        } else {
            self.public_properties.remove("oracle.net.wallet_location");
        }
        Ok(())
    }
    pub fn ssl_mode(&self) -> String {
        if let Ok(url) = url::Url::parse(self.jdbc_url.trim_start_matches("jdbc:"))
            && let Some((_, value)) = url.query_pairs().find(|(key, _)| key == "sslmode")
        {
            return value.into_owned();
        }
        self.public_properties
            .get("sslmode")
            .cloned()
            .unwrap_or_else(|| "verify-full".into())
    }
    pub(crate) fn same_credential_target(&self, other: &Self) -> bool {
        self.id == other.id
            && self.jdbc_url == other.jdbc_url
            && self.username == other.username
            && self.driver_class == other.driver_class
            && self.public_properties == other.public_properties
            && self
                .driver_jars
                .iter()
                .map(|jar| &jar.sha256)
                .eq(other.driver_jars.iter().map(|jar| &jar.sha256))
    }

    pub fn credential_key(&self) -> String {
        // Keep the exact pre-relocation serialization used by installed releases.
        #[derive(Serialize)]
        struct KeyJar<'a> {
            path: &'a Path,
            sha256: &'a str,
        }
        let jars: Vec<_> = self
            .driver_jars
            .iter()
            .map(|jar| KeyJar {
                path: jar.credential_path.as_deref().unwrap_or(&jar.path),
                sha256: &jar.sha256,
            })
            .collect();
        let identity = (
            &self.jdbc_url,
            &self.username,
            &self.driver_class,
            jars,
            &self.public_properties,
        );
        let bytes = serde_json::to_vec(&identity)
            .expect("serializing fixed profile identity is infallible");
        format!("{}:{:x}", self.id, Sha256::digest(bytes))
    }
    pub fn connection_options(
        &self,
        password: &str,
    ) -> CoreResult<(jdbc::DriverConfig, jdbc::ConnectOptions)> {
        self.validate()?;
        for jar in &self.driver_jars {
            jar.verify()?;
        }
        let mut properties = self.public_properties.clone();
        if self.dialect() == jdbc::SqlDialect::PostgreSql {
            properties
                .entry("sslmode".into())
                .or_insert_with(|| "verify-full".into());
        }
        if self.jdbc_url.starts_with("jdbc:oracle:thin:@tcps://") {
            properties.insert("oracle.net.ssl_server_dn_match".into(), "true".into());
        }
        if !self.username.is_empty() {
            properties.insert("user".into(), self.username.clone());
        }
        if !password.is_empty() || !self.username.is_empty() {
            properties.insert("password".into(), password.to_owned());
        }
        Ok((
            jdbc::DriverConfig {
                jars: self
                    .driver_jars
                    .iter()
                    .map(|jar| jar.path.clone())
                    .collect(),
                class_name: self.driver_class.clone(),
            },
            jdbc::ConnectOptions {
                url: self.jdbc_url.clone(),
                properties,
                connect_timeout: Duration::from_secs(self.connect_timeout_secs),
            },
        ))
    }
}

fn oracle_pem_path(value: &str) -> Option<PathBuf> {
    let file = url::Url::parse(value).ok()?;
    if file.scheme() != "file"
        || file.host_str().is_some()
        || file.query().is_some()
        || file.fragment().is_some()
    {
        return None;
    }
    let path = file.to_file_path().ok()?;
    (path.is_absolute()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pem")))
    .then_some(path)
}

pub fn quote_identifier(identifier: &str) -> CoreResult<String> {
    if identifier.is_empty() || identifier.contains('\0') {
        return Err(validation(
            "Identifier must be nonempty and cannot contain NUL",
        ));
    }
    Ok(format!("\"{}\"", identifier.replace('"', "\"\"")))
}
pub fn table_preview_sql(schema: &str, table: &str, limit: u32) -> CoreResult<String> {
    preview_sql(jdbc::SqlDialect::PostgreSql, Some(schema), table, limit)
}
pub fn preview_sql(
    dialect: jdbc::SqlDialect,
    schema: Option<&str>,
    table: &str,
    limit: u32,
) -> CoreResult<String> {
    if !(1..=10000).contains(&limit) {
        return Err(validation("Preview row limit must be 1–10000"));
    }
    let mut name = quote_identifier(table)?;
    if let Some(schema) = schema.filter(|s| !s.is_empty()) {
        name = format!("{}.{}", quote_identifier(schema)?, name);
    }
    match dialect {
        jdbc::SqlDialect::PostgreSql | jdbc::SqlDialect::SQLite => {
            Ok(format!("SELECT * FROM {name} LIMIT {limit}"))
        }
        jdbc::SqlDialect::Oracle => Ok(format!(
            "SELECT * FROM {name} FETCH FIRST {limit} ROWS ONLY"
        )),
        jdbc::SqlDialect::Generic => Err(validation(
            "This driver has no verified table preview syntax. Open a worksheet to query it.",
        )),
    }
}
pub fn metadata_exact_pattern(identifier: &str) -> String {
    identifier
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
