//! SQLite catalog operations share the profile/credential-outbox transaction.
use super::{Store, registered_profile, storage};
use crate::{CoreError, CoreResult, DriverDefinition, Profile, SecretPolicy};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

fn invalid(message: &str) -> CoreError {
    CoreError::Validation(message.into())
}

type DefinitionRow = (String, String, String, bool, String);
fn definition_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DefinitionRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}
fn checked_definition(
    (id, dbms, name, is_default, body): DefinitionRow,
) -> CoreResult<DriverDefinition> {
    let driver: DriverDefinition = serde_json::from_str(&body).map_err(storage)?;
    driver.validate()?;
    if driver.id != id
        || driver.dbms != dbms
        || driver.name != name
        || driver.is_default != is_default
        || driver.revision == 0
        || driver
            .driver_jars
            .iter()
            .any(|j| j.credential_path.is_some())
    {
        return Err(storage("driver catalog row/body mismatch"));
    }
    Ok(driver)
}
pub(super) fn definitions(connection: &Connection) -> CoreResult<Vec<DriverDefinition>> {
    let mut query = connection
        .prepare(
            "SELECT id,dbms,name,is_default,body FROM driver_definitions ORDER BY dbms,name,id",
        )
        .map_err(storage)?;
    query
        .query_map([], definition_row)
        .map_err(storage)?
        .map(|row| checked_definition(row.map_err(storage)?))
        .collect()
}
fn definition(connection: &Connection, id: &str) -> CoreResult<DriverDefinition> {
    let row = connection
        .query_row(
            "SELECT id,dbms,name,is_default,body FROM driver_definitions WHERE id=?1",
            [id],
            definition_row,
        )
        .optional()
        .map_err(storage)?;
    checked_definition(
        row.ok_or_else(|| invalid("The selected driver definition no longer exists"))?,
    )
}
pub(super) fn raw_profiles(connection: &Connection) -> CoreResult<Vec<Profile>> {
    let mut query = connection
        .prepare("SELECT id,body FROM profiles ORDER BY id")
        .map_err(storage)?;
    query
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(storage)?
        .map(|row| {
            let (id, body) = row.map_err(storage)?;
            let profile: Profile = serde_json::from_str(&body).map_err(storage)?;
            if profile.id != id {
                return Err(storage("profile row/body mismatch"));
            }
            Ok(profile)
        })
        .collect()
}
fn write_profile(connection: &Connection, profile: &Profile) -> CoreResult<()> {
    connection
        .execute(
            "INSERT INTO profiles VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![profile.id, serde_json::to_string(profile).map_err(storage)?],
        )
        .map_err(storage)?;
    Ok(())
}
pub(super) fn preserve_credentials(
    connection: &Connection,
    old: &Profile,
    profile: &mut Profile,
) -> CoreResult<()> {
    // Anchors belong to this profile only and are never copied from a definition.
    for jar in &mut profile.driver_jars {
        jar.credential_path = None;
    }
    if old.secret_policy == profile.secret_policy
        && profile.secret_policy != SecretPolicy::Never
        && old.same_credential_target(profile)
    {
        for (jar, previous) in profile.driver_jars.iter_mut().zip(&old.driver_jars) {
            let original = previous.credential_path.as_ref().unwrap_or(&previous.path);
            if &jar.path != original {
                jar.credential_path = Some(original.clone());
            }
        }
    }
    if old.secret_policy == SecretPolicy::OsStore
        && (old.credential_key() != profile.credential_key()
            || profile.secret_policy != SecretPolicy::OsStore)
    {
        connection
            .execute(
                "INSERT OR IGNORE INTO secret_deletions VALUES(?1)",
                [old.credential_key()],
            )
            .map_err(storage)?;
    }
    Ok(())
}
fn same_registration(profile: &Profile, driver: &DriverDefinition) -> bool {
    profile.dbms() == driver.dbms
        && profile.driver_class == driver.driver_class
        && profile
            .driver_jars
            .iter()
            .map(|j| (&j.path, &j.sha256))
            .eq(driver.driver_jars.iter().map(|j| (&j.path, &j.sha256)))
}
fn apply(profile: &mut Profile, driver: &DriverDefinition) -> CoreResult<()> {
    if profile.dbms() != driver.dbms {
        return Err(invalid("Choose a driver for this connection's JDBC DBMS"));
    }
    let previous = profile.clone();
    profile.driver_id = Some(driver.id.clone());
    profile.driver_revision = driver.revision;
    profile.driver_class = driver.driver_class.clone();
    profile.driver_jars = driver.driver_jars.clone();
    for jar in &mut profile.driver_jars {
        jar.credential_path = None;
    }
    if previous.same_credential_target(profile) && previous.secret_policy != SecretPolicy::Never {
        for (jar, old) in profile.driver_jars.iter_mut().zip(&previous.driver_jars) {
            let anchor = old.credential_path.as_ref().unwrap_or(&old.path);
            if &jar.path != anchor {
                jar.credential_path = Some(anchor.clone());
            }
        }
    }
    Ok(())
}
pub(super) fn resolve(connection: &Connection, profile: &Profile) -> CoreResult<Profile> {
    let mut resolved = profile.clone();
    if let Some(id) = &profile.driver_id {
        apply(&mut resolved, &definition(connection, id)?)?;
        // Prefer the persisted identity when this is a stale UI snapshot.
        if let Some(old) = registered_profile(connection, &profile.id)?
            && old.secret_policy == resolved.secret_policy
            && old.same_credential_target(&resolved)
        {
            for (jar, previous) in resolved.driver_jars.iter_mut().zip(&old.driver_jars) {
                let anchor = previous.credential_path.as_ref().unwrap_or(&previous.path);
                jar.credential_path = if &jar.path != anchor {
                    Some(anchor.clone())
                } else {
                    None
                };
            }
        }
    }
    resolved.validate()?;
    Ok(resolved)
}
fn write_definition(connection: &Connection, driver: &DriverDefinition) -> CoreResult<()> {
    if connection.query_row("SELECT EXISTS(SELECT 1 FROM driver_definitions WHERE dbms=?1 AND name=?2 COLLATE NOCASE AND id<>?3)",
        params![driver.dbms,driver.name,driver.id], |row| row.get::<_,bool>(0)).map_err(storage)? {
        return Err(invalid("A driver with this name already exists for this DBMS"));
    }
    connection.execute("INSERT INTO driver_definitions VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET dbms=excluded.dbms,name=excluded.name,is_default=excluded.is_default,body=excluded.body",
        params![driver.id,driver.dbms,driver.name,driver.is_default,serde_json::to_string(driver).map_err(storage)?]).map_err(storage)?;
    Ok(())
}
fn fan_out(connection: &Connection, driver: &DriverDefinition) -> CoreResult<()> {
    for old in raw_profiles(connection)?
        .into_iter()
        .filter(|p| p.driver_id.as_deref() == Some(&driver.id))
    {
        let mut next = old.clone();
        apply(&mut next, driver)?;
        preserve_credentials(connection, &old, &mut next)?;
        next.validate()?;
        write_profile(connection, &next)?;
    }
    Ok(())
}
fn revise(driver: &mut DriverDefinition) -> CoreResult<()> {
    driver.revision = driver
        .revision
        .checked_add(1)
        .ok_or_else(|| invalid("Driver revision limit reached"))?;
    Ok(())
}
fn unset_other_default(connection: &Connection, selected: &DriverDefinition) -> CoreResult<()> {
    for mut driver in definitions(connection)?
        .into_iter()
        .filter(|d| d.dbms == selected.dbms && d.id != selected.id && d.is_default)
    {
        driver.is_default = false;
        revise(&mut driver)?;
        write_definition(connection, &driver)?;
        fan_out(connection, &driver)?;
    }
    Ok(())
}
fn insert_legacy(connection: &Connection, profile: &Profile) -> CoreResult<DriverDefinition> {
    let drivers = definitions(connection)?;
    if let Some(driver) = drivers.iter().find(|d| same_registration(profile, d)) {
        return Ok(driver.clone());
    }
    let dbms = profile.dbms();
    let number = drivers.iter().filter(|d| d.dbms == dbms).count() + 1;
    let mut candidate = number;
    let name = loop {
        let label: String = dbms.chars().take(64).collect();
        let name = format!("{label} driver {candidate}");
        if !drivers
            .iter()
            .any(|d| d.dbms == dbms && d.name.eq_ignore_ascii_case(&name))
        {
            break name;
        }
        candidate += 1;
    };
    let mut driver = DriverDefinition::new(
        dbms,
        name,
        profile.driver_class.clone(),
        profile.driver_jars.clone(),
    );
    for jar in &mut driver.driver_jars {
        jar.credential_path = None;
    }
    driver.is_default = !drivers.iter().any(|d| d.dbms == driver.dbms);
    driver.revision = 1;
    driver.validate()?;
    write_definition(connection, &driver)?;
    Ok(driver)
}

pub(super) fn bind_for_save(
    connection: &Connection,
    incoming: &Profile,
    old: Option<&Profile>,
) -> CoreResult<Profile> {
    let mut profile = incoming.clone();
    if let Some(id) = &incoming.driver_id {
        let driver = definition(connection, id)?;
        if incoming.driver_revision > driver.revision {
            return Err(invalid("Invalid future driver revision"));
        }
        let previously_bound = old.is_some_and(|p| p.driver_id.as_deref() == Some(id));
        if previously_bound
            && incoming.driver_revision == driver.revision
            && !same_registration(incoming, &driver)
        {
            return Err(invalid(
                "Edit the shared driver definition or explicitly choose another driver",
            ));
        }
        // A stale snapshot must never overwrite a shared driver or repin its JARs.
        apply(&mut profile, &driver)?;
    } else {
        profile.validate()?;
        if let Some(old) = old
            && let Some(id) = &old.driver_id
        {
            let current = definition(connection, id)?;
            if current.revision > 1
                && incoming.driver_revision != current.revision
                && !same_registration(incoming, &current)
            {
                return Err(invalid(
                    "This connection's shared driver changed; reload or explicitly choose another driver",
                ));
            }
        }
        let driver = insert_legacy(connection, &profile)?;
        apply(&mut profile, &driver)?;
    }
    profile.validate()?;
    Ok(profile)
}

pub(super) fn migrate(connection: &mut Connection) -> CoreResult<()> {
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage)?;
    let current: i64 = tx
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(storage)?;
    if current == 3 {
        return Ok(());
    }
    if current != 2 {
        return Err(storage("unexpected catalog migration version"));
    }
    tx.execute_batch("CREATE TABLE driver_definitions(id TEXT PRIMARY KEY,dbms TEXT NOT NULL,name TEXT NOT NULL COLLATE NOCASE,is_default INTEGER NOT NULL CHECK(is_default IN(0,1)),body TEXT NOT NULL,UNIQUE(dbms,name)); CREATE UNIQUE INDEX driver_default_per_dbms ON driver_definitions(dbms) WHERE is_default=1;").map_err(storage)?;
    for mut profile in raw_profiles(&tx)? {
        profile.validate()?;
        let driver = insert_legacy(&tx, &profile)?;
        // Do not touch the existing inline registration or per-profile anchors.
        profile.driver_id = Some(driver.id);
        profile.driver_revision = driver.revision;
        write_profile(&tx, &profile)?;
    }
    tx.execute_batch("PRAGMA user_version=3;")
        .map_err(storage)?;
    tx.commit().map_err(storage)
}

impl Store {
    pub fn drivers(&self) -> CoreResult<Vec<DriverDefinition>> {
        definitions(&self.connection)
    }
    pub fn default_driver(&self, dbms: &str) -> CoreResult<Option<DriverDefinition>> {
        Ok(self
            .drivers()?
            .into_iter()
            .find(|d| d.dbms == dbms && d.is_default))
    }
    pub fn driver_usage(&self, id: &str) -> CoreResult<Vec<Profile>> {
        Ok(self
            .profiles()?
            .into_iter()
            .filter(|p| p.driver_id.as_deref() == Some(id))
            .collect())
    }
    pub fn resolve_profile_driver(&self, profile: &Profile) -> CoreResult<Profile> {
        let tx =
            rusqlite::Transaction::new_unchecked(&self.connection, TransactionBehavior::Deferred)
                .map_err(storage)?;
        resolve(&tx, profile)
    }
    pub fn save_driver(&mut self, incoming: &DriverDefinition) -> CoreResult<DriverDefinition> {
        incoming.validate()?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let drivers = definitions(&tx)?;
        let old = drivers.iter().find(|d| d.id == incoming.id);
        if old.is_some_and(|d| d.revision != incoming.revision)
            || (old.is_none() && incoming.revision != 0)
        {
            return Err(invalid(
                "The shared driver changed in another window; reload before saving",
            ));
        }
        if old.is_some_and(|d| d.dbms != incoming.dbms) {
            return Err(invalid("Create a new definition to change a driver's DBMS"));
        }
        let mut driver = incoming.clone();
        driver.name = driver.name.trim().to_owned();
        for jar in &mut driver.driver_jars {
            jar.credential_path = None;
        }
        if !drivers.iter().any(|d| d.dbms == driver.dbms) {
            driver.is_default = true;
        }
        if old.is_some_and(|d| d.is_default) && !driver.is_default {
            return Err(invalid(
                "Choose another default driver before clearing this default",
            ));
        }
        revise(&mut driver)?;
        if driver.is_default {
            unset_other_default(&tx, &driver)?;
        }
        write_definition(&tx, &driver)?;
        fan_out(&tx, &driver)?;
        tx.commit().map_err(storage)?;
        Ok(driver)
    }
    pub fn set_default_driver(&mut self, id: &str) -> CoreResult<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let mut driver = definition(&tx, id)?;
        if !driver.is_default {
            unset_other_default(&tx, &driver)?;
            driver.is_default = true;
            revise(&mut driver)?;
            write_definition(&tx, &driver)?;
            fan_out(&tx, &driver)?;
        }
        tx.commit().map_err(storage)
    }
    pub fn delete_driver(&mut self, id: &str) -> CoreResult<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let old = definition(&tx, id)?;
        if raw_profiles(&tx)?
            .iter()
            .any(|p| p.driver_id.as_deref() == Some(id))
        {
            return Err(invalid(
                "This driver is used by saved connections; choose another driver for them first",
            ));
        }
        let alternatives: Vec<_> = definitions(&tx)?
            .into_iter()
            .filter(|d| d.dbms == old.dbms && d.id != old.id)
            .collect();
        if old.is_default && !alternatives.is_empty() {
            return Err(invalid(
                "Choose another default driver before removing this driver",
            ));
        }
        tx.execute("DELETE FROM driver_definitions WHERE id=?1", [id])
            .map_err(storage)?;
        tx.commit().map_err(storage)
    }
}
