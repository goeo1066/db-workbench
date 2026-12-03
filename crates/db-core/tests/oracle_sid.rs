//! Opt-in disposable Oracle Free test; never uses a user database.
use db_core::{jdbc::*, *};
use std::{collections::BTreeMap, time::Duration};

fn profile(name: &str, sid: bool) -> Profile {
    let endpoint = NetworkEndpoint {
        dialect: SqlDialect::Oracle,
        host: "127.0.0.1".into(),
        port: std::env::var("ORACLE_SID_TEST_PORT")
            .expect("isolated fixture port")
            .parse()
            .unwrap(),
        database: name.into(),
        oracle_tcps: false,
        oracle_sid: sid,
    };
    let profile = Profile {
        jdbc_url: endpoint.to_jdbc_url().unwrap(),
        username: "C##JDBC_SID".into(),
        driver_class: "oracle.jdbc.OracleDriver".into(),
        driver_jars: vec![
            DriverJar::register(std::env::var("JDBC_TEST_ORACLE_JAR").expect("pinned driver"))
                .unwrap(),
        ],
        public_properties: BTreeMap::new(),
        ..Default::default()
    };
    assert_eq!(NetworkEndpoint::from_profile(&profile).unwrap(), endpoint);
    profile.validate().unwrap();
    profile
}
fn connect(profile: &Profile) -> Result<Session> {
    let (driver, options) = profile
        .connection_options(&std::env::var("ORACLE_SID_TEST_PASSWORD").expect("synthetic password"))
        .unwrap();
    Session::connect(runtime(), driver, options)
}
#[test]
#[ignore = "requires disposable Oracle Free fixture; no user endpoints"]
fn generated_sid_reaches_cdb_and_service_reaches_pdb() {
    for (name, sid, container) in [("FREE", true, "CDB$ROOT"), ("FREEPDB1", false, "FREEPDB1")] {
        let profile = profile(name, sid);
        let mut session = connect(&profile).expect("isolated Oracle connection");
        let result = session.execute("SELECT SYS_CONTEXT('USERENV', 'INSTANCE_NAME'), SYS_CONTEXT('USERENV', 'CON_NAME'), 1 FROM dual", &[], ExecuteOptions::default()).unwrap();
        let QueryResult::Rows { page, .. } = result else {
            panic!("expected rows")
        };
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0][0], Value::Text("FREE".into()));
        assert_eq!(page.rows[0][1], Value::Text(container.into()));
        assert_eq!(page.rows[0][2], Value::Decimal("1".into()));
        session.close(ClosePolicy::RollbackPending).unwrap();
        println!(
            "Oracle URL mode={} identifier={} instance=FREE container={} SELECT1=pass",
            if sid { "SID" } else { "service" },
            name,
            container
        );
    }
    for sid in ["FREEPDB1", "INVALIDSID"] {
        let error = match connect(&profile(sid, true)) {
            Ok(mut session) => {
                session.close(ClosePolicy::RollbackPending).unwrap();
                panic!("service/invalid name must not be accepted as a SID")
            }
            Err(error) => error,
        };
        assert_eq!(
            error.vendor_code,
            Some(12505),
            "expected listener SID rejection"
        );
        println!(
            "SID={} rejected: SQLState={:?}, vendor={:?}",
            sid, error.sql_state, error.vendor_code
        );
    }
}

fn runtime() -> RuntimeConfig {
    RuntimeConfig {
        java_path: std::env::var("JDBC_TEST_JAVA")
            .expect("reduced runtime")
            .into(),
        worker_jar: std::env::var("JDBC_TEST_WORKER")
            .expect("built worker")
            .into(),
        request_timeout: Duration::from_secs(15),
        ..Default::default()
    }
}
fn wait(worker: &ConnectionWorker) -> WorkerEvent {
    let start = std::time::Instant::now();
    loop {
        if let Some(event) = worker.poll() {
            return event;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "worksheet worker deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires disposable Oracle Free fixture; no user endpoints"]
fn worksheet_forwards_terminator_without_changing_literals_comments_or_binds() {
    for (name, sid) in [("FREE", true), ("FREEPDB1", false)] {
        let worker = ConnectionWorker::connect(
            runtime(),
            profile(name, sid),
            Credentials::new(
                std::env::var("ORACLE_SID_TEST_PASSWORD").expect("synthetic password"),
            ),
        );
        assert!(matches!(wait(&worker).kind, EventKind::Connected { .. }));
        let original = "  SELECT '한글;💾', ? FROM dual; -- keep ; comment\r\n".to_owned();
        let sql = original.clone();
        worker
            .submit(Command::Execute {
                sql,
                parameters: vec![Parameter {
                    index: 1,
                    value: Value::Text("bound;한글".into()),
                    sql_type: 12,
                    scale_or_length: 0,
                    type_name: None,
                }],
                options: ExecuteOptions::default(),
            })
            .unwrap();
        match wait(&worker).kind {
            EventKind::Executed(QueryResult::Rows { page, .. }) => assert_eq!(
                page.rows[0],
                vec![
                    Value::Text("한글;💾".into()),
                    Value::Text("bound;한글".into())
                ]
            ),
            EventKind::Failed(error) => panic!("worksheet SELECT failed: {error}"),
            _ => panic!("expected worksheet rows"),
        }
        assert_eq!(
            original,
            "  SELECT '한글;💾', ? FROM dual; -- keep ; comment\r\n"
        );
        worker
            .submit(Command::Execute {
                sql: "SELECT 1 FROM dual; SELECT 2 FROM dual;".into(),
                parameters: vec![],
                options: ExecuteOptions::default(),
            })
            .unwrap();
        assert!(
            matches!(wait(&worker).kind, EventKind::Failed(CoreError::Jdbc(error))
            if error.kind == ErrorKind::InvalidArgument)
        );
        worker
            .submit(Command::Execute {
                sql: "SELECT 1 FROM dual; /* recovery; */".into(),
                parameters: vec![],
                options: ExecuteOptions::default(),
            })
            .unwrap();
        assert!(matches!(
            wait(&worker).kind,
            EventKind::Executed(QueryResult::Rows { .. })
        ));
        worker
            .submit(Command::Close {
                policy: ClosePolicy::RollbackPending,
            })
            .unwrap();
        assert!(matches!(wait(&worker).kind, EventKind::Closed));
        println!("Oracle worksheet terminator/literal/comment/bind/multiple-rejection/reuse: pass");
    }
}

#[test]
#[ignore = "requires disposable Oracle Free fixture"]
fn worksheet_actor_pages_one_cursor_after_closing_its_sibling() {
    let worker = ConnectionWorker::connect(
        runtime(),
        profile("FREEPDB1", false),
        Credentials::new(std::env::var("ORACLE_SID_TEST_PASSWORD").unwrap()),
    );
    let event = wait(&worker);
    assert_eq!(event.state.transaction, TransactionState::ManualIdle);
    assert!(
        matches!(event.kind, EventKind::Connected { worksheet, .. } if worksheet.callable_ref_cursors == Support::Supported)
    );
    let parameters = (1..=2)
        .map(|index| CallParameter {
            index,
            direction: ParameterMode::Out,
            value: None,
            sql_type: 2012,
            scale_or_length: 0,
            type_name: None,
        })
        .collect();
    let request = CallRequest {
        name: vec!["C##JDBC_SID".into(), "WORKSHEET_CURSORS".into()],
        parameters,
        has_return: false,
    };
    worker
        .submit(Command::CallOracle {
            request,
            options: ExecuteOptions {
                page_rows: 1,
                ..Default::default()
            },
        })
        .unwrap();
    let call = match wait(&worker).kind {
        EventKind::Called(call) => call,
        EventKind::Failed(e) => panic!("Oracle worksheet call failed: {e}"),
        _ => panic!("expected routine outputs"),
    };
    let cursor = |ix: usize| match &call.outputs[ix].value {
        CallValue::Cursor { result_id, .. } => *result_id,
        _ => panic!("expected cursor"),
    };
    worker.submit(Command::CloseCallCursor(cursor(1))).unwrap();
    assert!(matches!(wait(&worker).kind, EventKind::CallCursorClosed(_)));
    for n in 1..=3 {
        worker
            .submit(Command::FetchCall {
                result_id: cursor(0),
                page_rows: 1,
            })
            .unwrap();
        match wait(&worker).kind {
            EventKind::CallPage(_, page) => {
                assert_eq!(page.rows, [vec![Value::Decimal(n.to_string())]])
            }
            EventKind::Failed(e) => panic!("Oracle cursor fetch failed: {e}"),
            _ => panic!("expected next cursor page"),
        }
    }
    worker.submit(Command::CloseCall(call.call_id)).unwrap();
    assert!(matches!(wait(&worker).kind, EventKind::CallClosed));
    worker
        .submit(Command::Close {
            policy: ClosePolicy::RollbackPending,
        })
        .unwrap();
    assert!(matches!(wait(&worker).kind, EventKind::Closed));
}

#[test]
#[ignore = "requires disposable Oracle Free fixture; no user endpoints"]
fn oracle_table_cell_actor_uses_exact_predicates_and_manual_commit() {
    fn rows(result: QueryResult) -> Vec<Vec<Value>> {
        let QueryResult::Rows { page, .. } = result else {
            panic!("expected rows")
        };
        page.rows
    }
    fn command(worker: &ConnectionWorker, command: Command) -> EventKind {
        worker.submit(command).unwrap();
        wait(worker).kind
    }
    fn load(worker: &ConnectionWorker) -> (TableSchema, Vec<Vec<Value>>) {
        match command(
            worker,
            Command::LoadTable {
                identity: TableIdentity {
                    catalog: None,
                    schema: "C##JDBC_SID".into(),
                    table: "WORKSHEET_CELL".into(),
                },
                options: Default::default(),
            },
        ) {
            EventKind::TableLoaded { schema, result } => (schema, rows(result)),
            EventKind::Failed(error) => panic!("load failed: {error}"),
            _ => panic!("unexpected load event"),
        }
    }
    fn apply(
        worker: &ConnectionWorker,
        schema: TableSchema,
        original: &[Vec<Value>],
        drafts: CellDrafts,
    ) -> EventKind {
        let updates = drafts.updates(&schema, original).unwrap();
        let refresh = drafts.reread(&schema, original).unwrap();
        command(
            worker,
            Command::ApplyTable {
                updates,
                refresh,
                options: Default::default(),
            },
        )
    }
    let p = profile("FREEPDB1", false);
    let mut observer = connect(&p).unwrap();
    let worker = ConnectionWorker::connect(
        runtime(),
        p,
        Credentials::new(std::env::var("ORACLE_SID_TEST_PASSWORD").unwrap()),
    );
    assert!(matches!(wait(&worker).kind, EventKind::Connected { .. }));
    assert!(matches!(
        command(&worker, Command::SetAutoCommit(false)),
        EventKind::AutoCommitChanged
    ));
    let (schema, original) = load(&worker);
    assert_eq!(schema.primary_key, vec![0, 1]);
    assert!(
        schema.readonly_reason.is_none(),
        "{:?}",
        schema.readonly_reason
    );
    let mut drafts = CellDrafts::default();
    drafts
        .stage(
            &schema,
            &original,
            0,
            2,
            Value::Text("한글 ' exact 💾".into()),
        )
        .unwrap();
    drafts
        .stage(&schema, &original, 0, 3, Value::Decimal("10.23".into()))
        .unwrap();
    match apply(&worker, schema, &original, drafts) {
        EventKind::TableApplied {
            outcome: ApplyOutcome::Applied { rows: 1 },
            refreshed: Ok(result),
        } => {
            let updated = rows(result);
            assert_eq!(updated[0][2], Value::Text("한글 ' exact 💾".into()));
            assert_eq!(updated[0][3], Value::Decimal("10.23".into()));
        }
        EventKind::Failed(error) => panic!("apply failed: {error}"),
        _ => panic!("unexpected apply event"),
    }
    assert_eq!(
        rows(
            observer
                .execute(
                    "SELECT note FROM worksheet_cell WHERE a=1 AND b=1",
                    &[],
                    Default::default()
                )
                .unwrap()
        )[0][0],
        Value::Text("old".into())
    );
    assert!(matches!(
        command(&worker, Command::Commit),
        EventKind::Committed
    ));
    assert_eq!(
        rows(
            observer
                .execute(
                    "SELECT note FROM worksheet_cell WHERE a=1 AND b=1",
                    &[],
                    Default::default()
                )
                .unwrap()
        )[0][0],
        Value::Text("한글 ' exact 💾".into())
    );
    let (schema, original) = load(&worker);
    observer
        .execute(
            "UPDATE worksheet_cell SET note='external' WHERE a=1 AND b=1",
            &[],
            Default::default(),
        )
        .unwrap();
    let mut drafts = CellDrafts::default();
    drafts
        .stage(
            &schema,
            &original,
            0,
            2,
            Value::Text("must not overwrite".into()),
        )
        .unwrap();
    assert!(matches!(
        apply(&worker, schema, &original, drafts),
        EventKind::TableApplied {
            outcome: ApplyOutcome::Conflict {
                index: 0,
                affected: Some(0)
            },
            refreshed: Ok(_)
        }
    ));
    assert!(matches!(
        command(&worker, Command::Rollback),
        EventKind::RolledBack
    ));
    assert_eq!(
        rows(
            observer
                .execute(
                    "SELECT note FROM worksheet_cell WHERE a=1 AND b=1",
                    &[],
                    Default::default()
                )
                .unwrap()
        )[0][0],
        Value::Text("external".into())
    );
    assert!(matches!(
        command(
            &worker,
            Command::Close {
                policy: ClosePolicy::RollbackPending
            }
        ),
        EventKind::Closed
    ));
    observer.close(ClosePolicy::RollbackPending).unwrap();
    println!(
        "Oracle table CELL composite NUMBER keys, Unicode exact predicate, decimal 10.23, Apply/Commit observer and conflict: pass"
    );
}

#[test]
#[ignore = "requires disposable Oracle Free fixture; no user endpoints"]
fn oracle_metadata_patterns_use_forward_slash_for_exact_identifiers() {
    let mut session = connect(&profile("FREEPDB1", false)).unwrap();
    for legacy in [true, false] {
        let pattern = |name: &str| {
            if legacy {
                metadata_exact_pattern(name)
            } else {
                metadata_exact_pattern_for_dialect(name, SqlDialect::Oracle)
            }
        };
        for columns in [false, true] {
            let request = if columns {
                MetadataRequest::Columns {
                    catalog: None,
                    schema_pattern: Some(pattern("C##JDBC_SID")),
                    table_pattern: Some(pattern("WORKSHEET_CELL")),
                    column_pattern: None,
                }
            } else {
                MetadataRequest::Tables {
                    catalog: None,
                    schema_pattern: Some(pattern("C##JDBC_SID")),
                    table_pattern: Some(pattern("WORKSHEET_CELL")),
                    types: vec!["TABLE".into()],
                }
            };
            let QueryResult::Rows {
                result_id, page, ..
            } = session
                .metadata(request, ExecuteOptions::default())
                .unwrap()
            else {
                panic!("expected metadata rows")
            };
            assert!(!page.has_more);
            assert_eq!(
                page.rows.len(),
                if legacy {
                    0
                } else if columns {
                    4
                } else {
                    1
                },
                "legacy={legacy}, columns={columns}"
            );
            session.close_result(result_id).unwrap();
        }
    }
    session.close(ClosePolicy::RollbackPending).unwrap();
}
