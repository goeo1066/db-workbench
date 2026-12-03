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
            || self.dbms.len() > 8192
            || !self
                .dbms
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase)
            || !self
                .dbms
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"+-.".contains(&c))
        {
            return Err(CoreError::Validation(
                "Enter a valid driver name and JDBC DBMS subprotocol".into(),
            ));
        }
        validate_registration(&self.driver_class, &self.driver_jars)?;
        Ok(())
    }
}

/// Keep migration and catalog acceptance identical to alpha.5 profile validation.
pub(crate) fn validate_registration(class_name: &str, jars: &[DriverJar]) -> CoreResult<()> {
    if class_name.len() > 512
        || !class_name.split('.').all(|segment| {
            let mut chars = segment.chars();
            chars
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_' || ch == '$')
                && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
        })
    {
        return Err(CoreError::Validation(
            "Enter a valid JDBC driver class name".into(),
        ));
    }
    if jars.is_empty() || jars.len() > 8 {
        return Err(CoreError::Validation(
            "Register 1–8 JDBC driver JARs".into(),
        ));
    }
    for jar in jars {
        if jar.sha256.len() != 64 || !jar.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CoreError::Validation(
                "Driver registration is missing its SHA-256".into(),
            ));
        }
    }
    Ok(())
}
