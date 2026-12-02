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
        name.to_ascii_lowercase().as_str(),
        "sslmode"
            | "sslrootcert"
            | "connecttimeout"
            | "sockettimeout"
            | "applicationname"
            | "currentschema"
            | "tcpkeepalive"
            | "readtimeout"
            | "logintimeout"
            | "assumeminserverversion"
            | "defaultrowfetchsize"
            | "preferquerymode"
    )
}
impl Profile {
    pub fn validate(&self) -> CoreResult<()> {
        if uuid::Uuid::parse_str(&self.id).is_err() {
            return Err(validation("Invalid profile identity"));
        }
        if self.name.trim().is_empty() || self.name.len() > 200 {
            return Err(validation("Connection name must contain 1–200 bytes"));
        }
        if self.username.len() > 512 || self.jdbc_url.len() > 8192 {
            return Err(validation("Connection field is too long"));
        }
        if !self.jdbc_url.starts_with("jdbc:postgresql://") {
            return Err(validation(
                "Only PostgreSQL network JDBC URLs are currently supported",
            ));
        }
        let url = url::Url::parse(self.jdbc_url.trim_start_matches("jdbc:"))
            .map_err(|_| validation("Invalid PostgreSQL JDBC URL"))?;
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(validation(
                "Use separate credential fields; JDBC URL userinfo and fragments are not stored",
            ));
        }
        for (key, value) in url.query_pairs() {
            if !public_property(&key) || value.len() > 8192 {
                return Err(validation(
                    "URL contains an unsupported or sensitive property. Use dedicated fields.",
                ));
            }
        }
        for (key, value) in &self.public_properties {
            if !public_property(key) || value.len() > 8192 {
                return Err(validation(
                    "Only documented non-secret JDBC properties can be stored in profiles",
                ));
            }
        }
        if !(1..=120).contains(&self.connect_timeout_secs) || self.query_timeout_secs > 86400 {
            return Err(validation(
                "Connection timeout must be 1–120 seconds; query timeout 0–86400 seconds",
            ));
        }
        if self.driver_class != "org.postgresql.Driver" {
            return Err(validation(
                "This release validates org.postgresql.Driver only",
            ));
        }
        if self.driver_jars.is_empty() || self.driver_jars.len() > 8 {
            return Err(validation("Register 1–8 JDBC driver JARs"));
        }
        for jar in &self.driver_jars {
            if jar.sha256.len() != 64 || !jar.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(validation("Driver registration is missing its SHA-256"));
            }
        }
        if !matches!(
            self.ssl_mode().as_str(),
            "disable" | "allow" | "prefer" | "require" | "verify-ca" | "verify-full"
        ) {
            return Err(validation("Unknown PostgreSQL TLS mode"));
        }
        Ok(())
    }
    pub fn ssl_mode(&self) -> String {
        if let Ok(url) = url::Url::parse(self.jdbc_url.trim_start_matches("jdbc:")) {
            if let Some((_, value)) = url.query_pairs().find(|(key, _)| key == "sslmode") {
                return value.into_owned();
            }
        }
        self.public_properties
            .get("sslmode")
            .cloned()
            .unwrap_or_else(|| "verify-full".into())
    }
    pub fn credential_key(&self) -> String {
        let identity = (
            &self.jdbc_url,
            &self.username,
            &self.driver_class,
            &self.driver_jars,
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
        properties
            .entry("sslmode".into())
            .or_insert_with(|| "verify-full".into());
        properties.insert("user".into(), self.username.clone());
        properties.insert("password".into(), password.to_owned());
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

pub fn quote_identifier(identifier: &str) -> CoreResult<String> {
    if identifier.is_empty() || identifier.contains('\0') {
        return Err(validation(
            "Identifier must be nonempty and cannot contain NUL",
        ));
    }
    Ok(format!("\"{}\"", identifier.replace('"', "\"\"")))
}
pub fn table_preview_sql(schema: &str, table: &str, limit: u32) -> CoreResult<String> {
    if !(1..=10000).contains(&limit) {
        return Err(validation("Preview row limit must be 1–10000"));
    }
    Ok(format!(
        "SELECT * FROM {}.{} LIMIT {limit}",
        quote_identifier(schema)?,
        quote_identifier(table)?
    ))
}
pub fn metadata_exact_pattern(identifier: &str) -> String {
    identifier
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
