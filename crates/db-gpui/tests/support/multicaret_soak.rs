// Optional local/CI audit phases; never compiled into the production entry point.
const MC_QUERY: &str = "WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM s WHERE n<2000000) SELECT n, '한글' FROM s ORDER BY n DESC\n";

async fn multicaret_reference(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let source = "SELECT 1;\n".repeat(10_000);
    let original = h.update(cx, |view, _, _| view.active_tab().unwrap().editor.clone())?;
    let mut samples = [Vec::<u64>::new(), Vec::<u64>::new()];
    // Alternate order to avoid attributing cache warmup / thermal drift to policy.
    for enabled in [false, true, true, false, false, true, true, false] {
        h.update(cx, |view, window, cx| {
            let editor = cx.new(|cx| {
                EditorState::new(window, cx)
                    .worksheet_multicaret(enabled)
                    .language("sql")
                    .soft_wrap(false)
                    .line_number(true)
                    .searchable(true)
                    .default_value(source.clone())
            });
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(7..8, cx);
                editor.focus(window, cx);
            });
            view.active_tab_mut().unwrap().editor = editor;
            cx.notify();
        })?;
        h.handle
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
            .map_err(|e| e.to_string())?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            let editor = view.active_tab().unwrap().editor.clone();
            let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
            for index in 0..55 {
                let before = Instant::now();
                handler.replace_text_in_range(None, "x", window, cx);
                if index >= 5 {
                    samples[usize::from(enabled)].push(before.elapsed().as_micros() as u64);
                }
            }
            require(
                editor.read(cx).value().as_str()
                    == format!("SELECT {};\n{}", "x".repeat(55), "SELECT 1;\n".repeat(9999)),
                "single-caret reference input loss",
            )
        })??;
    }
    for set in &mut samples {
        set.sort_unstable();
    }
    let reference = percentile(&samples[0], 95);
    let worksheet = percentile(&samples[1], 95);
    let ratio = worksheet as f64 / reference.max(1) as f64;
    let result = format!(
        "{{\"reference_policy_off_p95_us\":{reference},\"worksheet_policy_on_p95_us\":{worksheet},\"ratio\":{ratio},\"samples_per_mode\":200,\"lines\":10000,\"reference\":\"same component with worksheet policy disabled, not historical binary\"}}\n"
    );
    std::fs::write(
        stability_directory()?.join("multicaret-reference.json"),
        &result,
    )
    .map_err(|e| e.to_string())?;
    println!("MEASURE IDE-MC one-caret reference {result}");
    h.update(cx, |view, _, cx| {
        view.active_tab_mut().unwrap().editor = original;
        cx.notify();
    })?;
    require(
        ratio <= 1.2,
        "single-caret worksheet/reference p95 exceeds 1.2",
    )
}

fn mc_select_comments(h: &NativeHarness, cx: &mut AsyncApp, expected: &str) -> Result<(), String> {
    let mut offset = MC_QUERY.len();
    let mut carets = Vec::new();
    for line in expected[MC_QUERY.len()..].split('\n') {
        carets.push(offset + line.len());
        offset += line.len() + 1;
    }
    h.update(cx, |view, _, cx| {
        view.active_tab().unwrap().editor.update(cx, |editor, cx| {
            editor.set_selected_range(carets[0]..carets[0], cx);
            for at in &carets[1..] {
                editor.add_selection(*at..*at, cx);
            }
        });
    })
}

async fn multicaret_soak(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    restore: bool,
) -> Result<(), String> {
    let directory = stability_directory()?;
    if restore {
        let expected = std::fs::read_to_string(directory.join("mc-expected.sql"))
            .map_err(|e| e.to_string())?;
        require(
            h.update(cx, |view, _, cx| {
                view.tabs.iter().any(|tab| {
                    tab.dirty
                        && tab.worker.is_none()
                        && tab.editor.read(cx).value().as_ref() == expected
                })
            })?,
            "multicaret checkpoint did not restore exactly/disconnected",
        )?;
        println!(
            "PASS IDE-MC fresh process restores exact completed multicaret checkpoint, no auto-connect"
        );
        return Ok(());
    }
    h.action(cx, Connect).await?;
    h.wait(cx, "multicaret soak SQLite connection", |view, _| {
        view.active_tab().is_some_and(|tab| {
            !tab.busy
                && tab.worker.is_some()
                && tab.state.connection == jdbc::ConnectionState::Ready
        })
    })
    .await?;
    let mut comments = vec!["-- ".to_owned(); 10];
    let mut expected = format!("{MC_QUERY}{}", comments.join("\n"));
    h.edit_sql(cx, &expected)?;
    let start = Instant::now();
    let mut next_query = start;
    let mut queries = 0;
    let mut pages = 0;
    let mut awaiting_page = false;
    let mut edits = 0;
    let mut busy_edits = 0;
    let mut timings = Vec::new();
    while start.elapsed() < Duration::from_secs(30) {
        let (busy, rows, error) = h.update(cx, |view, _, cx| {
            let tab = view.active_tab().unwrap();
            (
                tab.busy,
                tab.grid.read(cx).delegate().buffer.rows().len(),
                tab.error,
            )
        })?;
        require(!error, "query failed during multicaret workload")?;
        if !busy && rows == 128 && awaiting_page {
            pages += 1;
            awaiting_page = false;
        }
        if !busy && rows == 64 && !awaiting_page {
            h.handle
                .update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(FetchNext), cx)
                })
                .map_err(|e| e.to_string())?;
            awaiting_page = true;
        } else if !busy && !awaiting_page && Instant::now() >= next_query {
            h.update(cx, |view, _, cx| {
                let editor = view.active_tab().unwrap().editor.clone();
                editor.update(cx, |editor, cx| {
                    let end = editor.value().len();
                    editor.set_selected_range(end..end, cx);
                });
                view.execute(cx);
            })?;
            queries += 1;
            mc_select_comments(h, cx, &expected)?;
            next_query = Instant::now() + Duration::from_secs(4);
        }
        let fragment = ["한", "🦀", "e\u{301}", "x", " "][edits % 5];
        h.update(cx, |view, window, cx| {
            let tab = view.active_tab().unwrap();
            busy_edits += usize::from(tab.busy);
            let mut handler = ElementInputHandler::new(window.bounds(), tab.editor.clone());
            let before = Instant::now();
            handler.replace_text_in_range(None, fragment, window, cx);
            timings.push(before.elapsed().as_micros() as u64);
        })?;
        edits += 1;
        for line in &mut comments {
            line.push_str(fragment);
        }
        expected = format!("{MC_QUERY}{}", comments.join("\n"));
        require(
            h.update(cx, |view, _, cx| {
                view.active_tab().unwrap().editor.read(cx).value().as_ref() == expected
            })?,
            "concurrent database work lost/reordered multicaret input",
        )?;
        cx.background_executor()
            .timer(Duration::from_millis(45))
            .await;
    }
    require(
        queries > 1 && pages > 1 && busy_edits > 0,
        "workload lacked concurrent queries/pages/input",
    )?;
    h.wait(cx, "completed multicaret recovery checkpoint", |view, _| {
        view.active_tab().is_some_and(|tab| {
            !tab.busy
                && !view.recovery_busy
                && !tab.recovery_failed
                && tab.persisted_revision == tab.recovery_revision
        })
    })
    .await?;
    let drafts = cx
        .background_spawn(async { Store::open_default()?.drafts() })
        .await
        .map_err(|e| e.to_string())?;
    require(
        drafts.iter().any(|draft| draft.sql == expected),
        "completed UI checkpoint differs from actual disk SQL",
    )?;
    std::fs::write(directory.join("mc-expected.sql"), expected).map_err(|e| e.to_string())?;
    timings.sort_unstable();
    let result = format!(
        "{{\"duration_s\":30,\"carets\":10,\"events\":{edits},\"events_during_db_work\":{busy_edits},\"queries\":{queries},\"extra_pages\":{pages},\"handler_p95_us\":{},\"disk_checkpoint_exact\":true}}\n",
        percentile(&timings, 95)
    );
    std::fs::write(directory.join("multicaret-soak.json"), &result).map_err(|e| e.to_string())?;
    std::fs::write(
        directory.join("multicaret-kill-ready"),
        "disk verified; external controller may SIGKILL this fixture",
    )
    .map_err(|e| e.to_string())?;
    println!("PASS IDE-MC concurrent database input and exact disk checkpoint: {result}");
    // External controller kills this process, rather than using a graceful UI exit.
    std::future::pending::<()>().await;
    Ok(())
}

// Release-only handler latency, not end-to-end OS-input/frame latency.
async fn multicaret_release_performance(
    h: &NativeHarness,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    require(
        !cfg!(debug_assertions),
        "Run this phase with cargo --release",
    )?;
    let mut measurements = Vec::new();
    let mut within_target = true;
    for count in [1usize, 10, 100] {
        let mut timings = Vec::<u64>::new();
        for _trial in 0..4 {
            let source = "SELECT 1;\n".repeat(10_000);
            h.edit_sql(cx, &source)?;
            h.update(cx, |view, window, cx| {
                view.active_tab().unwrap().editor.update(cx, |editor, cx| {
                    editor.set_selected_range(7..8, cx);
                    for index in 1..count {
                        let start = index * (10_000 / count) * 10 + 7;
                        editor.add_selection(start..start + 1, cx);
                    }
                    editor.focus(window, cx);
                });
            })?;
            h.handle
                .update(cx, |_, window, cx| window.draw(cx).clear(cx))
                .map_err(|error| error.to_string())?;
            let mut inserted = String::new();
            for index in 0..55 {
                let fragment = ["a", "한", "🦀", "db", "Z"][index % 5];
                inserted.push_str(fragment);
                let mut expected = String::with_capacity(source.len() + inserted.len() * count);
                for line in 0..10_000 {
                    if line % (10_000 / count) == 0 {
                        expected.push_str("SELECT ");
                        expected.push_str(&inserted);
                        expected.push_str(";\n");
                    } else {
                        expected.push_str("SELECT 1;\n");
                    }
                }
                h.update(cx, |view, window, cx| -> Result<(), String> {
                    let editor = view.active_tab().unwrap().editor.clone();
                    let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
                    let started = Instant::now();
                    handler.replace_text_in_range(None, fragment, window, cx);
                    let elapsed = started.elapsed().as_micros() as u64;
                    if index >= 5 {
                        timings.push(elapsed);
                    }
                    require(
                        editor.read(cx).value().as_str() == expected,
                        "release multicaret lost/reordered text",
                    )?;
                    require(
                        editor.read(cx).selection_count() == count,
                        "release multicaret lost a selection",
                    )
                })??;
                // Let real input/change notifications and frame work run between events.
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
        }
        timings.sort_unstable();
        let p95 = percentile(&timings, 95);
        within_target &= p95 <= 16000;
        let record = format!(
            "{{\"carets\":{count},\"lines\":10000,\"samples\":{},\"p50_us\":{},\"p95_us\":{p95},\"max_us\":{},\"target_p95_us\":16000,\"within_target\":{},\"exact_text_and_order\":true}}",
            timings.len(),
            percentile(&timings, 50),
            timings.last().unwrap(),
            p95 <= 16000,
        );
        println!("MEASURE IDE-MC release {record}");
        measurements.push(record);
    }
    let result = format!(
        "{{\"profile\":\"release\",\"os\":\"{}\",\"arch\":\"{}\",\"scope\":\"native handler; excludes OS IME and frame completion; exact body checked after every input\",\"measurements\":[{}]}}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        measurements.join(","),
    );
    std::fs::write(
        stability_directory()?.join("multicaret-release-performance.json"),
        result,
    )
    .map_err(|error| error.to_string())?;
    multicaret_reference(h, cx).await?;
    require(
        within_target,
        "release multicaret handler p95 exceeds 16ms; evidence retained",
    )
}
