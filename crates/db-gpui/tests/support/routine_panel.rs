// Exercise the native panel with a deterministic JDBC fixture. Live Oracle
// semantics are covered independently by the disposable 19c and 26ai suites.
async fn routine_panel_fixture(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let jar = fixture_var("DB_WORKBENCH_TEST_CALLABLE_JAR")?;
    let profile = Profile {
        name: "Oracle callable fixture".into(),
        jdbc_url: "jdbc:oracle:thin:@//localhost:1521/FIXTURE".into(),
        username: "FIXTURE".into(),
        driver_class: "CallableDriver".into(),
        driver_jars: vec![core::DriverJar::register(jar).map_err(|e| e.to_string())?],
        public_properties: Default::default(),
        ..Profile::default()
    };
    let runtime = RuntimePaths::discover()
        .map_err(|e| e.to_string())?
        .config();
    h.update(cx, |view, _, _| {
        view.preferences.page_rows = 1;
        let tab = view.active_tab_mut().unwrap();
        tab.profile = Some(profile.clone());
        tab.worker = Some(ConnectionWorker::connect(
            runtime,
            profile,
            Credentials::new(String::new()),
        ));
        tab.busy = true;
    })?;
    h.wait(cx, "worksheet startup", |view, _| {
        view.active_tab().is_some_and(|tab| !tab.busy)
    })
    .await?;
    require(
        h.update(cx, |view, _, _| {
            view.active_tab().unwrap().state.transaction == jdbc::TransactionState::ManualIdle
        })?,
        "JDBC fixture did not verify manual mode",
    )?;
    h.update(cx, |view, window, cx| {
        view.open_routine(window, cx);
        require(
            view.active_tab().unwrap().oracle_form.is_some(),
            "Routine panel did not open",
        )
    })??;
    // The unattended native window can be occluded. Paint the newly mounted
    // input before inspecting GPUI's per-frame focused-input registry.
    h.handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !h.update(cx, |_, window, cx| {
        window
            .focused_input(cx)
            .and_then(|input| input.as_input().cloned())
            .is_some()
    })? {
        require(
            Instant::now() < deadline,
            "Routine name did not receive focus",
        )?;
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
    h.update(cx, |view, window, cx| {
        let focused = window
            .focused_input(cx)
            .and_then(|input| input.as_input().cloned())
            .ok_or("Routine name is not focused")?;
        let mut input = ElementInputHandler::new(window.bounds(), focused);
        input.replace_text_in_range(None, "FIXTURE.OPEN_CURSOR", window, cx);
        view.confirm_routine(window, cx);
        require(window.has_active_dialog(cx), "Call review did not open")
    })??;
    h.key_chord(cx, "enter").await?;
    let count = |view: &Workbench, app: &App| {
        view.active_tab()
            .and_then(|tab| tab.visible_result_grid())
            .map(|grid| grid.read(app).delegate().buffer.rows().len())
    };
    h.wait(cx, "first OUT page", |view, app| {
        count(view, app) == Some(1)
    })
    .await?;
    h.action(cx, FetchNext).await?;
    h.wait(cx, "second OUT page", |view, app| {
        count(view, app) == Some(2)
    })
    .await?;
    h.action(cx, FetchNext).await?;
    h.wait(cx, "third OUT page", |view, app| {
        count(view, app) == Some(3)
    })
    .await?;
    h.update(cx, |view, _, cx| {
        let tab = view.active_tab().unwrap();
        let grid = tab.visible_result_grid().unwrap().read(cx);
        let rows = grid.delegate().buffer.rows();
        require(matches!(rows, [a,b,c] if a==&[jdbc::Value::Int32(1)] && b==&[jdbc::Value::Int32(2)] && c==&[jdbc::Value::Int32(3)]), "Displayed cursor values differ from the source")?;
        require(tab.editor.read(cx).value().as_ref() == INITIAL_SQL, "Calling a routine changed the user's SQL")?;
        view.exit_routine(cx);
        Ok::<(),String>(())
    })??;
    h.wait(cx, "close routine group", |view, _| {
        view.active_tab()
            .is_some_and(|tab| !tab.busy && tab.oracle_results.is_none() && tab.routine_boundary)
    })
    .await?;
    h.action(cx, Rollback).await?;
    h.wait(cx, "resolve routine boundary", |view, _| {
        view.active_tab().is_some_and(|tab| {
            !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualIdle
        })
    })
    .await?;
    println!(
        "PASS native Oracle routine panel with JDBC test driver, confirmation, typed cursor paging and transaction resolution"
    );
    Ok(())
}
