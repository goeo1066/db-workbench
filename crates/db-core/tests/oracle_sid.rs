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
