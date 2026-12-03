use crate::{CoreError, Profile, jdbc};

/// A failed initial authentication can ask for corrected credentials. Transport,
/// TLS, SQL and timeout failures must not be presented as a password rejection.
pub fn authentication_rejected(profile: &Profile, error: &CoreError) -> bool {
    let CoreError::Jdbc(error) = error else {
        return false;
    };
    if error.kind != jdbc::ErrorKind::Database {
        return false;
    }
    error
        .sql_state
        .as_deref()
        .is_some_and(|state| state.starts_with("28"))
        || (profile.dialect() == jdbc::SqlDialect::Oracle && error.vendor_code == Some(1017))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn error(kind: jdbc::ErrorKind, state: Option<&str>, code: Option<i32>) -> CoreError {
        CoreError::Jdbc(jdbc::Error {
            kind,
            operation_id: None,
            message: "synthetic".into(),
            sql_state: state.map(str::to_owned),
            vendor_code: code,
            session_state: Default::default(),
            outcome_known: true,
        })
    }
    #[test]
    fn only_database_authentication_errors_allow_password_retry() {
        let mut p = Profile::default();
        assert!(authentication_rejected(
            &p,
            &error(jdbc::ErrorKind::Database, Some("28P01"), None)
        ));
        for state in ["08001", "08006", "42000", "57014"] {
            assert!(!authentication_rejected(
                &p,
                &error(jdbc::ErrorKind::Database, Some(state), None)
            ));
        }
        assert!(!authentication_rejected(
            &p,
            &error(jdbc::ErrorKind::Timeout, Some("28000"), None)
        ));
        assert!(!authentication_rejected(&p, &CoreError::SecretStore));
        assert!(!authentication_rejected(
            &p,
            &error(jdbc::ErrorKind::Database, None, Some(1017))
        ));
        p.jdbc_url = "jdbc:oracle:thin:@//host:1521/service".into();
        assert!(authentication_rejected(
            &p,
            &error(jdbc::ErrorKind::Database, None, Some(1017))
        ));
    }
}
