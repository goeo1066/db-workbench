use crate::{CoreError, CoreResult, Profile, SecretPolicy, SecretStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub theme: Theme,
    pub page_rows: u32,
    pub row_limit: u32,
    pub result_bytes: usize,
    pub editor_font_size: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            page_rows: 200,
            row_limit: 10000,
            result_bytes: 64 * 1024 * 1024,
            editor_font_size: 14.0,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> CoreResult<()> {
        if !(1..=1000).contains(&self.page_rows)
            || !(1..=100000).contains(&self.row_limit)
            || self.page_rows > self.row_limit
            || !(1024..=256 * 1024 * 1024).contains(&self.result_bytes)
            || !self.editor_font_size.is_finite()
            || !(10.0..=32.0).contains(&self.editor_font_size)
        {
            return Err(CoreError::Validation(
                "Invalid result limits or font size".into(),
            ));
        }
        Ok(())
    }
}
fn storage(_: impl std::fmt::Display) -> CoreError {
    CoreError::Storage(
        "Database unavailable, locked, corrupt, or not writable; existing data was preserved"
            .into(),
    )
}
/// SQLite contains only validated profiles/preferences, never SQL, results or secrets.
pub struct Store {
    connection: Connection,
    path: PathBuf,
}
impl Store {
    pub fn default_path() -> CoreResult<PathBuf> {
        directories::ProjectDirs::from("io.github", "goeo1066", "DB Workbench")
            .map(|dir| dir.data_local_dir().join("state.sqlite3"))
            .ok_or_else(|| {
                CoreError::Storage(
                    "Cannot locate the current user's application data directory".into(),
                )
            })
    }
    pub fn open_default() -> CoreResult<Self> {
        Self::open(Self::default_path()?)
    }
    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path = path.as_ref().to_owned();
        if path.is_symlink() {
            return Err(CoreError::Storage(
                "Refusing a symbolic-link state database".into(),
            ));
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if !parent.exists() {
                fs::create_dir_all(parent).map_err(storage)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                        .map_err(storage)?;
                }
            }
        }
        if !path.exists() {
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(&path).map_err(storage)?;
        }
        let mut connection = Connection::open(&path).map_err(storage)?;
        connection
            .busy_timeout(Duration::from_secs(2))
            .map_err(storage)?;
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(storage)?;
        if version > 1 {
            return Err(CoreError::Storage(
                "State database belongs to a newer version; it was not modified".into(),
            ));
        }
        if version == 0 {
            let tables: i64 = connection.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",[],|row|row.get(0)).map_err(storage)?;
            if tables != 0 {
                return Err(CoreError::Storage(
                    "Unrecognized state database; it was not modified".into(),
                ));
            }
            let tx = connection.transaction().map_err(storage)?;
            tx.execute_batch("CREATE TABLE profiles(id TEXT PRIMARY KEY, body TEXT NOT NULL); CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL); CREATE TABLE secret_deletions(credential_key TEXT PRIMARY KEY); CREATE TABLE keybindings(action TEXT PRIMARY KEY, chord TEXT NOT NULL); PRAGMA user_version=1;").map_err(storage)?;
            tx.commit().map_err(storage)?;
        }
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(storage)?;
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(storage)?;
        Ok(Self { connection, path })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn profiles(&self) -> CoreResult<Vec<Profile>> {
        let mut statement = self
            .connection
            .prepare("SELECT body FROM profiles ORDER BY id")
            .map_err(storage)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage)?;
        let mut profiles = Vec::new();
        for row in rows {
            let profile: Profile = serde_json::from_str(&row.map_err(storage)?).map_err(storage)?;
            profile.validate()?;
            profiles.push(profile);
        }
        profiles.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(profiles)
    }
    pub fn save_profile(&mut self, profile: &Profile) -> CoreResult<()> {
        profile.validate()?;
        let body = serde_json::to_string(profile).map_err(storage)?;
        let tx = self.connection.transaction().map_err(storage)?;
        let old: Option<String> = tx
            .query_row(
                "SELECT body FROM profiles WHERE id=?1",
                [&profile.id],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage)?;
        if let Some(old) = old {
            let old: Profile = serde_json::from_str(&old).map_err(storage)?;
            if old.secret_policy == SecretPolicy::OsStore
                && (old.credential_key() != profile.credential_key()
                    || profile.secret_policy != SecretPolicy::OsStore)
            {
                tx.execute(
                    "INSERT OR IGNORE INTO secret_deletions VALUES(?1)",
                    [old.credential_key()],
                )
                .map_err(storage)?;
            }
        }
        tx.execute(
            "INSERT INTO profiles VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![profile.id, body],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)
    }
    pub fn delete_profile(&mut self, id: &str) -> CoreResult<()> {
        let tx = self.connection.transaction().map_err(storage)?;
        let old: Option<String> = tx
            .query_row("SELECT body FROM profiles WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(storage)?;
        if let Some(old) = old {
            let old: Profile = serde_json::from_str(&old).map_err(storage)?;
            if old.secret_policy == SecretPolicy::OsStore {
                tx.execute(
                    "INSERT OR IGNORE INTO secret_deletions VALUES(?1)",
                    [old.credential_key()],
                )
                .map_err(storage)?;
            }
        }
        tx.execute("DELETE FROM profiles WHERE id=?1", [id])
            .map_err(storage)?;
        tx.commit().map_err(storage)
    }
    pub fn pending_secret_deletions(&self) -> CoreResult<Vec<String>> {
        let mut query = self
            .connection
            .prepare("SELECT credential_key FROM secret_deletions")
            .map_err(storage)?;
        query
            .query_map([], |row| row.get(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)
    }
    /// Retryable outbox: failed OS deletions remain visible instead of being lost.
    pub fn cleanup_secrets(&mut self, secrets: &dyn SecretStore) -> CoreResult<usize> {
        for key in self.pending_secret_deletions()? {
            if secrets.delete(&key).is_ok() {
                self.connection
                    .execute(
                        "DELETE FROM secret_deletions WHERE credential_key=?1",
                        [key],
                    )
                    .map_err(storage)?;
            }
        }
        Ok(self.pending_secret_deletions()?.len())
    }
    pub fn preferences(&self) -> CoreResult<Preferences> {
        let text: Option<String> = self
            .connection
            .query_row("SELECT body FROM preferences WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(storage)?;
        let prefs: Preferences = match text {
            Some(text) => serde_json::from_str(&text).map_err(storage)?,
            None => Preferences::default(),
        };
        prefs.validate()?;
        Ok(prefs)
    }
    pub fn save_preferences(&self, prefs: &Preferences) -> CoreResult<()> {
        prefs.validate()?;
        self.connection.execute("INSERT INTO preferences VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET body=excluded.body",[serde_json::to_string(prefs).map_err(storage)?]).map_err(storage)?;
        Ok(())
    }
    pub fn keybindings(&self) -> CoreResult<std::collections::BTreeMap<String, String>> {
        let mut query = self
            .connection
            .prepare("SELECT action,chord FROM keybindings ORDER BY action")
            .map_err(storage)?;
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(storage)?
            .collect::<Result<_, _>>()
            .map_err(storage)
    }
    pub fn save_keybindings(
        &mut self,
        bindings: &std::collections::BTreeMap<String, String>,
    ) -> CoreResult<()> {
        let mut chords = std::collections::BTreeSet::new();
        for (action, chord) in bindings {
            if action.is_empty()
                || action.len() > 80
                || chord.is_empty()
                || chord.len() > 80
                || !chords.insert(chord.to_lowercase())
            {
                return Err(CoreError::Validation(
                    "Keybindings contain invalid or duplicate shortcuts".into(),
                ));
            }
        }
        let tx = self.connection.transaction().map_err(storage)?;
        tx.execute("DELETE FROM keybindings", []).map_err(storage)?;
        for (action, chord) in bindings {
            tx.execute(
                "INSERT INTO keybindings VALUES(?1,?2)",
                params![action, chord],
            )
            .map_err(storage)?;
        }
        tx.commit().map_err(storage)
    }
}
