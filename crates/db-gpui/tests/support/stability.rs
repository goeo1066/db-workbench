// Opt-in synthetic input workload for the native GPUI integration executable.
use std::io::Write as _;

const STABILITY_QUERY: &str = "WITH RECURSIVE series(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM series WHERE n < 200000) SELECT n, printf('%012d', n), '한글' FROM series ORDER BY n DESC\n-- ";
const FRAGMENTS: &[&str] = &["a", "한", "글", "🦀", " ", "db", " "];

fn stability_directory() -> Result<PathBuf, String> {
    let directory = std::env::var_os("DB_WORKBENCH_STATE_DIR")
        .map(PathBuf::from).ok_or("Set DB_WORKBENCH_STATE_DIR to an isolated test directory")?;
    if !directory.is_absolute() { return Err("Use an absolute fixture directory".into()); }
    Ok(directory)
}

fn prepare_stability() -> Result<(), String> {
    let dir = stability_directory()?;
    let path = dir.join("state.sqlite3");
    if path.exists() { return Err("Use a new fixture directory for the stability test".into()); }
    let mut store = Store::open(path).map_err(|e| e.to_string())?;
    let jar = std::env::var_os("DB_WORKBENCH_TEST_SQLITE_JAR").ok_or("SQLite JDBC fixture is required")?;
    let profile = Profile {
        name: "Local stability fixture".into(),
        jdbc_url: "jdbc:sqlite::memory:".into(),
        username: String::new(),
        driver_class: "org.sqlite.JDBC".into(),
        driver_jars: vec![core::DriverJar::register(PathBuf::from(jar)).map_err(|e| e.to_string())?],
        public_properties: Default::default(),
        ..Default::default()
    };
    store.save_profile(&profile).map_err(|e| e.to_string())?;
    store.save_preferences(&Preferences { recovery_enabled: true, page_rows: 64, row_limit: 512, ..Default::default() })
        .map_err(|e| e.to_string())
}

fn percentile(sorted: &[u64], percentile: usize) -> u64 {
    sorted.get(sorted.len().saturating_mul(percentile).div_ceil(100).saturating_sub(1)).copied().unwrap_or(0)
}

async fn stability_case(h: &NativeHarness, cx: &mut AsyncApp, restore: bool) -> Result<(), String> {
    let dir = stability_directory()?;
    if restore {
        let expected = std::fs::read_to_string(dir.join("expected.sql")).map_err(|e| e.to_string())?;
        require(h.update(cx, |view, _, cx| view.tabs.iter().any(|tab| {
            tab.dirty && tab.worker.is_none() && tab.editor.read(cx).value().as_ref() == expected
        }))?, "Restart did not recover the exact final worksheet in a disconnected tab")?;
        println!("PASS fresh-process exact recovery after the editing workload");
        return Ok(());
    }
    let seconds: u64 = std::env::var("DB_WORKBENCH_STABILITY_SECONDS")
        .unwrap_or_else(|_| "60".into()).parse().map_err(|_| "Invalid duration")?;
    require((10..=8*3600).contains(&seconds), "Duration must be 10 seconds to 8 hours")?;
    h.action(cx, Connect).await?;
    h.wait(cx, "stability fixture connection", |view, _| view.active_tab().is_some_and(|tab| {
        !tab.busy && tab.worker.is_some() && tab.state.connection == jdbc::ConnectionState::Ready
    })).await?;
    // Exercise the live session limit before beginning the timed workload.
    h.update(cx, |view, _, _| view.preferences.max_active_sessions = 1)?;
    h.action(cx, NewQuery).await?;
    h.action(cx, Connect).await?;
    require(h.update(cx, |view, _, _| view.status.contains("JDBC sessions are in use")
        && view.active_tab().is_some_and(|tab| !tab.busy && tab.worker.is_none()))?,
        "A second connection bypassed the one-session budget")?;
    h.action(cx, CloseQuery).await?;
    require(h.update(cx, |view, _, _| view.tabs.len() == 1 && view.active_tab().unwrap().worker.is_some())?,
        "Closing an idle tab removed the active session")?;

    let mut progress = std::fs::File::create(dir.join("stability.tsv")).map_err(|e| e.to_string())?;
    writeln!(progress, "elapsed_s\tedits\tqueries\tadditional_pages\tedits_during_db_work\tmax_handler_us\tlast_checkpoint").map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut next_query = start;
    let mut next_progress = start;
    let mut previous = start;
    let mut expected = String::new();
    let mut queries = 0u64;
    let mut pages = 0u64;
    let mut pending_page = false;
    let mut checking_page = false;
    let mut edits = 0usize;
    let mut busy_edits = 0u64;
    let mut latencies = Vec::new();
    let mut intervals = Vec::new();
    let mut max_handler = 0u64;
    while start.elapsed() < Duration::from_secs(seconds) {
        if Instant::now() >= next_query && !pending_page && !checking_page {
            h.edit_sql(cx, STABILITY_QUERY)?;
            expected.clear();
            expected.push_str(STABILITY_QUERY);
            // Dispatch through the same listener as the user's Execute action.
            h.handle.update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_action(Box::new(ExecuteQuery), cx);
            }).map_err(|e| e.to_string())?;
            pending_page = true;
            next_query = Instant::now() + Duration::from_secs(20);
        }
        let fragment = FRAGMENTS[edits % FRAGMENTS.len()];
        let before = Instant::now();
        intervals.push(before.duration_since(previous).as_micros() as u64);
        previous = before;
        let (busy, error, rows, can_fetch, checkpoint) = h.update(cx, |view, window, cx| {
            let tab = view.active_tab().expect("stability worksheet");
            let editor = tab.editor.clone();
            let mut input = ElementInputHandler::new(window.bounds(), editor);
            input.replace_text_in_range(None, fragment, window, cx);
            let grid = tab.grid.read(cx);
            (tab.busy, tab.error, grid.delegate().buffer.rows().len(),
                tab.result_id.is_some(), tab.persisted_revision)
        })?;
        let handler = before.elapsed().as_micros() as u64;
        max_handler = max_handler.max(handler);
        latencies.push(handler);
        expected.push_str(fragment);
        edits += 1;
        busy_edits += u64::from(busy);
        require(!error, "Worksheet reported a database or execution error")?;
        if !busy && rows == 64 && can_fetch && pending_page {
            let correct_first = h.update(cx, |view, _, cx| {
                let first = &view.active_tab().unwrap().grid.read(cx).delegate().buffer.rows()[0];
                core::value_text(&first[0]) == "200000" && first[2] == jdbc::Value::Text("한글".into())
            })?;
            require(correct_first, "First result page changed during repeated execution")?;
            h.action(cx, FetchNext).await?;
            queries += 1;
            pending_page = false;
            checking_page = true;
        } else if !busy && checking_page && rows == 128 {
            checking_page = false;
            pages += 1;
        }
        if edits.is_multiple_of(50) || Instant::now() >= next_progress {
            require(h.update(cx, |view, _, cx| view.active_tab().unwrap().editor.read(cx).value().as_ref() == expected)?,
                "The editor lost or reordered synthetic input")?;
        }
        if Instant::now() >= next_progress {
            writeln!(progress, "{}\t{edits}\t{queries}\t{pages}\t{busy_edits}\t{max_handler}\t{checkpoint}", start.elapsed().as_secs()).map_err(|e| e.to_string())?;
            progress.flush().map_err(|e| e.to_string())?;
            next_progress = Instant::now() + Duration::from_secs(30);
        }
        if (pending_page || checking_page) && Instant::now() > next_query + Duration::from_secs(35) {
            return Err("Timed out waiting for the query or its next page".into());
        }
        cx.background_executor().timer(Duration::from_millis(60)).await;
    }
    require(queries > 0 && pages > 0 && edits > 10, "Workload did not validate a complete query and an additional page")?;
    require(h.update(cx, |view, _, cx| view.active_tab().unwrap().editor.read(cx).value().as_ref() == expected)?,
        "Final editor contents differ from the injected text")?;
    h.wait(cx, "last recovery checkpoint", |view, _| view.active_tab().is_some_and(|tab| {
        !view.recovery_busy && !tab.recovery_failed && tab.persisted_revision == tab.recovery_revision
    })).await?;
    std::fs::write(dir.join("expected.sql"), expected).map_err(|e| e.to_string())?;
    latencies.sort_unstable();
    intervals.sort_unstable();
    std::fs::write(dir.join("timing.json"),format!(
        "{{\"elapsed_seconds\":{},\"edits\":{edits},\"queries\":{queries},\"additional_pages\":{pages},\"edits_during_db_work\":{busy_edits},\"handler_p50_us\":{},\"handler_p95_us\":{},\"handler_p99_us\":{},\"handler_max_us\":{max_handler},\"interval_p95_us\":{},\"interval_max_us\":{}}}\n",
        start.elapsed().as_secs(), percentile(&latencies,50), percentile(&latencies,95), percentile(&latencies,99),
        percentile(&intervals,95), intervals.last().unwrap_or(&0)
    )).map_err(|e| e.to_string())?;
    println!("PASS {edits} native editor inputs, {queries} results, {pages} additional pages. Last checkpoint ready for restart.");
    // Model a process exit without running the UI close handlers or Rust destructors.
    std::process::exit(0)
}
