use db_core::jdbc::*;
use db_core::*;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
fn profile() -> Profile {
    Profile {
        driver_jars: vec![DriverJar {
            path: "registered.jar".into(),
            sha256: "a".repeat(64),
            credential_path: None,
        }],
        ..Default::default()
    }
}
fn column() -> Column {
    Column {
        ordinal: 1,
        name: "value".into(),
        label: "value".into(),
        jdbc_type: 12,
        type_name: "text".into(),
        nullable: Some(true),
        precision: 0,
        scale: 0,
    }
}
#[test]
fn rejects_secrets_and_unknown_options_before_persistence() {
    for suffix in [
        "?password=hunter2",
        "?PaSsWoRd=x",
        "?%70assword=x",
        "?token=x",
        "?sslfactory=evil.Class",
    ] {
        let mut p = profile();
        p.jdbc_url.push_str(suffix);
        assert!(p.validate().is_err());
    }
    let mut p = profile();
    p.jdbc_url = "jdbc:postgresql://user:secret@localhost/db".into();
    assert!(p.validate().is_err());
    p = profile();
    p.public_properties
        .insert("password".into(), "secret".into());
    assert!(p.validate().is_err());
    assert!(!format!("{p:?}").contains("secret"));
    assert_eq!(
        format!("{:?}", Credentials::new("sensitive")),
        "Credentials([REDACTED])"
    );
}
#[test]
fn credentials_are_bound_to_target_but_not_display_name() {
    let mut p = profile();
    let original = p.credential_key();
    p.name = "Renamed".into();
    assert_eq!(original, p.credential_key());
    p.username = "another_user".into();
    assert_ne!(original, p.credential_key());
    let previous = p.credential_key();
    p.jdbc_url = "jdbc:postgresql://another-host/database".into();
    assert_ne!(previous, p.credential_key());
    assert_eq!(profile().ssl_mode(), "verify-full");
}
#[test]
fn sqlite_round_trip_and_secret_deletion_outbox_are_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let mut p = profile();
    p.secret_policy = SecretPolicy::OsStore;
    let key = p.credential_key();
    store.save_profile(&p).unwrap();
    p.jdbc_url = "jdbc:postgresql://other-host/postgres".into();
    store.save_profile(&p).unwrap();
    assert_eq!(store.pending_secret_deletions().unwrap(), vec![key]);
    let prefs = Preferences {
        theme: Theme::Dark,
        ..Default::default()
    };
    store.save_preferences(&prefs).unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.profiles().unwrap()[0].jdbc_url, p.jdbc_url);
    assert_eq!(store.preferences().unwrap().theme, Theme::Dark);
    store.delete_profile(&p.id).unwrap();
    assert!(store.profiles().unwrap().is_empty());
    assert_eq!(store.pending_secret_deletions().unwrap().len(), 2);
    assert_eq!(store.cleanup_secrets(&FailingSecrets).unwrap(), 2);
    assert_eq!(store.cleanup_secrets(&MemorySecrets::default()).unwrap(), 0);
}
#[test]
fn concurrent_first_opens_preserve_every_registered_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("한글 작업 폴더").join("상태.sqlite3");
    let start = std::sync::Barrier::new(6);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            let path = &path;
            let start = &start;
            scope.spawn(move || {
                start.wait();
                let mut store = Store::open(path).unwrap();
                store.save_profile(&profile()).unwrap();
            });
        }
    });
    assert_eq!(Store::open(path).unwrap().profiles().unwrap().len(), 6);
}

#[test]
fn rejects_newer_unrecognized_and_corrupt_databases_without_reset() {
    let dir = tempfile::tempdir().unwrap();
    let newer = dir.path().join("newer.db");
    let con = rusqlite::Connection::open(&newer).unwrap();
    con.execute_batch("PRAGMA user_version=9; CREATE TABLE sentinel(value TEXT); INSERT INTO sentinel VALUES('preserve');").unwrap();
    drop(con);
    assert!(Store::open(&newer).is_err());
    let con = rusqlite::Connection::open(&newer).unwrap();
    assert_eq!(
        con.query_row("SELECT value FROM sentinel", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "preserve"
    );
    let unknown = dir.path().join("unknown.db");
    rusqlite::Connection::open(&unknown)
        .unwrap()
        .execute_batch("CREATE TABLE existing(value TEXT)")
        .unwrap();
    assert!(Store::open(unknown).is_err());
    let corrupt = dir.path().join("corrupt.db");
    std::fs::write(&corrupt, b"not a database").unwrap();
    assert!(Store::open(&corrupt).is_err());
    assert_eq!(std::fs::read(corrupt).unwrap(), b"not a database");
}
#[derive(Default)]
struct MemorySecrets(Mutex<BTreeMap<String, String>>);
impl SecretStore for MemorySecrets {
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
struct FailingSecrets;

#[test]
fn relocating_a_legacy_driver_keeps_the_original_os_entry_across_saves_and_restarts() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("profiles.db");
    let mut store = Store::open(&file).unwrap();
    let mut legacy = profile();
    legacy.driver_jars[0].path = "alpha4-original.jar".into();
    legacy.secret_policy = SecretPolicy::OsStore;
    // This digest uses the alpha.4 wire format, including the old path.
    let key = format!(
        "{}:6597c262e35b95a31bbd119a5e4329b20d2ad1cd629bd6506952f3ba340f8e8e",
        legacy.id
    );
    let body = serde_json::to_string(&legacy).unwrap();
    assert!(!body.contains("credential_path"));
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute(
            "INSERT INTO profiles(id,body) VALUES(?1,?2)",
            rusqlite::params![legacy.id, body],
        )
        .unwrap();
    let secrets = MemorySecrets::default();
    secrets.set(&key, &Credentials::new("fixture")).unwrap();
    let cache = CredentialCache::default();
    let mut edited = legacy.clone();
    for path in [
        "moved-a.jar",
        "이동 b.jar",
        "alpha4-original.jar",
        "moved-c.jar",
    ] {
        edited.driver_jars = legacy.driver_jars.clone();
        edited.driver_jars[0].path = path.into();
        // Blank-password Test runs against the draft before Save.
        assert_eq!(
            store
                .saved_password(&edited, &cache, &secrets)
                .unwrap()
                .unwrap()
                .expose(),
            "fixture"
        );
        let saved = store.save_registered_profile(&edited).unwrap();
        assert_eq!(saved.credential_key(), key);
        assert_eq!(saved.driver_jars[0].path, std::path::Path::new(path));
        assert!(store.pending_secret_deletions().unwrap().is_empty());
        drop(store);
        store = Store::open(&file).unwrap();
        let loaded = store.profiles().unwrap().remove(0);
        assert_eq!(loaded.credential_key(), key);
        assert_eq!(
            store
                .saved_password(&loaded, &cache, &secrets)
                .unwrap()
                .unwrap()
                .expose(),
            "fixture"
        );
    }
    // Replacing the binary at the same location is a different executable.
    edited.driver_jars[0].sha256 = "b".repeat(64);
    assert!(
        store
            .saved_password(&edited, &cache, &secrets)
            .unwrap()
            .is_none()
    );
    store.save_profile(&edited).unwrap();
    assert_eq!(store.pending_secret_deletions().unwrap(), vec![key.clone()]);
    store.cleanup_secrets(&secrets).unwrap();
    assert!(secrets.get(&key).unwrap().is_none());
}

#[test]
fn session_password_follows_identical_jars_but_not_a_reordered_classpath_or_changed_target() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path().join("profiles.db")).unwrap();
    let mut edited = profile();
    let mut dependency = edited.driver_jars[0].clone();
    dependency.sha256 = "b".repeat(64);
    dependency.path = "dependency.jar".into();
    edited.driver_jars.push(dependency);
    edited.secret_policy = SecretPolicy::UntilExit;
    let mut cache = CredentialCache::default();
    store.save_profile(&edited).unwrap();
    store
        .remember_password(
            &edited,
            Credentials::new("session"),
            &mut cache,
            &FailingSecrets,
        )
        .unwrap();
    edited.driver_jars[0].path = "new-driver.jar".into();
    edited.driver_jars[1].path = "new-dependency.jar".into();
    let saved = store.save_registered_profile(&edited).unwrap();
    cache.retain_profile(&saved);
    assert_eq!(
        store
            .saved_password(&edited, &cache, &FailingSecrets)
            .unwrap()
            .unwrap()
            .expose(),
        "session"
    );
    let mut reordered = edited.clone();
    reordered.driver_jars.swap(0, 1);
    assert!(
        store
            .saved_password(&reordered, &cache, &FailingSecrets)
            .unwrap()
            .is_none()
    );
    edited.username = "another-user".into();
    assert!(
        store
            .saved_password(&edited, &cache, &FailingSecrets)
            .unwrap()
            .is_none()
    );
    store.save_profile(&edited).unwrap();
    assert!(
        store
            .remember_password(
                &saved,
                Credentials::new("stale"),
                &mut cache,
                &FailingSecrets
            )
            .is_err()
    );
}
impl SecretStore for FailingSecrets {
    fn get(&self, _: &str) -> CoreResult<Option<Credentials>> {
        Err(CoreError::SecretStore)
    }
    fn set(&self, _: &str, _: &Credentials) -> CoreResult<()> {
        Err(CoreError::SecretStore)
    }
    fn delete(&self, _: &str) -> CoreResult<()> {
        Err(CoreError::SecretStore)
    }
}
#[test]
fn credential_policy_never_falls_back_to_disk() {
    let mut cache = CredentialCache::default();
    let mut p = profile();
    cache
        .remember(&p, Credentials::new("secret"), &FailingSecrets)
        .unwrap();
    assert!(cache.retrieve(&p, &FailingSecrets).unwrap().is_none());
    p.secret_policy = SecretPolicy::UntilExit;
    cache
        .remember(&p, Credentials::new("secret"), &FailingSecrets)
        .unwrap();
    assert_eq!(
        cache
            .retrieve(&p, &FailingSecrets)
            .unwrap()
            .unwrap()
            .expose(),
        "secret"
    );
    p.jdbc_url = "jdbc:postgresql://new-target/postgres".into();
    assert!(cache.retrieve(&p, &FailingSecrets).unwrap().is_none());
    p.secret_policy = SecretPolicy::OsStore;
    assert!(
        cache
            .remember(&p, Credentials::new("secret"), &FailingSecrets)
            .is_err()
    );
}
#[test]
fn bounded_results_preserve_exact_types_and_report_truncation() {
    let mut result = ResultBuffer::new(vec![column()], 2, 10000);
    let page = Page {
        rows: vec![
            vec![Value::Int64(9007199254740993)],
            vec![Value::Decimal("12345678901234567890.0010".into())],
            vec![Value::Null],
        ],
        has_more: false,
        limit_reached: false,
        rows_read: 3,
    };
    assert_eq!(
        result.append(page).unwrap(),
        AppendOutcome {
            accepted_rows: 2,
            limited: true
        }
    );
    assert!(result.limited());
    assert!(!result.has_more());
    assert_eq!(value_text(&result.rows()[0][0]), "9007199254740993");
    assert_eq!(
        value_text(&result.rows()[1][0]),
        "12345678901234567890.0010"
    );
    assert!(
        result
            .append(Page {
                rows: vec![],
                has_more: false,
                limit_reached: false,
                rows_read: 3
            })
            .is_err()
    );
    let mut tiny = ResultBuffer::new(vec![column()], 10, 8);
    assert!(
        tiny.append(Page {
            rows: vec![vec![Value::Text("payload".into())]],
            has_more: true,
            limit_reached: false,
            rows_read: 1
        })
        .unwrap()
        .limited
    );
    assert!(tiny.rows().is_empty());
}
#[test]
fn clipboard_preserves_null_empty_and_tsv_escaping() {
    assert_eq!(
        copy_tsv(&[vec![
            Value::Null,
            Value::Text("".into()),
            Value::Text("\\N".into()),
            Value::Text("a\tb\n\"c".into())
        ]]),
        "\\N\t\"\"\t\"\\N\"\t\"a\tb\n\"\"c\""
    );
    assert_eq!(format_cell(&Value::Text("한글😀".into()), 4), "한…");
    assert_eq!(format_cell(&Value::Null, 20), "NULL");
    assert_eq!(format_cell(&Value::Text("".into()), 20), "''");
    assert_eq!(
        format_cell(&Value::Text("한".repeat(350000)), 16),
        "한한한한한…"
    );
}
#[test]
fn quoted_metadata_identifiers_do_not_form_extra_sql() {
    assert_eq!(
        table_preview_sql("a\"b", "select;drop", 5).unwrap(),
        "SELECT * FROM \"a\"\"b\".\"select;drop\" LIMIT 5"
    );
    assert!(table_preview_sql("x", "y", 0).is_err());
    assert!(quote_identifier("a\0b").is_err());
    assert_eq!(metadata_exact_pattern("a_%\\b"), "a\\_\\%\\\\b");
}
#[test]
fn driver_hash_changes_require_reregistration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("driver.jar");
    std::fs::write(&path, b"PK\x03\x04fixture").unwrap();
    let jar = DriverJar::register(&path).unwrap();
    jar.verify().unwrap();
    std::fs::write(&path, b"PK\x03\x04changed").unwrap();
    assert!(jar.verify().is_err());
}
#[test]
fn runtime_paths_never_depend_on_current_directory() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join(if cfg!(windows) {
        "DB App.app/Contents"
    } else {
        "한글 App.app/Contents"
    });
    std::fs::create_dir_all(base.join("MacOS")).unwrap();
    std::fs::create_dir_all(base.join("Resources/runtime/bin")).unwrap();
    std::fs::create_dir_all(base.join("Resources/worker")).unwrap();
    let executable = base.join("MacOS/db-workbench");
    let java =
        base.join("Resources/runtime/bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" });
    std::fs::write(&java, b"fixture").unwrap();
    std::fs::write(base.join("Resources/worker/jdbc-worker.jar"), b"fixture").unwrap();
    assert_eq!(
        RuntimePaths::for_executable(&executable).unwrap().java_path,
        java
    );
    std::fs::remove_file(java).unwrap();
    assert!(RuntimePaths::for_executable(&executable).is_err());
}
struct FakeControl {
    cancelled: Arc<AtomicBool>,
}
impl SessionControl for FakeControl {
    fn cancel(&self) -> jdbc::Result<CancelReceipt> {
        self.cancelled.store(true, Ordering::Release);
        Ok(CancelReceipt {
            operation_id: Some("test".into()),
            status: CancelStatus::Requested,
        })
    }
    fn force_close(&self) -> jdbc::Result<()> {
        self.cancelled.store(true, Ordering::Release);
        Ok(())
    }
}
struct FakeBackend {
    cancelled: Arc<AtomicBool>,
    state: SessionState,
}
impl SessionBackend for FakeBackend {
    fn perform(&mut self, command: Command) -> CoreResult<EventKind> {
        match command {
            Command::Execute { .. } => {
                let started = Instant::now();
                while !self.cancelled.load(Ordering::Acquire)
                    && started.elapsed() < Duration::from_secs(3)
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(EventKind::Executed(QueryResult::Update {
                    affected: Some(0),
                }))
            }
            Command::Close { .. } => {
                self.state.connection = ConnectionState::Closed;
                Ok(EventKind::Closed)
            }
            _ => Ok(EventKind::Committed),
        }
    }
    fn state(&self) -> SessionState {
        self.state
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn control(&self) -> Arc<dyn SessionControl> {
        Arc::new(FakeControl {
            cancelled: self.cancelled.clone(),
        })
    }
}
fn next_event(worker: &ConnectionWorker) -> WorkerEvent {
    let start = Instant::now();
    loop {
        if let Some(event) = worker.poll() {
            return event;
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "worker event deadline"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn actor_stays_nonblocking_and_cancel_ack_does_not_overwrite_completion() {
    let worker = ConnectionWorker::with_backend(Box::new(FakeBackend {
        cancelled: Arc::new(AtomicBool::new(false)),
        state: SessionState {
            connection: ConnectionState::Ready,
            transaction: TransactionState::AutoCommit,
        },
    }));
    assert!(matches!(
        next_event(&worker).kind,
        EventKind::Connected { .. }
    ));
    let start = Instant::now();
    let id = worker
        .submit(Command::Execute {
            sql: "SELECT test".into(),
            parameters: vec![],
            options: Default::default(),
        })
        .unwrap();
    assert!(start.elapsed() < Duration::from_millis(100));
    assert!(matches!(
        worker.submit(Command::Commit),
        Err(CoreError::Busy)
    ));
    worker.cancel().unwrap();
    let events = [next_event(&worker), next_event(&worker)];
    assert!(
        events
            .iter()
            .any(|e| e.job_id == id && matches!(e.kind, EventKind::Executed(_)))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, EventKind::CancelAcknowledged(_)))
    );
    assert!(!worker.is_busy());
    worker
        .submit(Command::Close {
            policy: ClosePolicy::RollbackPending,
        })
        .unwrap();
    assert!(matches!(next_event(&worker).kind, EventKind::Closed));
    assert!(worker.is_closed());
}
#[test]
fn invalid_preferences_and_duplicate_shortcuts_leave_previous_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("state.db")).unwrap();
    let prefs = Preferences {
        row_limit: 0,
        ..Default::default()
    };
    assert!(store.save_preferences(&prefs).is_err());
    assert_eq!(store.preferences().unwrap().row_limit, 10000);
    let map = BTreeMap::from([
        ("execute".into(), "cmd-enter".into()),
        ("cancel".into(), "cmd-enter".into()),
    ]);
    assert!(store.save_keybindings(&map).is_err());
    assert!(store.keybindings().unwrap().is_empty());
}
#[test]
#[ignore = "Requires an interactive native macOS/Windows credential store"]
fn native_secret_round_trip() {
    let key = format!("test:{}", uuid::Uuid::new_v4());
    let store = NativeSecrets;
    store
        .set(&key, &Credentials::new("temporary-test-canary"))
        .unwrap();
    assert_eq!(
        store.get(&key).unwrap().unwrap().expose(),
        "temporary-test-canary"
    );
    store
        .set(&key, &Credentials::new("updated-test-canary"))
        .unwrap();
    assert_eq!(
        store.get(&key).unwrap().unwrap().expose(),
        "updated-test-canary"
    );
    store.delete(&key).unwrap();
    assert!(store.get(&key).unwrap().is_none());
}

#[test]
fn draft_recovery_survives_restart_respects_retention_and_disables_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = Store::open(&path).unwrap();
    let draft = Draft {
        tab_id: "alpha".into(),
        title: "Worksheet".into(),
        sql: "SELECT '한글'".into(),
        profile_id: None,
        updated_at_unix: 0,
    };
    assert!(store.save_draft(&draft).is_err());
    let enabled = Preferences {
        recovery_enabled: true,
        ..Default::default()
    };
    store.save_preferences(&enabled).unwrap();
    store.save_draft(&draft).unwrap();
    drop(store);
    let a = Store::open(&path).unwrap();
    let b = Store::open(&path).unwrap();
    assert_eq!(a.drafts().unwrap()[0].sql, draft.sql);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE drafts SET updated_at=0", [])
        .unwrap();
    assert!(b.drafts().unwrap().is_empty());
    a.save_draft(&draft).unwrap();
    b.save_preferences(&Preferences::default()).unwrap();
    assert!(a.save_draft(&draft).is_err());
    assert!(a.drafts().unwrap().is_empty());
}

#[test]
fn migration_backs_up_a_readable_v1_snapshot_and_preserves_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite3");
    let con = rusqlite::Connection::open(&path).unwrap();
    con.execute_batch(r#"PRAGMA user_version=1; CREATE TABLE profiles(id TEXT PRIMARY KEY,body TEXT NOT NULL); CREATE TABLE secret_deletions(credential_key TEXT PRIMARY KEY); CREATE TABLE keybindings(action TEXT PRIMARY KEY,chord TEXT NOT NULL); CREATE TABLE preferences(id INTEGER PRIMARY KEY,body TEXT); INSERT INTO preferences VALUES(1,'{"theme":"dark","page_rows":10,"row_limit":1000,"result_bytes":65536,"editor_font_size":15.0}');"#).unwrap();
    drop(con);
    let store = Store::open(&path).unwrap();
    let prefs = store.preferences().unwrap();
    assert_eq!(prefs.theme, Theme::Dark);
    assert_eq!(prefs.max_active_sessions, 4);
    assert!(!prefs.recovery_enabled);
    let backup = dir
        .path()
        .read_dir()
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|s| s.to_string_lossy().contains(".v1-"))
        })
        .unwrap();
    let backup = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        backup
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        backup
            .query_row("SELECT count(*) FROM preferences", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn database_profiles_validate_the_driver_endpoint_and_its_properties() {
    for url in [
        "jdbc:postgresql://localhost/db?sslmode=verify-full&sslmode=disable",
        "jdbc:postgresql://localhost/db?sslmode=disable",
        "jdbc:postgresql://localhost/db?SSLMODE=disable",
    ] {
        let mut p = profile();
        p.jdbc_url = url.into();
        assert!(p.validate().is_err());
    }
    for (url, driver, dialect) in [
        (
            "jdbc:sqlite::memory:",
            "org.sqlite.JDBC",
            SqlDialect::SQLite,
        ),
        (
            "jdbc:oracle:thin:@//localhost:1521/test",
            "oracle.jdbc.OracleDriver",
            SqlDialect::Oracle,
        ),
        (
            "jdbc:oracle:thin:@tcps://localhost:2484/test",
            "oracle.jdbc.OracleDriver",
            SqlDialect::Oracle,
        ),
        (
            "jdbc:cassandra://localhost:9042/workbench?localdatacenter=datacenter1",
            "com.ing.data.cassandra.jdbc.CassandraDriver",
            SqlDialect::Generic,
        ),
        (
            "jdbc:neo4j://localhost:7687",
            "org.neo4j.jdbc.Neo4jDriver",
            SqlDialect::Generic,
        ),
    ] {
        let mut p = profile();
        p.jdbc_url = url.into();
        p.driver_class = driver.into();
        p.public_properties.clear();
        assert_eq!(p.dialect(), dialect);
        p.validate().unwrap();
        p.public_properties
            .insert("password".into(), "hidden".into());
        assert!(p.validate().is_err());
    }
    for url in [
        "jdbc:oracle:thin:user/pass@host:1521/test",
        "jdbc:sqlite:relative.sqlite3",
        "jdbc:neo4j://user:password@localhost/db",
        "jdbc:neo4j://localhost/db?localdatacenter=example",
        "jdbc:cassandra://localhost/db?localdatacenter=",
        "jdbc:cassandra://localhost/db?localdatacenter=dc1&localdatacenter=dc2",
        "jdbc:cassandra://localhost/db?username=login&password=secret",
        "jdbc:other://localhost/db;password=p",
    ] {
        let mut p = profile();
        p.public_properties.clear();
        p.jdbc_url = url.into();
        assert!(p.validate().is_err());
    }
    assert_eq!(
        preview_sql(SqlDialect::SQLite, None, "a\"b", 10).unwrap(),
        "SELECT * FROM \"a\"\"b\" LIMIT 10"
    );
    assert_eq!(
        preview_sql(SqlDialect::Oracle, Some("APP"), "T", 3).unwrap(),
        "SELECT * FROM \"APP\".\"T\" FETCH FIRST 3 ROWS ONLY"
    );
    assert!(preview_sql(SqlDialect::Generic, None, "unknown", 10).is_err());
}

#[test]
fn returning_to_a_retired_identity_never_reads_or_deletes_the_replacement_password() {
    #[derive(Default)]
    struct Fake(Mutex<BTreeMap<String, String>>);
    impl SecretStore for Fake {
        fn get(&self, key: &str) -> CoreResult<Option<Credentials>> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .map(Credentials::new))
        }
        fn set(&self, key: &str, pw: &Credentials) -> CoreResult<()> {
            self.0
                .lock()
                .unwrap()
                .insert(key.into(), pw.expose().into());
            Ok(())
        }
        fn delete(&self, key: &str) -> CoreResult<()> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("profile.db")).unwrap();
    let mut cache = CredentialCache::default();
    let fake = Fake::default();
    let mut p = profile();
    p.secret_policy = SecretPolicy::OsStore;
    store.save_profile(&p).unwrap();
    store
        .remember_password(&p, Credentials::new("old"), &mut cache, &fake)
        .unwrap();
    let mut other = p.clone();
    other.username = "other".into();
    store.save_profile(&other).unwrap();
    assert!(store.saved_password(&p, &cache, &fake).unwrap().is_none());
    store.save_profile(&p).unwrap();
    assert!(store.saved_password(&p, &cache, &fake).unwrap().is_none());
    store
        .remember_password(&p, Credentials::new("new"), &mut cache, &fake)
        .unwrap();
    assert_eq!(store.cleanup_secrets(&fake).unwrap(), 0);
    assert_eq!(
        store
            .saved_password(&p, &cache, &fake)
            .unwrap()
            .unwrap()
            .expose(),
        "new"
    );
}

#[test]
fn settings_allow_disabled_actions_and_rollback_draft_deletion_on_invalid_shortcuts() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("settings.db")).unwrap();
    let prefs = Preferences {
        recovery_enabled: true,
        ..Default::default()
    };
    let keys = BTreeMap::from([
        ("run".into(), String::new()),
        ("stop".into(), String::new()),
    ]);
    store.save_settings(&prefs, &keys).unwrap();
    assert_eq!(store.keybindings().unwrap(), keys);
    store
        .save_draft(&Draft {
            tab_id: "t".into(),
            title: "t".into(),
            sql: "SELECT 1".into(),
            profile_id: None,
            updated_at_unix: 0,
        })
        .unwrap();
    let conflicts = BTreeMap::from([
        ("run".into(), "ctrl-j".into()),
        ("stop".into(), "ctrl-j".into()),
    ]);
    assert!(
        store
            .save_settings(&Preferences::default(), &conflicts)
            .is_err()
    );
    assert!(store.preferences().unwrap().recovery_enabled);
    assert_eq!(store.drafts().unwrap().len(), 1);
    assert_eq!(store.keybindings().unwrap(), keys);
}

#[test]
fn oracle_wallet_profiles_store_only_local_pem_paths_and_require_verified_tcps() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = profile();
    p.jdbc_url = "jdbc:oracle:thin:@tcps://localhost:2484/service".into();
    p.driver_class = "oracle.jdbc.OracleDriver".into();
    p.public_properties.clear();
    let path = dir.path().join("인증 CA.pem");
    p.set_oracle_pem(Some(&path)).unwrap();
    p.validate().unwrap();
    assert_eq!(p.oracle_pem().unwrap(), path);
    p.jdbc_url = "jdbc:oracle:thin:@//localhost:1521/service".into();
    assert!(p.validate().is_err());
    p.jdbc_url = "jdbc:oracle:thin:@tcps://localhost:2484/service".into();
    p.public_properties.insert(
        "oracle.net.wallet_location".into(),
        "data:;base64,private-material".into(),
    );
    assert!(p.validate().is_err());
    p.set_oracle_pem(None).unwrap();
    p.public_properties
        .insert("oracle.net.ssl_server_dn_match".into(), "false".into());
    assert!(p.validate().is_err());
}

#[test]
fn concurrent_instances_only_restore_abandoned_sql_drafts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.sqlite");
    let mut first = Store::open(&path).unwrap();
    let mut second = Store::open(&path).unwrap();
    first
        .save_preferences(&Preferences {
            recovery_enabled: true,
            ..Default::default()
        })
        .unwrap();
    let draft = Draft {
        tab_id: "legacy-tab".into(),
        title: "Unsaved".into(),
        sql: "SELECT '한글'".into(),
        profile_id: None,
        updated_at_unix: 0,
    };
    first.save_draft(&draft).unwrap();
    let (first_owner, first_tabs) = first.claim_recovery().unwrap();
    assert_eq!(first_tabs.len(), 1);
    assert_ne!(first_tabs[0].tab_id, "legacy-tab");
    assert_eq!(first_tabs[0].sql, draft.sql);
    let (second_owner, second_tabs) = second.claim_recovery().unwrap();
    assert!(second_tabs.is_empty());
    let second_draft = Draft {
        tab_id: second_owner.new_tab_id(),
        sql: "SELECT 2".into(),
        ..draft.clone()
    };
    second.save_draft(&second_draft).unwrap();
    let abandoned_id = first_tabs[0].tab_id.clone();
    drop(first_owner);
    let (_third_owner, recovered) = first.claim_recovery().unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].sql, draft.sql);
    assert_ne!(recovered[0].tab_id, abandoned_id);
    // A delayed close in the old UI cannot delete the newly claimed copy.
    first.delete_draft(&abandoned_id).unwrap();
    assert_eq!(second.drafts().unwrap().len(), 2);
    second.delete_draft(&second_draft.tab_id).unwrap();
    assert_eq!(first.drafts().unwrap()[0].sql, draft.sql);
}

#[test]
fn process_exit_releases_recovery_ownership_and_restores_the_last_checkpoint() {
    const FIXTURE: &str = "DB_WORKBENCH_RECOVERY_CHILD_FIXTURE";
    if let Some(directory) = std::env::var_os(FIXTURE) {
        let directory = std::path::PathBuf::from(directory);
        let mut store = Store::open(directory.join("state.sqlite")).unwrap();
        let (owner, _) = store.claim_recovery().unwrap();
        store
            .save_draft(&Draft {
                tab_id: owner.new_tab_id(),
                title: "Interrupted worksheet".into(),
                sql: "SELECT '복구'".into(),
                profile_id: None,
                updated_at_unix: 0,
            })
            .unwrap();
        std::fs::write(directory.join("ready"), b"ready").unwrap();
        // The parent terminates this particular child after observing the checkpoint.
        // Bound the lifetime even if the parent exits early.
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path().join("state.sqlite")).unwrap();
    store
        .save_preferences(&Preferences {
            recovery_enabled: true,
            ..Default::default()
        })
        .unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "process_exit_releases_recovery_ownership_and_restores_the_last_checkpoint",
        ])
        .env(FIXTURE, directory.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !directory.path().join("ready").exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "recovery fixture exited before its checkpoint"
        );
        assert!(Instant::now() < deadline, "recovery checkpoint timed out");
        std::thread::sleep(Duration::from_millis(15));
    }
    let (_observer, during) = store.claim_recovery().unwrap();
    assert!(during.is_empty());
    child.kill().unwrap();
    child.wait().unwrap();
    let (_restarted, after) = store.claim_recovery().unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].sql, "SELECT '복구'");
}

#[test]
fn active_session_limit_is_persisted_and_old_settings_apply_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let mut prefs = store.preferences().unwrap();
    assert_eq!(prefs.max_active_sessions, 4);
    prefs.max_active_sessions = 1;
    store.save_preferences(&prefs).unwrap();
    assert_eq!(store.preferences().unwrap().max_active_sessions, 1);
    for invalid in [0, 33] {
        prefs.max_active_sessions = invalid;
        assert!(store.save_preferences(&prefs).is_err());
        assert_eq!(store.preferences().unwrap().max_active_sessions, 1);
    }
}

#[test]
fn oracle_sid_round_trip_options_store_and_credential_identity() {
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("oracle.jar");
    std::fs::write(&jar, b"PK\x03\x04registered driver fixture").unwrap();
    for host in ["db.example", "[2001:db8::10]"] {
        let mut p = profile();
        p.jdbc_url = format!("jdbc:oracle:thin:@{host}:1521:ORCL");
        p.driver_class = "oracle.jdbc.OracleDriver".into();
        p.driver_jars = vec![DriverJar::register(&jar).unwrap()];
        p.public_properties.clear();
        p.public_properties
            .insert("oracle.net.CONNECT_TIMEOUT".into(), "5000".into());
        p.username = "app".into();
        p.validate().unwrap();
        let endpoint = NetworkEndpoint::from_profile(&p).unwrap();
        assert!(endpoint.oracle_sid);
        assert!(!endpoint.oracle_tcps);
        assert_eq!(endpoint.to_jdbc_url().unwrap(), p.jdbc_url);
        let (_, options) = p.connection_options("separate-password").unwrap();
        assert_eq!(options.url, p.jdbc_url);
        assert_eq!(
            options.properties.get("password").unwrap(),
            "separate-password"
        );
        assert_eq!(
            options
                .properties
                .get("oracle.net.CONNECT_TIMEOUT")
                .unwrap(),
            "5000"
        );
        assert!(
            !options
                .properties
                .contains_key("oracle.net.ssl_server_dn_match")
        );
        assert!(
            !serde_json::to_string(&p)
                .unwrap()
                .contains("separate-password")
        );
        let sid_key = p.credential_key();
        let mut store = Store::open(dir.path().join("profiles.sqlite3")).unwrap();
        p.secret_policy = SecretPolicy::OsStore;
        store.save_profile(&p).unwrap();
        let loaded = store
            .profiles()
            .unwrap()
            .into_iter()
            .find(|item| item.id == p.id)
            .unwrap();
        assert_eq!(loaded.jdbc_url, p.jdbc_url);
        assert!(NetworkEndpoint::from_profile(&loaded).unwrap().oracle_sid);
        let mut service = endpoint.clone();
        service.oracle_sid = false;
        p.jdbc_url = service.to_jdbc_url().unwrap();
        assert_ne!(sid_key, p.credential_key());
        assert!(!NetworkEndpoint::from_profile(&p).unwrap().oracle_sid);
        store.save_profile(&p).unwrap();
        assert!(store.pending_secret_deletions().unwrap().contains(&sid_key));
        let mut secure = endpoint;
        secure.oracle_tcps = true;
        assert!(
            secure
                .to_jdbc_url()
                .unwrap_err()
                .to_string()
                .contains("TCP only")
        );
    }
}

#[test]
fn oracle_sid_rejects_credentials_properties_malformed_and_tcps_shortcuts() {
    for address in [
        "host:1521:",
        "host:0:ORCL",
        "host:65536:ORCL",
        "host:ORCL",
        "user:secret@host:1521:ORCL",
        "@host:1521:ORCL",
        "host:1521/old/..:ORCL",
        "host:+1521:ORCL",
        "host:1521:ORCL?password=secret",
        "host:1521:ORCL#fragment",
        "host:1521:ORCL/path",
        "host:1521:ORCL;option=x",
        "::1:1521:ORCL",
        "tcps://host:2484:ORCL",
        "tcp://host:1521:ORCL",
        "host:1521:(DESCRIPTION=x)",
        " host:1521:ORCL",
    ] {
        let mut p = profile();
        p.public_properties.clear();
        p.jdbc_url = format!("jdbc:oracle:thin:@{address}");
        p.driver_class = "oracle.jdbc.OracleDriver".into();
        assert!(p.validate().is_err(), "accepted {address}");
        assert!(
            NetworkEndpoint::from_profile(&p).is_none(),
            "parsed {address}"
        );
    }
    let mut p = profile();
    p.jdbc_url = "jdbc:oracle:thin:@host:1521:ORCL".into();
    p.driver_class = "oracle.jdbc.OracleDriver".into();
    for (key, value) in [
        ("password", "secret"),
        ("oracle.net.ssl_server_dn_match", "false"),
        ("oracle.net.wallet_location", "file:///tmp/wallet.pem"),
        ("unknown", "x"),
    ] {
        p.public_properties.clear();
        p.public_properties.insert(key.into(), value.into());
        assert!(p.validate().is_err());
    }
}

#[test]
fn delayed_session_password_write_cannot_replace_a_changed_or_deleted_profile() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("auth.db")).unwrap();
    let mut cache = CredentialCache::default();
    let mut old = profile();
    old.secret_policy = SecretPolicy::UntilExit;
    store.save_profile(&old).unwrap();
    store
        .remember_password(
            &old,
            Credentials::new("synthetic-old"),
            &mut cache,
            &FailingSecrets,
        )
        .unwrap();
    let mut current = old.clone();
    current.username = "synthetic-new-user".into();
    store.save_profile(&current).unwrap();
    store
        .remember_password(
            &current,
            Credentials::new("synthetic-current"),
            &mut cache,
            &FailingSecrets,
        )
        .unwrap();
    assert!(
        store
            .remember_password(
                &old,
                Credentials::new("late-success"),
                &mut cache,
                &FailingSecrets
            )
            .is_err()
    );
    assert_eq!(
        store
            .saved_password(&current, &cache, &FailingSecrets)
            .unwrap()
            .unwrap()
            .expose(),
        "synthetic-current"
    );
    assert!(
        store
            .saved_password(&old, &cache, &FailingSecrets)
            .unwrap()
            .is_none()
    );
    store.delete_profile(&current.id).unwrap();
    assert!(
        store
            .remember_password(
                &current,
                Credentials::new("after-delete"),
                &mut cache,
                &FailingSecrets
            )
            .is_err()
    );
    assert!(
        store
            .saved_password(&current, &cache, &FailingSecrets)
            .unwrap()
            .is_none()
    );
}

#[test]
fn failed_secure_store_write_preserves_the_previous_saved_value() {
    struct FailSet<'a>(&'a MemorySecrets);
    impl SecretStore for FailSet<'_> {
        fn get(&self, key: &str) -> CoreResult<Option<Credentials>> {
            self.0.get(key)
        }
        fn set(&self, _: &str, _: &Credentials) -> CoreResult<()> {
            Err(CoreError::SecretStore)
        }
        fn delete(&self, key: &str) -> CoreResult<()> {
            self.0.delete(key)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("auth.db")).unwrap();
    let mut cache = CredentialCache::default();
    let secrets = MemorySecrets(Mutex::new(BTreeMap::new()));
    let mut p = profile();
    p.secret_policy = SecretPolicy::OsStore;
    store.save_profile(&p).unwrap();
    store
        .remember_password(
            &p,
            Credentials::new("synthetic-original"),
            &mut cache,
            &secrets,
        )
        .unwrap();
    assert!(
        store
            .remember_password(
                &p,
                Credentials::new("synthetic-replacement"),
                &mut cache,
                &FailSet(&secrets)
            )
            .is_err()
    );
    assert_eq!(
        store
            .saved_password(&p, &cache, &secrets)
            .unwrap()
            .unwrap()
            .expose(),
        "synthetic-original"
    );
}

#[test]
fn metadata_patterns_use_the_validated_driver_escape() {
    let identifier = "한_/%\\name";
    assert_eq!(
        metadata_exact_pattern_for_dialect(identifier, jdbc::SqlDialect::Oracle),
        "한/_///%\\name"
    );
    for dialect in [
        jdbc::SqlDialect::PostgreSql,
        jdbc::SqlDialect::SQLite,
        jdbc::SqlDialect::Generic,
    ] {
        assert_eq!(
            metadata_exact_pattern_for_dialect(identifier, dialect),
            metadata_exact_pattern(identifier)
        );
    }
}
