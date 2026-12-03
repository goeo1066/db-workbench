//! Explicit fixture only: real JDBC table metadata, safe updates, independent observer.
use db_core::{jdbc::*, *};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
fn wait(worker: &ConnectionWorker) -> EventKind {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(e) = worker.poll() {
            if matches!(e.kind, EventKind::Connected { .. }) {
                assert_eq!(
                    e.state.transaction,
                    TransactionState::ManualIdle,
                    "new worksheet must start manual without a test-side mode change"
                );
            }
            return e.kind;
        }
        assert!(Instant::now() < deadline, "actor timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn run(w: &ConnectionWorker, c: Command) -> EventKind {
    w.submit(c).unwrap();
    wait(w)
}
fn execute(w: &ConnectionWorker, sql: &str) -> QueryResult {
    match run(
        w,
        Command::Execute {
            sql: sql.into(),
            parameters: vec![],
            options: Default::default(),
        },
    ) {
        EventKind::Executed(r) => r,
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("wrong event"),
    }
}
fn rows(r: QueryResult) -> Vec<Vec<Value>> {
    match r {
        QueryResult::Rows { page, .. } => page.rows,
        _ => panic!("expected rows"),
    }
}
fn load(w: &ConnectionWorker) -> (TableSchema, Vec<Vec<Value>>) {
    match run(
        w,
        Command::LoadTable {
            identity: TableIdentity {
                catalog: None,
                schema: String::new(),
                table: "cell fixture".into(),
            },
            options: Default::default(),
        },
    ) {
        EventKind::TableLoaded { schema, result } => (schema, rows(result)),
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("wrong event"),
    }
}
fn apply(
    w: &ConnectionWorker,
    s: TableSchema,
    original: &[Vec<Value>],
    d: CellDrafts,
) -> EventKind {
    let refresh = d.reread(&s, original).unwrap();
    let updates = d.updates(&s, original).unwrap();
    run(
        w,
        Command::ApplyTable {
            updates,
            refresh,
            options: Default::default(),
        },
    )
}
#[test]
#[ignore = "requires explicit Java/worker and SQLite JDBC fixture; only creates private temp DB"]
fn sqlite_real_table_apply_is_atomic_and_does_not_commit_other_sql() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("cell fixture.sqlite");
    let runtime = RuntimePaths::discover().unwrap().config();
    let profile = Profile {
        jdbc_url: format!("jdbc:sqlite:{}", database.display()),
        username: String::new(),
        driver_class: "org.sqlite.JDBC".into(),
        driver_jars: vec![
            DriverJar::register(PathBuf::from(
                std::env::var("DB_WORKBENCH_TEST_SQLITE_JAR").unwrap(),
            ))
            .unwrap(),
        ],
        public_properties: Default::default(),
        ..Default::default()
    };
    let (driver, options) = profile.connection_options("").unwrap();
    let mut observer = Session::connect(runtime.clone(), driver, options).unwrap();
    for sql in [
        "CREATE TABLE \"cell fixture\"(a INTEGER,b INTEGER,note TEXT,qty INTEGER CHECK(qty>0),PRIMARY KEY(a,b))",
        "INSERT INTO \"cell fixture\" VALUES(1,1,'old',1),(1,2,NULL,2)",
        "CREATE TABLE prior_work(value INTEGER)",
        "INSERT INTO prior_work VALUES(0)",
    ] {
        observer.execute(sql, &[], Default::default()).unwrap();
    }
    let worker = ConnectionWorker::connect(runtime, profile, Credentials::new(""));
    assert!(matches!(wait(&worker), EventKind::Connected { .. }));
    let (schema, original) = load(&worker);
    assert!(
        schema.readonly_reason.is_none(),
        "{:?}",
        schema.readonly_reason
    );
    assert_eq!(schema.primary_key, vec![0, 1]);
    let mut drafts = CellDrafts::default();
    drafts
        .stage(&schema, &original, 0, 2, Value::Text("한글 ' value".into()))
        .unwrap();
    drafts
        .stage(&schema, &original, 1, 2, Value::Text(String::new()))
        .unwrap();
    match apply(&worker, schema, &original, drafts) {
        EventKind::TableApplied {
            outcome: ApplyOutcome::Applied { rows: 2 },
            refreshed: Ok(result),
        } => assert_eq!(rows(result).len(), 2),
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("wrong apply event"),
    }
    assert_eq!(
        rows(
            observer
                .execute(
                    "SELECT note FROM \"cell fixture\" WHERE b=1",
                    &[],
                    Default::default()
                )
                .unwrap()
        ),
        vec![vec![Value::Text("old".into())]]
    );
    assert!(matches!(
        run(&worker, Command::Commit),
        EventKind::Committed
    ));
    assert_eq!(
        rows(
            observer
                .execute(
                    "SELECT note FROM \"cell fixture\" ORDER BY b",
                    &[],
                    Default::default()
                )
                .unwrap()
        ),
        vec![
            vec![Value::Text("한글 ' value".into())],
            vec![Value::Text(String::new())]
        ]
    );
    execute(&worker, "UPDATE prior_work SET value=7");
    let (schema, original) = load(&worker);
    let mut drafts = CellDrafts::default();
    drafts
        .stage(
            &schema,
            &original,
            0,
            2,
            Value::Text("must rollback".into()),
        )
        .unwrap();
    drafts
        .stage(&schema, &original, 1, 3, Value::Int32(-1))
        .unwrap();
    assert!(matches!(
        apply(&worker, schema, &original, drafts),
        EventKind::Failed(_)
    ));
    assert_eq!(
        rows(execute(&worker, "SELECT value FROM prior_work")),
        vec![vec![Value::Int32(7)]]
    );
    assert_eq!(
        rows(execute(
            &worker,
            "SELECT note FROM \"cell fixture\" WHERE b=1"
        )),
        vec![vec![Value::Text("한글 ' value".into())]]
    );
    assert!(matches!(
        run(&worker, Command::Rollback),
        EventKind::RolledBack
    ));
    assert_eq!(
        rows(
            observer
                .execute("SELECT value FROM prior_work", &[], Default::default())
                .unwrap()
        ),
        vec![vec![Value::Int32(0)]]
    );
    assert!(matches!(
        run(
            &worker,
            Command::Close {
                policy: ClosePolicy::RollbackPending
            }
        ),
        EventKind::Closed
    ));
    observer.close(ClosePolicy::RollbackPending).unwrap();
}

fn load_identity(w: &ConnectionWorker, schema: &str) -> (TableSchema, Vec<Vec<Value>>) {
    match run(
        w,
        Command::LoadTable {
            identity: TableIdentity {
                catalog: None,
                schema: schema.into(),
                table: "cell fixture".into(),
            },
            options: Default::default(),
        },
    ) {
        EventKind::TableLoaded { schema, result } => (schema, rows(result)),
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("wrong event"),
    }
}
#[test]
#[ignore = "requires a disposable loopback PostgreSQL fixture; creates/drops UUID-only schemas"]
fn postgres_table_conflicts_preserve_other_columns_and_prior_work() {
    let url = std::env::var("JDBC_TEST_URL").unwrap();
    assert!(
        url.starts_with("jdbc:postgresql://localhost:")
            || url.starts_with("jdbc:postgresql://127.0.0.1:")
    );
    let runtime = RuntimePaths::discover().unwrap().config();
    let password = std::env::var("JDBC_TEST_PASSWORD").unwrap();
    let mut profile = Profile {
        jdbc_url: url,
        username: std::env::var("JDBC_TEST_USER").unwrap(),
        driver_jars: vec![
            DriverJar::register(PathBuf::from(
                std::env::var("JDBC_TEST_DRIVER_JAR").unwrap(),
            ))
            .unwrap(),
        ],
        ..Default::default()
    };
    profile.public_properties.insert(
        "sslrootcert".into(),
        std::env::var("JDBC_TEST_SSLROOTCERT").unwrap(),
    );
    let (driver, options) = profile.connection_options(&password).unwrap();
    let mut observer = Session::connect(runtime.clone(), driver, options).unwrap();
    let name = format!("cell_{}", uuid::Uuid::new_v4().simple());
    let other = format!("{name}_other");
    let table = format!("\"{name}\".\"cell fixture\"");
    for schema in [&name, &other] {
        for sql in [
            format!("CREATE SCHEMA \"{schema}\""),
            format!(
                "CREATE TABLE \"{schema}\".\"cell fixture\"(a INTEGER,b INTEGER,note TEXT,qty INTEGER CHECK(qty>0),amount NUMERIC(25,5),PRIMARY KEY(a,b))"
            ),
            format!(
                "INSERT INTO \"{schema}\".\"cell fixture\" VALUES(1,1,'old',1,1.00000),(1,2,'second',2,NULL)"
            ),
        ] {
            observer.execute(&sql, &[], Default::default()).unwrap();
        }
    }
    observer
        .execute(
            &format!("CREATE TABLE \"{name}\".prior_work(value INTEGER)"),
            &[],
            Default::default(),
        )
        .unwrap();
    observer
        .execute(
            &format!("INSERT INTO \"{name}\".prior_work VALUES(0)"),
            &[],
            Default::default(),
        )
        .unwrap();
    let worker = ConnectionWorker::connect(runtime, profile, Credentials::new(password));
    assert!(matches!(wait(&worker), EventKind::Connected { .. }));
    let (s, original) = load_identity(&worker, &name);
    let mut d = CellDrafts::default();
    d.stage(&s, &original, 0, 2, Value::Text("would overwrite".into()))
        .unwrap();
    observer
        .execute(
            &format!("UPDATE {table} SET note='external' WHERE b=1"),
            &[],
            Default::default(),
        )
        .unwrap();
    match apply(&worker, s, &original, d) {
        EventKind::TableApplied {
            outcome:
                ApplyOutcome::Conflict {
                    index: 0,
                    affected: Some(0),
                },
            refreshed: Ok(result),
        } => assert_eq!(rows(result)[0][2], Value::Text("external".into())),
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("same-cell conflict expected"),
    }
    let (s, original) = load_identity(&worker, &name);
    let mut d = CellDrafts::default();
    d.stage(&s, &original, 0, 2, Value::Text("한글 safe".into()))
        .unwrap();
    d.stage(
        &s,
        &original,
        0,
        4,
        Value::Decimal("12345678901234567890.00100".into()),
    )
    .unwrap();
    observer
        .execute(
            &format!("UPDATE {table} SET qty=9 WHERE b=1"),
            &[],
            Default::default(),
        )
        .unwrap();
    match apply(&worker, s, &original, d) {
        EventKind::TableApplied {
            outcome: ApplyOutcome::Applied { rows: 1 },
            refreshed: Ok(result),
        } => {
            let data = rows(result);
            assert_eq!(data[0][3], Value::Int32(9));
            assert_eq!(
                data[0][4],
                Value::Decimal("12345678901234567890.00100".into())
            );
        }
        EventKind::Failed(e) => panic!("{e}"),
        _ => panic!("apply expected"),
    }
    assert_eq!(
        rows(
            observer
                .execute(
                    &format!("SELECT note FROM {table} WHERE b=1"),
                    &[],
                    Default::default()
                )
                .unwrap()
        ),
        vec![vec![Value::Text("external".into())]]
    );
    assert!(matches!(
        run(&worker, Command::Commit),
        EventKind::Committed
    ));
    assert_eq!(
        rows(
            observer
                .execute(
                    &format!("SELECT note FROM {table} WHERE b=1"),
                    &[],
                    Default::default()
                )
                .unwrap()
        ),
        vec![vec![Value::Text("한글 safe".into())]]
    );
    execute(
        &worker,
        &format!("UPDATE \"{name}\".prior_work SET value=7"),
    );
    let (s, original) = load_identity(&worker, &name);
    let mut d = CellDrafts::default();
    d.stage(&s, &original, 0, 2, Value::Text("rollback first".into()))
        .unwrap();
    d.stage(&s, &original, 1, 2, Value::Text("rollback second".into()))
        .unwrap();
    observer
        .execute(
            &format!("DELETE FROM {table} WHERE b=2"),
            &[],
            Default::default(),
        )
        .unwrap();
    assert!(matches!(
        apply(&worker, s, &original, d),
        EventKind::TableApplied {
            outcome: ApplyOutcome::Conflict {
                index: 1,
                affected: Some(0)
            },
            ..
        }
    ));
    assert_eq!(
        rows(execute(
            &worker,
            &format!("SELECT note FROM {table} WHERE b=1")
        )),
        vec![vec![Value::Text("한글 safe".into())]]
    );
    assert_eq!(
        rows(execute(
            &worker,
            &format!("SELECT value FROM \"{name}\".prior_work")
        )),
        vec![vec![Value::Int32(7)]]
    );
    assert!(matches!(
        run(&worker, Command::Rollback),
        EventKind::RolledBack
    ));
    assert_eq!(
        rows(
            observer
                .execute(
                    &format!("SELECT note FROM \"{other}\".\"cell fixture\" WHERE b=1"),
                    &[],
                    Default::default()
                )
                .unwrap()
        ),
        vec![vec![Value::Text("old".into())]]
    );
    assert!(matches!(
        run(
            &worker,
            Command::Close {
                policy: ClosePolicy::RollbackPending
            }
        ),
        EventKind::Closed
    ));
    for schema in [&name, &other] {
        observer
            .execute(
                &format!("DROP SCHEMA \"{schema}\" CASCADE"),
                &[],
                Default::default(),
            )
            .unwrap();
    }
    observer.close(ClosePolicy::RollbackPending).unwrap();
}
