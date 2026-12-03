// Native integration against a disposable loopback PostgreSQL endpoint.
fn fixture_var(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("Missing fixture variable {name}"))
}

fn postgres_fixture_profile() -> Result<Profile, String> {
    let url = fixture_var("JDBC_TEST_URL")?;
    require(
        url.starts_with("jdbc:postgresql://localhost:")
            || url.starts_with("jdbc:postgresql://127.0.0.1:"),
        "Use a disposable PostgreSQL loopback endpoint",
    )?;
    let mut profile = Profile {
        name: "Loopback PostgreSQL fixture".into(),
        jdbc_url: url,
        username: fixture_var("JDBC_TEST_USER")?,
        driver_jars: vec![
            core::DriverJar::register(PathBuf::from(fixture_var("JDBC_TEST_DRIVER_JAR")?))
                .map_err(|e| e.to_string())?,
        ],
        ..Default::default()
    };
    profile
        .public_properties
        .insert("sslrootcert".into(), fixture_var("JDBC_TEST_SSLROOTCERT")?);
    Ok(profile)
}

fn prepare_postgres() -> Result<(), String> {
    let state = stability_directory()?;
    if state.join("state.sqlite3").exists() {
        return Err("PostgreSQL worksheet test needs a new synthetic state directory".into());
    }
    let profile = postgres_fixture_profile()?;
    let mut store = Store::open(state.join("state.sqlite3")).map_err(|e| e.to_string())?;
    store.save_profile(&profile).map_err(|e| e.to_string())
}

async fn submit_fixture_password(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    password: &str,
) -> Result<(), String> {
    h.action(cx, Connect).await?;
    wait_password_dialog(h, cx).await?;
    // Mount the dialog and register its input handler on an occluded test window.
    h.handle
        .update(cx, |_, window, cx| window.draw(cx).clear(cx))
        .map_err(|e| e.to_string())?;
    h.update(cx, |_, window, cx| {
        let focused = window
            .focused_input(cx)
            .ok_or("Password input did not receive initial focus")?;
        let field = focused
            .as_input()
            .ok_or("The connect dialog did not focus its password field")?;
        let mut input = ElementInputHandler::new(window.bounds(), field.clone());
        let length = field.read(cx).value().encode_utf16().count();
        input.replace_text_in_range(Some(0..length), password, window, cx);
        Ok::<_, String>(())
    })??;
    h.key_chord(cx, "enter").await
}

async fn ready_fixture(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    h.wait(cx, "PostgreSQL worksheet connected", |view, _| {
        view.active_tab().is_some_and(|tab| {
            !tab.busy
                && tab.worker.is_some()
                && tab.state.connection == jdbc::ConnectionState::Ready
        })
    })
    .await
}

async fn finish_read_transaction(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let tx = h.update(cx, |view, _, _| view.active_tab().unwrap().state.transaction)?;
    if matches!(tx, jdbc::TransactionState::ManualActive | jdbc::TransactionState::ManualFailed) {
        h.action(cx, Rollback).await?;
        h.wait(cx, "finish fixture transaction", |view, _| {
            view.active_tab().is_some_and(|tab| !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualIdle)
        }).await?;
    }
    Ok(())
}

async fn lock_value(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    sql: &str,
    expected: bool,
) -> Result<(), String> {
    h.sql(cx, sql).await?;
    require(
        h.rows(cx)? == vec![vec![jdbc::Value::Boolean(expected)]],
        "Observed transaction lock ownership differed from the expected worksheet",
    )
}

async fn postgres_case(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let correct = Credentials::new(fixture_var("JDBC_TEST_PASSWORD")?);
    let wrong = "workbench-invalid-fixture-credential";
    require(correct.expose() != wrong, "Test needs distinct credentials")?;
    submit_fixture_password(h, cx, wrong).await?;
    h.wait(
        cx,
        "authentication error returned to the worksheet",
        |view, _| {
            view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.error && tab.worker.is_none())
        },
    )
    .await?;
    require(
        h.update(cx, |view, _, _| {
            !view.active_tab().unwrap().status.contains(wrong)
        })?,
        "Authentication diagnostic contained the fixture's entered secret",
    )?;
    submit_fixture_password(h, cx, correct.expose()).await?;
    ready_fixture(h, cx).await?;
    h.sql(cx,"SELECT 9223372036854775807::bigint, 12345678901234567890.012345678::numeric, '서울 🦀'::text, NULL::text").await?;
    require(
        h.rows(cx)?
            == vec![vec![
                jdbc::Value::Int64(i64::MAX),
                jdbc::Value::Decimal("12345678901234567890.012345678".into()),
                jdbc::Value::Text("서울 🦀".into()),
                jdbc::Value::Null,
            ]],
        "PostgreSQL grid lost a typed value",
    )?;
    h.sql(cx, "SELECT pg_backend_pid()").await?;
    let first = h.rows(cx)?;
    let [jdbc::Value::Int32(pid)] = first.first().map(Vec::as_slice).unwrap_or_default() else {
        return Err("Expected PostgreSQL backend PID".into());
    };
    // Transaction-level advisory locks make live ownership observable without creating shared tables.
    let check_lock = format!("SELECT pg_try_advisory_xact_lock(1739448291, {pid})");
    require(h.update(cx, |view, _, _| view.active_tab().unwrap().state.transaction == jdbc::TransactionState::ManualActive)?, "PostgreSQL worksheet did not start in manual mode")?;
    lock_value(h, cx, &check_lock, true).await?;
    h.action(cx, NewQuery).await?;
    submit_fixture_password(h, cx, correct.expose()).await?;
    ready_fixture(h, cx).await?;
    h.sql(cx, "SELECT pg_backend_pid()").await?;
    require(
        h.rows(cx)? != first,
        "Two worksheets used the same PostgreSQL backend",
    )?;
    lock_value(h, cx, &check_lock, false).await?;
    h.action(cx, PreviousQuery).await?;
    h.action(cx, Rollback).await?;
    h.wait(cx, "rollback completed", |view, _| {
        let tab = view.active_tab().unwrap();
        !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualIdle
    })
    .await?;
    h.action(cx, NextQuery).await?;
    lock_value(h, cx, &check_lock, true).await?;
    h.edit_sql(cx, "SELECT 1 FROM pg_sleep(12)")?;
    h.action(cx, ExecuteQuery).await?;
    require(
        h.update(cx, |view, _, _| view.active_tab().unwrap().busy)?,
        "Expected a running query in the active worksheet",
    )?;
    h.action(cx, CancelQuery).await?;
    h.wait(cx, "query cancellation completed", |view, _| {
        let tab = view.active_tab().unwrap();
        !tab.busy && tab.error && tab.state.connection == jdbc::ConnectionState::Ready
    })
    .await?;
    finish_read_transaction(h, cx).await?;
    h.sql(cx, "SELECT 1").await?;
    require(
        h.rows(cx)? == vec![vec![jdbc::Value::Int32(1)]],
        "Worksheet was not reusable after cancellation",
    )?;
    for index in 0..2 {
        finish_read_transaction(h, cx).await?;
        h.action(cx, Disconnect).await?;
        h.wait(cx, "worksheet disconnected", |view, _| {
            let tab = view.active_tab().unwrap();
            !tab.busy && tab.worker.is_none()
        })
        .await?;
        if index == 0 {
            h.action(cx, PreviousQuery).await?;
        }
    }
    println!(
        "PASS native PostgreSQL verify-full, keyboard login retry, exact grid, two-session transaction ownership, cancellation, and reconnectable worksheets"
    );
    Ok(())
}
