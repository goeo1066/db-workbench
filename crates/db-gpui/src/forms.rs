use db_core::{CoreError, CoreResult, DriverJar, Preferences, Profile, SecretPolicy};
use gpui_kit::{
    component::input::{InputState, TextareaState},
    *,
};

pub struct ConnectionForm {
    pub base: Profile,
    pub name: Entity<InputState>,
    pub url: Entity<InputState>,
    pub user: Entity<InputState>,
    pub password: Entity<InputState>,
    pub jars: Entity<TextareaState>,
    pub class: Entity<InputState>,
    pub tls: Entity<InputState>,
    pub root_cert: Entity<InputState>,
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
        Self {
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
            connect_timeout: input(profile.connect_timeout_secs.to_string(), window, cx),
            query_timeout: input(profile.query_timeout_secs.to_string(), window, cx),
            secret_policy: profile.secret_policy,
            base: profile,
        }
    }
    pub fn draft(&self, cx: &App) -> CoreResult<ProfileDraft> {
        let mut profile = self.base.clone();
        profile.name = self.name.read(cx).value().to_string();
        profile.jdbc_url = self.url.read(cx).value().trim().to_owned();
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
