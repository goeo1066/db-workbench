use db_core::{CoreError, CoreResult, DriverJar, Preferences, Profile, SecretPolicy};
use gpui_kit::{
    component::input::{InputState, TextareaState},
    *,
};

pub struct ConnectionForm {
    pub base: Profile,
    pub name: Entity<InputState>,
    pub url: Entity<InputState>,
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub database: Entity<InputState>,
    pub advanced: bool,
    pub oracle_tcps: bool,
    pub oracle_sid: bool,
    pub user: Entity<InputState>,
    pub password: Entity<InputState>,
    pub jars: Entity<TextareaState>,
    pub class: Entity<InputState>,
    pub tls: Entity<InputState>,
    pub root_cert: Entity<InputState>,
    pub oracle_pem: Entity<InputState>,
    pub connect_timeout: Entity<InputState>,
    pub query_timeout: Entity<InputState>,
    pub secret_policy: SecretPolicy,
}

pub struct ProfileDraft {
    pub profile: Profile,
    pub jar_paths: Vec<String>,
}
impl ProfileDraft {
    /// Reading and hashing user-selected JARs must run off the UI thread.
    pub fn validate_and_register(mut self) -> CoreResult<Profile> {
        self.profile.driver_jars = self
            .jar_paths
            .iter()
            .map(DriverJar::register)
            .collect::<CoreResult<_>>()?;
        self.profile.validate()?;
        Ok(self.profile)
    }
}

impl ConnectionForm {
    pub fn new(profile: Profile, window: &mut Window, cx: &mut App) -> Self {
        let input = |value: String, window: &mut Window, cx: &mut App| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let endpoint = db_core::NetworkEndpoint::from_profile(&profile);
        Self {
            host: input(
                endpoint
                    .as_ref()
                    .map(|e| e.host.clone())
                    .unwrap_or_default(),
                window,
                cx,
            ),
            port: input(
                endpoint
                    .as_ref()
                    .map(|e| e.port.to_string())
                    .unwrap_or_default(),
                window,
                cx,
            ),
            database: input(
                endpoint
                    .as_ref()
                    .map(|e| e.database.clone())
                    .unwrap_or_default(),
                window,
                cx,
            ),
            advanced: endpoint.is_none(),
            oracle_tcps: endpoint.as_ref().is_some_and(|e| e.oracle_tcps),
            oracle_sid: endpoint.as_ref().is_some_and(|e| e.oracle_sid),
            name: input(profile.name.clone(), window, cx),
            url: input(profile.jdbc_url.clone(), window, cx),
            user: input(profile.username.clone(), window, cx),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder("Enter password for this connection")
            }),
            jars: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(2)
                    .placeholder("One JDBC .jar path per line")
                    .default_value(
                        profile
                            .driver_jars
                            .iter()
                            .map(|jar| jar.path.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
            }),
            class: input(profile.driver_class.clone(), window, cx),
            tls: input(profile.ssl_mode(), window, cx),
            root_cert: input(
                profile
                    .public_properties
                    .get("sslrootcert")
                    .cloned()
                    .unwrap_or_default(),
                window,
                cx,
            ),
            oracle_pem: input(
                profile
                    .oracle_pem()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                window,
                cx,
            ),
            connect_timeout: input(profile.connect_timeout_secs.to_string(), window, cx),
            query_timeout: input(profile.query_timeout_secs.to_string(), window, cx),
            secret_policy: profile.secret_policy,
            base: profile,
        }
    }
    pub fn jdbc_url(&self, cx: &App) -> CoreResult<String> {
        let url = self.url.read(cx).value().trim().to_owned();
        let dialect = db_core::jdbc::SqlDialect::from_jdbc_url(&url);
        if self.advanced
            || !matches!(
                dialect,
                db_core::jdbc::SqlDialect::PostgreSql | db_core::jdbc::SqlDialect::Oracle
            )
        {
            return Ok(url);
        }
        db_core::NetworkEndpoint {
            dialect,
            host: self.host.read(cx).value().to_string(),
            port: self
                .port
                .read(cx)
                .value()
                .parse()
                .map_err(|_| CoreError::Validation("Port must be from 1 to 65535".into()))?,
            database: self.database.read(cx).value().to_string(),
            oracle_tcps: self.oracle_tcps,
            oracle_sid: self.oracle_sid,
        }
        .to_jdbc_url()
    }
    pub fn use_oracle_sid(&mut self, sid: bool) -> CoreResult<()> {
        if sid && self.oracle_tcps {
            return Err(CoreError::Validation("Switch to TCP to use a SID.".into()));
        }
        self.oracle_sid = sid;
        Ok(())
    }
    pub fn use_oracle_tcps(&mut self, tcps: bool) -> CoreResult<()> {
        if tcps && self.oracle_sid {
            return Err(CoreError::Validation(
                "Select Service name to use TCPS.".into(),
            ));
        }
        self.oracle_tcps = tcps;
        Ok(())
    }
    pub fn use_advanced(
        &mut self,
        advanced: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> CoreResult<()> {
        if advanced == self.advanced {
            return Ok(());
        }
        if advanced {
            let url = self.jdbc_url(cx)?;
            self.url
                .update(cx, |field, cx| field.set_value(url, window, cx));
        } else {
            let profile = Profile {
                jdbc_url: self.url.read(cx).value().to_string(),
                ..self.base.clone()
            };
            let endpoint = db_core::NetworkEndpoint::from_profile(&profile).ok_or_else(|| CoreError::Validation("This URL contains advanced options or syntax. Keep advanced mode to preserve it.".into()))?;
            self.host
                .update(cx, |field, cx| field.set_value(endpoint.host, window, cx));
            self.port.update(cx, |field, cx| {
                field.set_value(endpoint.port.to_string(), window, cx)
            });
            self.database.update(cx, |field, cx| {
                field.set_value(endpoint.database, window, cx)
            });
            self.oracle_tcps = endpoint.oracle_tcps;
            self.oracle_sid = endpoint.oracle_sid;
        }
        self.advanced = advanced;
        Ok(())
    }
    pub fn apply_example(&mut self, url: &str, class: &str, window: &mut Window, cx: &mut App) {
        self.url
            .update(cx, |field, cx| field.set_value(url, window, cx));
        self.class
            .update(cx, |field, cx| field.set_value(class, window, cx));
        self.advanced = true;
        let _ = self.use_advanced(false, window, cx);
    }

    /// An in-memory revision stamp; password bytes are hashed, never retained here.
    pub fn snapshot(&self, cx: &App) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for field in [
            &self.name,
            &self.url,
            &self.host,
            &self.port,
            &self.database,
            &self.user,
            &self.password,
            &self.class,
            &self.tls,
            &self.root_cert,
            &self.oracle_pem,
            &self.connect_timeout,
            &self.query_timeout,
        ] {
            let value = field.read(cx).value();
            hash.update(value.len().to_le_bytes());
            hash.update(value.as_bytes());
        }
        hash.update(self.jars.read(cx).value().as_bytes());
        hash.update(
            format!(
                "{}:{:?}:{}:{}:{}",
                self.base.id, self.secret_policy, self.advanced, self.oracle_tcps, self.oracle_sid
            )
            .as_bytes(),
        );
        hash.finalize().into()
    }
    pub fn draft(&self, cx: &App) -> CoreResult<ProfileDraft> {
        let mut profile = self.base.clone();
        profile.name = self.name.read(cx).value().to_string();
        profile.jdbc_url = self.jdbc_url(cx)?;
        profile.username = self.user.read(cx).value().to_string();
        profile.driver_class = self.class.read(cx).value().trim().to_owned();
        profile.secret_policy = self.secret_policy;
        profile.connect_timeout_secs =
            self.connect_timeout.read(cx).value().parse().map_err(|_| {
                CoreError::Validation("Connection timeout must be a whole number of seconds".into())
            })?;
        profile.query_timeout_secs = self.query_timeout.read(cx).value().parse().map_err(|_| {
            CoreError::Validation("Query timeout must be a whole number of seconds".into())
        })?;
        if profile.dialect() == db_core::jdbc::SqlDialect::PostgreSql {
            profile.public_properties.insert(
                "sslmode".into(),
                self.tls.read(cx).value().trim().to_owned(),
            );
            let certificate = self.root_cert.read(cx).value();
            if certificate.trim().is_empty() {
                profile.public_properties.remove("sslrootcert");
            } else {
                profile
                    .public_properties
                    .insert("sslrootcert".into(), certificate.trim().to_owned());
            }
        } else {
            profile.public_properties.remove("sslmode");
            profile.public_properties.remove("sslrootcert");
        }
        let pem = self.oracle_pem.read(cx).value();
        profile.set_oracle_pem(
            (profile.dialect() == db_core::jdbc::SqlDialect::Oracle && !pem.trim().is_empty())
                .then(|| std::path::Path::new(pem.trim())),
        )?;
        let jar_paths = self
            .jars
            .read(cx)
            .value()
            .lines()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(ProfileDraft { profile, jar_paths })
    }
}

pub struct SettingsForm {
    pub page_rows: Entity<InputState>,
    pub row_limit: Entity<InputState>,
    pub max_mib: Entity<InputState>,
    pub max_sessions: Entity<InputState>,
    pub font_size: Entity<InputState>,
    pub keybindings: Vec<(&'static str, Entity<InputState>)>,
    pub base: Preferences,
}
impl SettingsForm {
    pub fn new(
        prefs: Preferences,
        overrides: &std::collections::BTreeMap<String, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let input = |value: String, window: &mut Window, cx: &mut App| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        Self {
            page_rows: input(prefs.page_rows.to_string(), window, cx),
            row_limit: input(prefs.row_limit.to_string(), window, cx),
            max_mib: input((prefs.result_bytes / (1024 * 1024)).to_string(), window, cx),
            font_size: input(prefs.editor_font_size.to_string(), window, cx),
            max_sessions: input(prefs.max_active_sessions.to_string(), window, cx),
            keybindings: crate::actions::registry()
                .into_iter()
                .map(|entry| {
                    (
                        entry.name,
                        input(
                            overrides
                                .get(entry.name)
                                .cloned()
                                .unwrap_or_else(|| entry.shortcut().to_owned()),
                            window,
                            cx,
                        ),
                    )
                })
                .collect(),
            base: prefs,
        }
    }
    pub fn preferences(&self, cx: &App) -> CoreResult<Preferences> {
        let invalid = || {
            CoreError::Validation(
                "Use valid numbers for page size, result limits and font size".into(),
            )
        };
        let mut prefs = self.base.clone();
        prefs.page_rows = self
            .page_rows
            .read(cx)
            .value()
            .parse()
            .map_err(|_| invalid())?;
        prefs.row_limit = self
            .row_limit
            .read(cx)
            .value()
            .parse()
            .map_err(|_| invalid())?;
        prefs.max_active_sessions = self
            .max_sessions
            .read(cx)
            .value()
            .parse()
            .map_err(|_| invalid())?;
        let mib: usize = self
            .max_mib
            .read(cx)
            .value()
            .parse()
            .map_err(|_| invalid())?;
        prefs.result_bytes = mib.checked_mul(1024 * 1024).ok_or_else(invalid)?;
        prefs.editor_font_size = self
            .font_size
            .read(cx)
            .value()
            .parse()
            .map_err(|_| invalid())?;
        prefs.validate()?;
        Ok(prefs)
    }
}
