use crate::{CoreError, CoreResult, DriverJar};
use serde::{Deserialize, Serialize};

/// Named, ordered JDBC registration shared by profiles of one JDBC subprotocol.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DriverDefinition {
    pub id: String,
    pub dbms: String,
    pub name: String,
    pub driver_class: String,
    pub driver_jars: Vec<DriverJar>,
    pub is_default: bool,
    /// Optimistic revision returned by Store; zero denotes a new definition.
    pub revision: u64,
}
impl DriverDefinition {
    pub fn new(
        dbms: impl Into<String>,
        name: impl Into<String>,
        driver_class: impl Into<String>,
        driver_jars: Vec<DriverJar>,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            dbms: dbms.into(),
            name: name.into(),
            driver_class: driver_class.into(),
            driver_jars,
            is_default: false,
            revision: 0,
        }
    }
    pub fn validate(&self) -> CoreResult<()> {
        if uuid::Uuid::parse_str(&self.id).is_err()
            || self.name.trim().is_empty()
            || self.name.len() > 200
            || self.name.chars().any(char::is_control)
            || self.dbms.is_empty()
            || self.dbms.len() > 80
            || !self
                .dbms
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"+-._".contains(&c))
        {
            return Err(CoreError::Validation(
                "Enter a valid driver name and JDBC DBMS subprotocol".into(),
            ));
        }
        if self.driver_class.len() > 512
            || !self.driver_class.contains('.')
            || !self.driver_class.split('.').all(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
            })
            || self.driver_jars.is_empty()
            || self.driver_jars.len() > 8
            || self.driver_jars.iter().any(|jar| {
                jar.path.as_os_str().is_empty()
                    || jar.sha256.len() != 64
                    || !jar.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            })
        {
            return Err(CoreError::Validation(
                "Register a JDBC class and 1–8 checksum-pinned driver JARs".into(),
            ));
        }
        Ok(())
    }
}
