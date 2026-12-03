#[path = "driver_catalog.rs"]
mod driver_catalog;
#[path = "recovery.rs"]
mod recovery;
pub use recovery::RecoverySession;

use crate::{
    CoreError, CoreResult, CredentialCache, Credentials, Profile, SecretPolicy, SecretStore,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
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
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub theme: Theme,
    pub recovery_enabled: bool,
    pub recovery_retention_days: u32,
    pub page_rows: u32,
    pub row_limit: u32,
    pub max_active_sessions: usize,
    pub result_bytes: usize,
    pub editor_font_size: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            recovery_enabled: false,
            recovery_retention_days: 7,
            page_rows: 200,
            row_limit: 10000,
            max_active_sessions: 4,
            result_bytes: 64 * 1024 * 1024,
            editor_font_size: 14.0,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> CoreResult<()> {
        if !(1..=90).contains(&self.recovery_retention_days)
            || !(1..=1000).contains(&self.page_rows)
            || !(1..=100000).contains(&self.row_limit)
            || !(1..=32).contains(&self.max_active_sessions)
            || self.page_rows > self.row_limit
            || !(1024..=256 * 1024 * 1024).contains(&self.result_bytes)
            || !self.editor_font_size.is_finite()
            || !(10.0..=32.0).contains(&self.editor_font_size)
        {
            return Err(CoreError::Validation(
                "Invalid recovery retention, session count, result limits or font size".into(),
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
/// Recovery stores SQL only after the user enables it.
#[derive(Clone)]
pub struct Draft {
    pub tab_id: String,
    pub title: String,
    pub sql: String,
    pub profile_id: Option<String>,
    pub updated_at_unix: u64,
}
const DRAFT_SCHEMA: &str = "CREATE TABLE drafts(tab_id TEXT PRIMARY KEY,title TEXT NOT NULL,sql TEXT NOT NULL,profile_id TEXT,updated_at INTEGER NOT NULL); PRAGMA user_version=2;";
fn now_unix() -> CoreResult<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(storage)
        .and_then(|d| i64::try_from(d.as_secs()).map_err(storage))
}
fn prune(connection: &Connection, prefs: &Preferences) -> CoreResult<()> {
    if prefs.recovery_enabled {
        let cutoff = now_unix()?.saturating_sub(i64::from(prefs.recovery_retention_days) * 86400);
        connection
            .execute("DELETE FROM drafts WHERE updated_at<?1", [cutoff])
            .map_err(storage)?;
    } else {
        connection
            .execute("DELETE FROM drafts", [])
            .map_err(storage)?;
    }
    Ok(())
}

pub struct Store {
    connection: Connection,
    path: PathBuf,
}
impl Store {
    pub fn default_path() -> CoreResult<PathBuf> {
        if let Some(dir) = std::env::var_os("DB_WORKBENCH_STATE_DIR") {
            let dir = PathBuf::from(dir);
            if !dir.is_absolute() {
                return Err(CoreError::Storage(
                    "DB_WORKBENCH_STATE_DIR must be an absolute directory path".into(),
                ));
            }
            return Ok(dir.join("state.sqlite3"));
        }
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
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && !parent.exists()
        {
            fs::create_dir_all(parent).map_err(storage)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(storage)?;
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
            match options.open(&path) {
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(storage(error)),
            }
        }
        let mut connection = Connection::open(&path).map_err(storage)?;
        connection
            .busy_timeout(Duration::from_secs(2))
            .map_err(storage)?;
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(storage)?;
        if version > 3 {
            return Err(CoreError::Storage(
                "State database belongs to a newer version; it was not modified".into(),
            ));
        }
        if version == 0 {
            // Other windows can open the same new profile store during startup.
            // Inspect and initialize the schema while holding the SQLite write lock.
            let tx = connection
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let current: i64 = tx
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .map_err(storage)?;
            if current == 0 {
                let tables: i64 = tx.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'", [], |row| row.get(0)).map_err(storage)?;
                if tables != 0 {
                    return Err(CoreError::Storage(
                        "Unrecognized state database; it was not modified".into(),
                    ));
                }
                tx.execute_batch("CREATE TABLE profiles(id TEXT PRIMARY KEY, body TEXT NOT NULL); CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL); CREATE TABLE secret_deletions(credential_key TEXT PRIMARY KEY); CREATE TABLE keybindings(action TEXT PRIMARY KEY, chord TEXT NOT NULL);").map_err(storage)?;
                tx.execute_batch(DRAFT_SCHEMA).map_err(storage)?;
            } else if current != 2 && current != 3 {
                return Err(storage("schema changed during initialization"));
            }
            tx.commit().map_err(storage)?;
        } else if version == 1 {
            // Capture a consistent snapshot, including committed WAL pages.
            let backup_path = path.with_added_extension(format!("v1-{}.bak", uuid::Uuid::new_v4()));
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(&backup_path).map_err(storage)?;
            connection
                .backup(rusqlite::MAIN_DB, &backup_path, None)
                .map_err(storage)?;
            let tx = connection
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let current: i64 = tx
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .map_err(storage)?;
            if current == 1 {
                tx.execute_batch(DRAFT_SCHEMA).map_err(storage)?;
            } else if current != 2 && current != 3 {
                return Err(storage("schema changed during migration"));
            }
            tx.commit().map_err(storage)?;
        }
        if version < 3 {
            if version != 0 {
                let backup_path =
                    path.with_added_extension(format!("v2-{}.bak", uuid::Uuid::new_v4()));
                let mut options = fs::OpenOptions::new();
                options.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                options.open(&backup_path).map_err(storage)?;
                connection
                    .backup(rusqlite::MAIN_DB, &backup_path, None)
                    .map_err(storage)?;
            }
            driver_catalog::migrate(&mut connection)?;
        }
        connection
            .pragma_update(None, "secure_delete", true)
            .map_err(storage)?;
        // Switching an existing rollback journal to WAL can report SQLITE_BUSY
        // immediately when another connection is also upgrading its read lock.
        // Retrying this idempotent pragma preserves the schema and both writers.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            match connection.pragma_update(None, "journal_mode", "WAL") {
                Ok(()) => break,
                Err(error)
                    if matches!(
                        error.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    ) && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(storage(error)),
            }
        }
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(storage)?;
        let store = Self { connection, path };
        store.purge_drafts()?;
        Ok(store)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn profiles(&self) -> CoreResult<Vec<Profile>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Deferred,
        )
        .map_err(storage)?;
        let mut statement = tx
            .prepare("SELECT body FROM profiles ORDER BY id")
            .map_err(storage)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage)?;
        let mut profiles = Vec::new();
        for row in rows {
            let profile: Profile = serde_json::from_str(&row.map_err(storage)?).map_err(storage)?;
            profiles.push(driver_catalog::resolve(&tx, &profile)?);
        }
        profiles.sort_by_key(|a| a.name.to_lowercase());
        Ok(profiles)
    }
    pub fn save_profile(&mut self, profile: &Profile) -> CoreResult<()> {
        self.save_registered_profile(profile).map(|_| ())
    }
    /// Return the saved profile with its registered credential binding.
    pub fn save_registered_profile(&mut self, profile: &Profile) -> CoreResult<Profile> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(storage)?;
        let old = registered_profile(&tx, &profile.id)?;
        let mut profile = driver_catalog::bind_for_save(&tx, profile, old.as_ref())?;
        for jar in &mut profile.driver_jars {
            jar.credential_path = None;
        }
        if let Some(old) = old {
            driver_catalog::preserve_credentials(&tx, &old, &mut profile)?;
        }
        let body = serde_json::to_string(&profile).map_err(storage)?;
        tx.execute(
            "INSERT INTO profiles VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![profile.id, body],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(profile)
    }
    pub fn delete_profile(&mut self, id: &str) -> CoreResult<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(storage)?;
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
            // Serialize cleanup with a subsequent save for this credential identity.
            let tx = self
                .connection
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            if queued(&tx, &key)? && secrets.delete(&key).is_ok() {
                tx.execute(
                    "DELETE FROM secret_deletions WHERE credential_key=?1",
                    [&key],
                )
                .map_err(storage)?;
            }
            tx.commit().map_err(storage)?;
        }
        Ok(self.pending_secret_deletions()?.len())
    }
    pub fn saved_password(
        &self,
        profile: &Profile,
        cache: &CredentialCache,
        secrets: &dyn SecretStore,
    ) -> CoreResult<Option<Credentials>> {
        if profile.secret_policy == SecretPolicy::Never {
            return Ok(None);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage)?;
        let Some(registered) = registered_credentials(&tx, profile)? else {
            return Ok(None);
        };
        if registered.secret_policy == SecretPolicy::OsStore
            && queued(&tx, &registered.credential_key())?
        {
            return Ok(None);
        }
        cache.retrieve(&registered, secrets)
    }
    /// Replace a retired credential only after clearing its previous value.
    pub fn remember_password(
        &mut self,
        profile: &Profile,
        password: Credentials,
        cache: &mut CredentialCache,
        secrets: &dyn SecretStore,
    ) -> CoreResult<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(storage)?;
        let Some(registered) = registered_credentials(&tx, profile)? else {
            return Err(CoreError::Validation(
                "Save this connection profile before storing its password".into(),
            ));
        };
        cache.retain_profile(&registered);
        let key = registered.credential_key();
        if profile.secret_policy == SecretPolicy::OsStore && queued(&tx, &key)? {
            secrets.delete(&key)?;
            tx.execute(
                "DELETE FROM secret_deletions WHERE credential_key=?1",
                [&key],
            )
            .map_err(storage)?;
        }
        cache.remember(&registered, password, secrets)?;
        tx.commit().map_err(storage)
    }
    pub fn preferences(&self) -> CoreResult<Preferences> {
        read_preferences(&self.connection)
    }
    pub fn save_preferences(&self, prefs: &Preferences) -> CoreResult<()> {
        prefs.validate()?;
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage)?;
        write_preferences(&tx, prefs)?;
        tx.commit().map_err(storage)
    }
    pub fn purge_drafts(&self) -> CoreResult<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage)?;
        prune(&tx, &read_preferences(&tx)?)?;
        tx.commit().map_err(storage)
    }
    pub fn drafts(&self) -> CoreResult<Vec<Draft>> {
        self.purge_drafts()?;
        read_drafts(&self.connection)
    }
    pub fn save_draft(&self, draft: &Draft) -> CoreResult<()> {
        if draft.tab_id.is_empty()
            || draft.tab_id.len() > 128
            || draft.title.len() > 512
            || draft.sql.len() > 4 * 1024 * 1024
            || draft.profile_id.as_ref().is_some_and(|id| id.len() > 128)
        {
            return Err(CoreError::Validation(
                "Draft exceeds its storage limit".into(),
            ));
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage)?;
        let prefs = read_preferences(&tx)?;
        if !prefs.recovery_enabled {
            return Err(CoreError::Validation(
                "SQL draft recovery is turned off".into(),
            ));
        }
        prune(&tx, &prefs)?;
        let (bytes,count):(i64,i64)=tx.query_row("SELECT COALESCE(SUM(length(CAST(sql AS BLOB))),0),count(*) FROM drafts WHERE tab_id != ?1",[&draft.tab_id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(storage)?;
        if count >= 128 || bytes + draft.sql.len() as i64 > 32 * 1024 * 1024 {
            return Err(CoreError::Validation(
                "Draft storage is full. Save an editor to a file or remove an older draft.".into(),
            ));
        }
        tx.execute("INSERT INTO drafts VALUES(?1,?2,?3,?4,?5) ON CONFLICT(tab_id) DO UPDATE SET title=excluded.title,sql=excluded.sql,profile_id=excluded.profile_id,updated_at=excluded.updated_at",params![draft.tab_id,draft.title,draft.sql,draft.profile_id,now_unix()?]).map_err(storage)?;
        tx.commit().map_err(storage)
    }
    pub fn delete_draft(&self, tab_id: &str) -> CoreResult<()> {
        self.connection
            .execute("DELETE FROM drafts WHERE tab_id=?1", [tab_id])
            .map_err(storage)?;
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
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(storage)?;
        write_bindings(&tx, bindings)?;
        tx.commit().map_err(storage)
    }
    pub fn save_settings(
        &mut self,
        prefs: &Preferences,
        bindings: &std::collections::BTreeMap<String, String>,
    ) -> CoreResult<()> {
        prefs.validate()?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(storage)?;
        write_preferences(&tx, prefs)?;
        write_bindings(&tx, bindings)?;
        tx.commit().map_err(storage)
    }
}

fn read_preferences(connection: &Connection) -> CoreResult<Preferences> {
    let text: Option<String> = connection
        .query_row("SELECT body FROM preferences WHERE id=1", [], |r| r.get(0))
        .optional()
        .map_err(storage)?;
    let prefs: Preferences = match text {
        Some(json) => serde_json::from_str(&json).map_err(storage)?,
        None => Preferences::default(),
    };
    prefs.validate()?;
    Ok(prefs)
}

fn queued(connection: &Connection, key: &str) -> CoreResult<bool> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM secret_deletions WHERE credential_key=?1)",
            [key],
            |row| row.get(0),
        )
        .map_err(storage)
}
fn registered_profile(connection: &Connection, id: &str) -> CoreResult<Option<Profile>> {
    let body: Option<String> = connection
        .query_row("SELECT body FROM profiles WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()
        .map_err(storage)?;
    body.as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(storage)
}

fn registered_credentials(
    connection: &Connection,
    profile: &Profile,
) -> CoreResult<Option<Profile>> {
    Ok(registered_profile(connection, &profile.id)?
        .filter(|p| p.secret_policy == profile.secret_policy && p.same_credential_target(profile)))
}

fn write_preferences(tx: &Connection, prefs: &Preferences) -> CoreResult<()> {
    tx.execute(
        "INSERT INTO preferences VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
        [serde_json::to_string(prefs).map_err(storage)?],
    )
    .map_err(storage)?;
    prune(tx, prefs)
}

fn write_bindings(
    tx: &Connection,
    bindings: &std::collections::BTreeMap<String, String>,
) -> CoreResult<()> {
    let mut chords = std::collections::BTreeSet::new();
    for (action, chord) in bindings {
        if action.is_empty()
            || action.len() > 80
            || chord.len() > 80
            || (!chord.is_empty() && !chords.insert(chord.to_lowercase()))
        {
            return Err(CoreError::Validation(
                "Keybindings contain invalid or duplicate shortcuts".into(),
            ));
        }
    }
    tx.execute("DELETE FROM keybindings", []).map_err(storage)?;
    for (action, chord) in bindings {
        tx.execute(
            "INSERT INTO keybindings VALUES(?1,?2)",
            params![action, chord],
        )
        .map_err(storage)?;
    }
    Ok(())
}

fn read_drafts(connection: &Connection) -> CoreResult<Vec<Draft>> {
    let mut q=connection.prepare("SELECT tab_id,title,sql,profile_id,updated_at FROM drafts ORDER BY updated_at DESC,tab_id").map_err(storage)?;
    q.query_map([], |r| {
        Ok(Draft {
            tab_id: r.get(0)?,
            title: r.get(1)?,
            sql: r.get(2)?,
            profile_id: r.get(3)?,
            updated_at_unix: r.get::<_, i64>(4)?.max(0) as u64,
        })
    })
    .map_err(storage)?
    .collect::<Result<_, _>>()
    .map_err(storage)
}
