use db_core::*;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Barrier, Mutex},
};

fn jar(path: &str, hash: char) -> DriverJar {
    DriverJar {
        path: path.into(),
        sha256: hash.to_string().repeat(64),
        credential_path: None,
    }
}
fn profile(name: &str) -> Profile {
    Profile {
        name: name.into(),
        driver_jars: vec![jar("missing-driver.jar", 'a')],
        secret_policy: SecretPolicy::OsStore,
        ..Default::default()
    }
}
fn legacy_database(path: &Path, profiles: &[Profile]) {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection.execute_batch("CREATE TABLE profiles(id TEXT PRIMARY KEY,body TEXT NOT NULL); CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1),body TEXT NOT NULL); CREATE TABLE secret_deletions(credential_key TEXT PRIMARY KEY); CREATE TABLE keybindings(action TEXT PRIMARY KEY,chord TEXT NOT NULL); CREATE TABLE drafts(tab_id TEXT PRIMARY KEY,title TEXT NOT NULL,sql TEXT NOT NULL,profile_id TEXT,updated_at INTEGER NOT NULL); PRAGMA user_version=2;").unwrap();
    for profile in profiles {
        // These are genuine alpha.5 fields: new catalog fields are absent.
        let mut value = serde_json::to_value(profile).unwrap();
        value.as_object_mut().unwrap().remove("driver_id");
        value.as_object_mut().unwrap().remove("driver_revision");
        connection
            .execute(
                "INSERT INTO profiles VALUES(?1,?2)",
                rusqlite::params![profile.id, value.to_string()],
            )
            .unwrap();
    }
}
#[derive(Default)]
struct Secrets(Mutex<BTreeMap<String, String>>);
impl SecretStore for Secrets {
    fn get(&self, key: &str) -> CoreResult<Option<Credentials>> {
        Ok(self.0.lock().unwrap().get(key).map(Credentials::new))
    }
    fn set(&self, key: &str, value: &Credentials) -> CoreResult<()> {
        self.0
            .lock()
            .unwrap()
            .insert(key.into(), value.expose().into());
        Ok(())
    }
    fn delete(&self, key: &str) -> CoreResult<()> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

#[test]
fn alpha5_migration_deduplicates_exact_ordered_registration_without_loading_files_or_losing_anchors()
 {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite3");
    let mut first = profile("first");
    first.driver_jars = vec![
        jar("missing-driver.jar", 'a'),
        jar("missing-dependency.jar", 'b'),
    ];
    first.driver_jars[0].credential_path = Some("alpha4/original.jar".into());
    let mut same = first.clone();
    same.id = uuid::Uuid::new_v4().to_string();
    same.name = "same".into();
    same.driver_jars[0].credential_path = Some("another-original.jar".into());
    let mut originals = vec![first.clone(), same];
    for mode in 0..7 {
        let mut p = first.clone();
        p.id = uuid::Uuid::new_v4().to_string();
        p.name = format!("different-{mode}");
        match mode {
            0 => p.driver_jars.reverse(),
            1 => p.driver_jars[0].sha256 = "c".repeat(64),
            2 => p.driver_jars[0].path = "other-dir/missing-driver.jar".into(),
            3 => p.driver_class = "other.Driver".into(),
            4 => {
                p.jdbc_url = "jdbc:neo4j://localhost:7687".into();
                p.public_properties.clear();
            }
            5 => {
                p.jdbc_url = "jdbc:cassandra://localhost:9042/keyspace".into();
                p.public_properties.clear();
            }
            6 => {
                p.jdbc_url = "jdbc:oracle:thin:@host:1521:ORCL".into();
                p.public_properties.clear();
            }
            _ => unreachable!(),
        }
        originals.push(p);
    }
    legacy_database(&path, &originals);
    let keys: Vec<_> = originals.iter().map(Profile::credential_key).collect();
    let store = Store::open(&path).unwrap();
    let migrated = store.profiles().unwrap();
    assert_eq!(migrated.len(), originals.len());
    assert_eq!(store.drivers().unwrap().len(), originals.len() - 1);
    for (old, key) in originals.iter().zip(keys) {
        let loaded = migrated.iter().find(|p| p.id == old.id).unwrap();
        assert_eq!(loaded.credential_key(), key);
        assert_eq!(loaded.driver_jars, old.driver_jars);
        assert_eq!(loaded.username, old.username);
        assert_eq!(loaded.jdbc_url, old.jdbc_url);
        assert_eq!(loaded.public_properties, old.public_properties);
        assert_eq!(loaded.driver_revision, 1);
    }
    let first = migrated.iter().find(|p| p.id == originals[0].id).unwrap();
    let same = migrated.iter().find(|p| p.id == originals[1].id).unwrap();
    assert_eq!(first.driver_id, same.driver_id);
    for driver in store.drivers().unwrap() {
        assert!(
            driver
                .driver_jars
                .iter()
                .all(|j| j.credential_path.is_none())
        );
    }
    assert!(store.pending_secret_deletions().unwrap().is_empty());
    let backup = temp
        .path()
        .read_dir()
        .unwrap()
        .map(|p| p.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "bak"))
        .unwrap();
    let backup = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        backup
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        backup
            .query_row("SELECT count(*) FROM profiles", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        originals.len() as i64
    );
}

#[test]
fn failed_catalog_migration_rolls_back_original_rows_and_keeps_readable_backup() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite3");
    legacy_database(&path, &[profile("valid")]);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute("INSERT INTO profiles VALUES('broken','{invalid json')", [])
        .unwrap();
    assert!(Store::open(&path).is_err());
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name='driver_definitions'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT body FROM profiles WHERE id='broken'", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
        "{invalid json"
    );
    assert!(
        temp.path().read_dir().unwrap().any(|p| p
            .unwrap()
            .path()
            .extension()
            .is_some_and(|e| e == "bak"))
    );
}

#[test]
fn shared_relocation_preserves_each_os_secret_then_changed_code_retires_both_and_stale_saves_cannot_repin()
 {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("state.sqlite3")).unwrap();
    let secrets = Secrets::default();
    let mut cache = CredentialCache::default();
    let paths: Vec<_> = ["first.jar", "second.jar", "moved.jar"]
        .iter()
        .map(|name| temp.path().join(name))
        .collect();
    for path in &paths {
        std::fs::write(path, b"PK\x03\x04same binary").unwrap();
    }
    let mut first = profile("first");
    first.driver_jars = vec![DriverJar::register(&paths[0]).unwrap()];
    first = store.save_registered_profile(&first).unwrap();
    let mut second = profile("second");
    second.driver_jars = vec![DriverJar::register(&paths[1]).unwrap()];
    second = store.save_registered_profile(&second).unwrap();
    let second_key = second.credential_key();
    second.driver_id = first.driver_id.clone();
    second = store.resolve_profile_driver(&second).unwrap();
    second = store.save_registered_profile(&second).unwrap();
    assert_eq!(second.credential_key(), second_key);
    store
        .remember_password(&first, Credentials::new("one"), &mut cache, &secrets)
        .unwrap();
    store
        .remember_password(&second, Credentials::new("two"), &mut cache, &secrets)
        .unwrap();
    let keys = [first.credential_key(), second.credential_key()];
    let stale = first.clone();
    let mut driver = store
        .drivers()
        .unwrap()
        .into_iter()
        .find(|d| Some(&d.id) == first.driver_id.as_ref())
        .unwrap();
    let old_definition = driver.clone();
    driver.driver_jars = vec![DriverJar::register(&paths[2]).unwrap()];
    driver = store.save_driver(&driver).unwrap();
    assert!(store.save_driver(&old_definition).is_err());
    std::fs::remove_file(&paths[0]).unwrap();
    std::fs::remove_file(&paths[1]).unwrap();
    for (id, password, key) in [(&first.id, "one", &keys[0]), (&second.id, "two", &keys[1])] {
        let resolved = store
            .profiles()
            .unwrap()
            .into_iter()
            .find(|p| &p.id == id)
            .unwrap();
        assert_eq!(&resolved.credential_key(), key);
        assert_eq!(
            resolved.driver_jars[0].path,
            paths[2].canonicalize().unwrap()
        );
        assert_eq!(
            store
                .saved_password(&resolved, &cache, &secrets)
                .unwrap()
                .unwrap()
                .expose(),
            password
        );
        resolved.connection_options(password).unwrap();
    }
    let mut renamed_stale = stale.clone();
    renamed_stale.name = "renamed stale form".into();
    let saved = store.save_registered_profile(&renamed_stale).unwrap();
    assert_eq!(
        saved.driver_jars,
        store.resolve_profile_driver(&first).unwrap().driver_jars
    );
    assert!(store.pending_secret_deletions().unwrap().is_empty());
    std::fs::write(&paths[2], b"PK\x03\x04different code").unwrap();
    let mut repinned = store
        .profiles()
        .unwrap()
        .into_iter()
        .find(|p| p.id == first.id)
        .unwrap();
    repinned.driver_jars = vec![DriverJar::register(&paths[2]).unwrap()];
    assert!(store.save_registered_profile(&repinned).is_err());
    assert!(
        store
            .resolve_profile_driver(&first)
            .unwrap()
            .connection_options("one")
            .is_err()
    );
    driver.driver_jars = repinned.driver_jars;
    store.save_driver(&driver).unwrap();
    for p in store.profiles().unwrap() {
        assert!(
            store
                .saved_password(&p, &cache, &secrets)
                .unwrap()
                .is_none()
        );
        assert!(p.driver_jars.iter().all(|j| j.credential_path.is_none()));
    }
    assert!(
        store
            .saved_password(&stale, &cache, &secrets)
            .unwrap()
            .is_none()
    );
    let queued = store.pending_secret_deletions().unwrap();
    assert_eq!(queued.len(), 2);
    assert!(keys.iter().all(|key| queued.contains(key)));
    let stale_saved = store.save_registered_profile(&stale).unwrap();
    assert_ne!(
        stale_saved.driver_jars[0].sha256,
        stale.driver_jars[0].sha256
    );
    store.cleanup_secrets(&secrets).unwrap();
    assert!(keys.iter().all(|key| secrets.get(key).unwrap().is_none()));
}

#[test]
fn catalog_crud_defaults_scope_and_explicit_alternative_binding() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("state.sqlite3")).unwrap();
    let p = store.save_registered_profile(&profile("saved")).unwrap();
    let first = store.default_driver("postgresql").unwrap().unwrap();
    assert_eq!(store.driver_usage(&first.id).unwrap().len(), 1);
    assert!(store.delete_driver(&first.id).is_err());
    let mut alternative = DriverDefinition::new(
        "postgresql",
        "Version two",
        "org.postgresql.Driver",
        vec![jar("second.jar", 'b')],
    );
    alternative.is_default = true;
    alternative = store.save_driver(&alternative).unwrap();
    assert_eq!(
        store.default_driver("postgresql").unwrap().unwrap().id,
        alternative.id
    );
    assert_eq!(
        store.profiles().unwrap()[0].driver_id,
        Some(first.id.clone())
    );
    assert!(store.save_driver(&first).is_err());
    let neo = store
        .save_driver(&DriverDefinition::new(
            "neo4j",
            "Version two",
            "org.neo4j.jdbc.Neo4jDriver",
            vec![jar("second.jar", 'b')],
        ))
        .unwrap();
    assert!(neo.is_default);
    assert!(
        store
            .save_driver(&DriverDefinition::new(
                "postgresql",
                "version TWO",
                "org.postgresql.Driver",
                vec![jar("third.jar", 'c')]
            ))
            .is_err()
    );
    let mut rebound = p.clone();
    rebound.driver_id = Some(neo.id.clone());
    assert!(store.resolve_profile_driver(&rebound).is_err());
    rebound.driver_id = Some(alternative.id.clone());
    rebound = store.resolve_profile_driver(&rebound).unwrap();
    store.save_registered_profile(&rebound).unwrap();
    assert!(store.driver_usage(&first.id).unwrap().is_empty());
    store.delete_driver(&first.id).unwrap();
    assert_eq!(store.default_driver("neo4j").unwrap().unwrap().id, neo.id);
    store.delete_driver(&neo.id).unwrap();
    assert!(store.default_driver("neo4j").unwrap().is_none());
    assert_eq!(
        store.default_driver("postgresql").unwrap().unwrap().id,
        alternative.id
    );
}

#[test]
fn concurrent_migration_and_compare_and_swap_allow_only_one_shared_edit() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite3");
    legacy_database(&path, &[profile("legacy")]);
    let barrier = Arc::new(Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                Store::open(path).unwrap().drivers().unwrap()
            })
        })
        .collect();
    let lists: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(
        lists
            .iter()
            .all(|drivers| drivers.len() == 1 && drivers[0].id == lists[0][0].id)
    );
    for backup in temp
        .path()
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "bak"))
    {
        let snapshot = rusqlite::Connection::open(&backup).unwrap();
        let version: i64 = snapshot
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert!(
            backup
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains(&format!(".v{version}-"))
        );
        assert_eq!(
            snapshot
                .query_row("SELECT count(*) FROM profiles", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    let stale = lists[0][0].clone();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let path = path.clone();
            let mut driver = stale.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut store = Store::open(path).unwrap();
                driver.name = format!("edit-{index}");
                barrier.wait();
                store.save_driver(&driver).is_ok()
            })
        })
        .collect();
    assert_eq!(
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count(),
        1
    );
}

#[test]
fn readers_never_observe_mixed_shared_driver_revisions_and_concurrent_defaults_remain_unique() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store.save_profile(&profile("first")).unwrap();
    store.save_profile(&profile("second")).unwrap();
    let driver = store.drivers().unwrap().remove(0);
    let alternative = store
        .save_driver(&DriverDefinition::new(
            "postgresql",
            "alternate",
            "org.postgresql.Driver",
            vec![jar("alternate.jar", 'b')],
        ))
        .unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let reader_path = path.clone();
    let reader_barrier = barrier.clone();
    let reader = std::thread::spawn(move || {
        let store = Store::open(reader_path).unwrap();
        reader_barrier.wait();
        for _ in 0..100 {
            let profiles = store.profiles().unwrap();
            assert_eq!(profiles.len(), 2);
            assert_eq!(profiles[0].driver_revision, profiles[1].driver_revision);
            assert_eq!(
                profiles[0].driver_jars[0].path,
                profiles[1].driver_jars[0].path
            );
            assert_eq!(
                profiles[0].driver_jars[0].sha256,
                profiles[1].driver_jars[0].sha256
            );
        }
    });
    barrier.wait();
    let mut edited = driver.clone();
    for index in 0..30 {
        edited.driver_jars[0].path = format!("move-{index}.jar").into();
        edited = store.save_driver(&edited).unwrap();
    }
    reader.join().unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let setters: Vec<_> = [driver.id, alternative.id]
        .into_iter()
        .map(|id| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut store = Store::open(path).unwrap();
                barrier.wait();
                for _ in 0..10 {
                    store.set_default_driver(&id).unwrap();
                }
            })
        })
        .collect();
    for setter in setters {
        setter.join().unwrap();
    }
    assert_eq!(
        store
            .drivers()
            .unwrap()
            .into_iter()
            .filter(|d| d.is_default)
            .count(),
        1
    );
}

#[test]
fn old_inline_callers_cannot_revert_a_shared_edit_but_explicit_alternative_is_allowed() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("state.sqlite3")).unwrap();
    let legacy = profile("original caller");
    store.save_profile(&legacy).unwrap();
    let mut shared = store.drivers().unwrap().remove(0);
    shared.driver_class = "org.postgresql.NewDriver".into();
    store.save_driver(&shared).unwrap();
    assert!(store.save_profile(&legacy).is_err());
    let mut current = store.profiles().unwrap().remove(0);
    current.driver_id = None; // Explicit manual alternative retains the current revision.
    current.driver_class = "org.postgresql.AlternativeDriver".into();
    let rebound = store.save_registered_profile(&current).unwrap();
    assert_ne!(rebound.driver_id, Some(shared.id));
    assert_eq!(rebound.driver_class, "org.postgresql.AlternativeDriver");
}

#[test]
fn alpha5_default_package_class_and_long_custom_subprotocol_migrate_with_identical_validation() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite3");
    let mut profiles = Vec::new();
    for subprotocol in ["custom+graph.2-x".to_owned(), "x".repeat(300)] {
        let mut p = profile("custom driver");
        p.jdbc_url = format!("jdbc:{subprotocol}://localhost/database");
        p.public_properties.clear();
        p.driver_class = "Driver".into();
        p.driver_jars[0].path = "".into(); // alpha.5 registration validation did not read paths.
        p.validate().unwrap();
        profiles.push(p);
    }
    legacy_database(&path, &profiles);
    let store = Store::open(&path).unwrap();
    for old in profiles {
        let loaded = store
            .profiles()
            .unwrap()
            .into_iter()
            .find(|p| p.id == old.id)
            .unwrap();
        assert_eq!(loaded.credential_key(), old.credential_key());
        let definition = store
            .drivers()
            .unwrap()
            .into_iter()
            .find(|d| Some(&d.id) == loaded.driver_id.as_ref())
            .unwrap();
        assert_eq!(definition.driver_class, "Driver");
        assert_eq!(definition.dbms, old.dbms());
        definition.validate().unwrap();
    }
}

#[test]
fn profile_and_catalog_row_body_identity_mismatch_is_rejected_without_repair() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("legacy.sqlite3");
    legacy_database(&path, &[profile("identity")]);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute("UPDATE profiles SET id='different-row-key'", [])
        .unwrap();
    assert!(Store::open(&path).is_err());
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    let path = temp.path().join("catalog.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let p = store.save_registered_profile(&profile("bound")).unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    let driver = store.drivers().unwrap().remove(0);
    let mut corrupt = driver.clone();
    corrupt.id = uuid::Uuid::new_v4().to_string();
    connection
        .execute(
            "UPDATE driver_definitions SET body=?1",
            [serde_json::to_string(&corrupt).unwrap()],
        )
        .unwrap();
    assert!(store.drivers().is_err());
    assert!(store.resolve_profile_driver(&p).is_err());
    connection
        .execute(
            "UPDATE driver_definitions SET body=?1",
            [serde_json::to_string(&driver).unwrap()],
        )
        .unwrap();
    connection
        .execute("UPDATE profiles SET id='different-row-key'", [])
        .unwrap();
    assert!(store.profiles().is_err());
    assert!(store.delete_profile("different-row-key").is_err());
}
