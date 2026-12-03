//! Build network JDBC URLs for the basic connection form.
use crate::{CoreError, CoreResult, Profile, jdbc::SqlDialect};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

/// Advanced driver options remain in the advanced URL editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkEndpoint {
    pub dialect: SqlDialect,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub oracle_tcps: bool,
    pub oracle_sid: bool,
}
impl NetworkEndpoint {
    pub fn from_profile(profile: &Profile) -> Option<Self> {
        let dialect = profile.dialect();
        let (scheme, tail, port) = match dialect {
            SqlDialect::PostgreSql => (
                "postgresql",
                profile.jdbc_url.strip_prefix("jdbc:postgresql://")?,
                5432,
            ),
            SqlDialect::Oracle => {
                let address = profile.jdbc_url.strip_prefix("jdbc:oracle:thin:@")?;
                if let Some(tail) = address.strip_prefix("tcps://") {
                    ("tcps", tail, 2484)
                } else if !address.starts_with("//") && !address.starts_with("tcp://") {
                    let (authority, sid) = address.rsplit_once(':')?;
                    let url = url::Url::parse(&format!("tcp://{authority}/{sid}")).ok()?;
                    if authority.chars().any(char::is_whitespace)
                        || !url.username().is_empty()
                        || url.password().is_some()
                        || url.query().is_some()
                        || url.fragment().is_some()
                        || url.path() != format!("/{sid}")
                    {
                        return None;
                    }
                    let endpoint = Self {
                        dialect,
                        host: url.host_str()?.to_owned(),
                        port: url.port()?,
                        database: sid.to_owned(),
                        oracle_tcps: false,
                        oracle_sid: true,
                    };
                    endpoint.to_jdbc_url().ok()?;
                    return Some(endpoint);
                } else {
                    (
                        "tcp",
                        address
                            .strip_prefix("//")
                            .or_else(|| address.strip_prefix("tcp://"))?,
                        1521,
                    )
                }
            }
            _ => return None,
        };
        let url = url::Url::parse(&format!("{scheme}://{tail}")).ok()?;
        if url.query().is_some()
            || url.fragment().is_some()
            || url.password().is_some()
            || !url.username().is_empty()
            || url.path().trim_start_matches('/').contains('/')
        {
            return None;
        }
        let name = url.path().strip_prefix('/')?;
        let decoded = percent_decode_str(name).decode_utf8().ok()?.into_owned();
        let endpoint = Self {
            dialect,
            host: url.host_str()?.to_owned(),
            port: url.port().unwrap_or(port),
            database: decoded,
            oracle_tcps: scheme == "tcps",
            oracle_sid: false,
        };
        endpoint.to_jdbc_url().ok()?;
        Some(endpoint)
    }
    pub fn to_jdbc_url(&self) -> CoreResult<String> {
        let invalid_host = || {
            CoreError::Validation(
                "Enter a host name or IP address without a protocol, port or credentials".into(),
            )
        };
        let host = self.host.trim();
        let host = if let Ok(addr) = host.parse::<std::net::Ipv6Addr>() {
            format!("[{addr}]")
        } else {
            if host.is_empty()
                || host.chars().any(|c| {
                    c.is_whitespace() || matches!(c, '@' | '/' | '?' | '#' | '%' | '\\' | ';')
                })
            {
                return Err(invalid_host());
            }
            url::Host::parse(host)
                .map_err(|_| invalid_host())?
                .to_string()
        };
        if self.port == 0
            || self.database.trim().is_empty()
            || self.database.len() > 1024
            || self.database.chars().any(char::is_control)
        {
            return Err(CoreError::Validation(
                "Enter a database or service name and a port from 1 to 65535".into(),
            ));
        }
        let port = self.port;
        match self.dialect {
            SqlDialect::PostgreSql => Ok(format!(
                "jdbc:postgresql://{host}:{port}/{}",
                utf8_percent_encode(&self.database, NON_ALPHANUMERIC)
            )),
            SqlDialect::Oracle => {
                if self.oracle_sid && self.oracle_tcps {
                    return Err(CoreError::Validation(
                        "Oracle SID mode supports TCP only; use a TCPS service name for verified TLS".into(),
                    ));
                }
                if !self
                    .database
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-$".contains(&b))
                {
                    return Err(CoreError::Validation(
                        "Enter a simple Oracle service name or SID".into(),
                    ));
                }
                if self.oracle_sid {
                    return Ok(format!("jdbc:oracle:thin:@{host}:{port}:{}", self.database));
                }
                let transport = if self.oracle_tcps { "tcps://" } else { "//" };
                Ok(format!(
                    "jdbc:oracle:thin:@{transport}{host}:{port}/{}",
                    self.database
                ))
            }
            _ => Err(CoreError::Validation(
                "This driver uses the JDBC URL editor".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pg_network_fields_round_trip_unicode_reserved_characters_and_ipv6() {
        let mut p = Profile::default();
        let mut endpoint = NetworkEndpoint::from_profile(&p).unwrap();
        endpoint.host = "::1".into();
        endpoint.database = "회계 1+2/?".into();
        p.jdbc_url = endpoint.to_jdbc_url().unwrap();
        let decoded = NetworkEndpoint::from_profile(&p).unwrap();
        assert_eq!(decoded.host, "[::1]");
        assert_eq!(decoded.database, endpoint.database);
        for host in [
            "user@server",
            "server:5432",
            "server/path",
            "server%2Fdatabase",
            "https://localhost",
        ] {
            endpoint.host = host.into();
            assert!(endpoint.to_jdbc_url().is_err());
        }
        p.jdbc_url.push_str("?sslmode=require");
        assert!(NetworkEndpoint::from_profile(&p).is_none());
    }
    #[test]
    fn oracle_basic_fields_preserve_tcps_and_fully_qualified_service() {
        for jdbc_url in [
            "jdbc:oracle:thin:@tcps://host:2484/FREEPDB1.example",
            "jdbc:oracle:thin:@//host:1521/FREEPDB1.example",
            "jdbc:oracle:thin:@tcps://[2001:db8::1]:2484/FREEPDB1.example",
        ] {
            let p = Profile {
                jdbc_url: jdbc_url.into(),
                ..Default::default()
            };
            let endpoint = NetworkEndpoint::from_profile(&p).unwrap();
            assert_eq!(endpoint.oracle_tcps, jdbc_url.contains("tcps://"));
            assert!(!endpoint.oracle_sid);
            assert_eq!(endpoint.to_jdbc_url().unwrap(), p.jdbc_url);
        }
    }
}
