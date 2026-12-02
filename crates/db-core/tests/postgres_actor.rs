use db_core::{jdbc::*, *};
use std::time::{Duration, Instant};
fn wait(worker: &ConnectionWorker) -> WorkerEvent {
    let start = Instant::now();
    loop {
        if let Some(event) = worker.poll() {
            if let EventKind::Failed(error) = &event.kind {
                panic!("actual JDBC actor failed: {error}");
            }
            return event;
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn connected() -> ConnectionWorker {
    let profile = Profile {
        jdbc_url: std::env::var("JDBC_TEST_URL").expect("JDBC_TEST_URL required"),
        username: std::env::var("JDBC_TEST_USER").expect("JDBC_TEST_USER required"),
        driver_jars: vec![
            DriverJar::register(std::env::var("JDBC_TEST_DRIVER_JAR").expect("driver required"))
                .unwrap(),
        ],
        public_properties: std::collections::BTreeMap::from([
            ("sslmode".into(), "verify-full".into()),
            (
                "sslrootcert".into(),
                std::env::var("JDBC_TEST_SSLROOTCERT").expect("CA required"),
            ),
        ]),
        ..Default::default()
    };
    let runtime = RuntimeConfig {
        java_path: std::env::var("JDBC_TEST_JAVA")
            .expect("Java required")
            .into(),
        worker_jar: std::env::var("JDBC_TEST_WORKER")
            .expect("worker required")
            .into(),
        ..Default::default()
    };
    let worker = ConnectionWorker::connect(
        runtime,
        profile,
        Credentials::new(std::env::var("JDBC_TEST_PASSWORD").expect("password required")),
    );
    assert!(matches!(wait(&worker).kind, EventKind::Connected { .. }));
    worker
}
#[test]
#[ignore = "Requires isolated PostgreSQL, worker, driver and TLS fixture"]
fn actual_actor_keeps_sessions_isolated_and_controls_transactions() {
    let a = connected();
    let b = connected();
    assert_ne!(a.epoch(), b.epoch());
    a.submit(Command::SetAutoCommit(false)).unwrap();
    assert_eq!(wait(&a).state.transaction, TransactionState::ManualIdle);
    a.submit(Command::Execute {
        sql: "SELECT 9223372036854775807::bigint, '한글'::text".into(),
        parameters: vec![],
        options: Default::default(),
    })
    .unwrap();
    let event = wait(&a);
    assert_eq!(event.state.transaction, TransactionState::ManualActive);
    match event.kind {
        EventKind::Executed(QueryResult::Rows { page, .. }) => assert_eq!(
            page.rows[0],
            vec![Value::Int64(i64::MAX), Value::Text("한글".into())]
        ),
        _ => panic!("expected typed rows"),
    }
    assert_eq!(b.state().transaction, TransactionState::AutoCommit);
    a.submit(Command::Rollback).unwrap();
    assert_eq!(wait(&a).state.transaction, TransactionState::ManualIdle);
    a.submit(Command::SetAutoCommit(true)).unwrap();
    wait(&a);
    a.submit(Command::Execute {
        sql: "SELECT pg_sleep(30)".into(),
        parameters: vec![],
        options: Default::default(),
    })
    .unwrap();
    b.submit(Command::Execute {
        sql: "SELECT 1".into(),
        parameters: vec![],
        options: Default::default(),
    })
    .unwrap();
    assert!(matches!(wait(&b).kind, EventKind::Executed(_)));
    std::thread::sleep(Duration::from_millis(100));
    a.cancel().unwrap();
    let start = Instant::now();
    let mut ack = false;
    let mut cancelled = false;
    while !(ack && cancelled) {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "cancel exceeded actor deadline"
        );
        if let Some(event) = a.poll() {
            match event.kind {
                EventKind::CancelAcknowledged(_) => ack = true,
                EventKind::Failed(CoreError::Jdbc(error)) if error.kind == ErrorKind::Cancelled => {
                    cancelled = true
                }
                _ => panic!("unexpected cancel outcome"),
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    for worker in [&a, &b] {
        worker
            .submit(Command::Close {
                policy: ClosePolicy::RollbackPending,
            })
            .unwrap();
        assert!(matches!(wait(worker).kind, EventKind::Closed));
    }
}
