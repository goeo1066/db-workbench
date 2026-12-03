const CELL_WHITESPACE: &str = "old\r\n\tline\nend";
fn prepare_table_data_fixture() -> Result<(), String> {
    let root = stability_directory()?;
    require(
        !root.join("state.sqlite3").exists(),
        "Table data needs private empty state",
    )?;
    let profile = Profile {
        name: "Table data synthetic fixture".into(),
        jdbc_url: format!("jdbc:sqlite:{}", root.join("cell data.sqlite").display()),
        username: String::new(),
        driver_class: "org.sqlite.JDBC".into(),
        driver_jars: vec![
            core::DriverJar::register(PathBuf::from(fixture_var("DB_WORKBENCH_TEST_SQLITE_JAR")?))
                .map_err(|e| e.to_string())?,
        ],
        public_properties: Default::default(),
        ..Default::default()
    };
    Store::open_default()
        .and_then(|mut s| s.save_profile(&profile))
        .map_err(|e| e.to_string())
}
async fn table_observe(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    sql: &str,
) -> Result<Vec<Vec<jdbc::Value>>, String> {
    let profile = h.update(cx, |v, _, _| {
        v.active_tab().unwrap().profile.clone().unwrap()
    })?;
    let sql = sql.to_owned();
    cx.background_executor()
        .spawn(async move {
            let runtime = RuntimePaths::discover()
                .map_err(|e| e.to_string())?
                .config();
            let (driver, options) = profile.connection_options("").map_err(|e| e.to_string())?;
            let mut session =
                jdbc::Session::connect(runtime, driver, options).map_err(|e| e.to_string())?;
            let result = session
                .execute(&sql, &[], Default::default())
                .map_err(|e| e.to_string())?;
            let rows = match result {
                jdbc::QueryResult::Rows { page, .. } => page.rows,
                _ => return Err("Observer expected rows".into()),
            };
            session
                .close(jdbc::ClosePolicy::RollbackPending)
                .map_err(|e| e.to_string())?;
            Ok(rows)
        })
        .await
}
async fn native_stage_cell(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    row: usize,
    col: usize,
    text: Option<&str>,
) -> Result<(), String> {
    h.update(cx, |v, w, cx| {
        let grid = v.active_tab().unwrap().grid.clone();
        grid.update(cx, |g, cx| g.set_selected_cell(row, col, cx));
        grid.focus_handle(cx).focus(w, cx);
    })?;
    h.key_chord(cx, "f2").await?;
    h.wait(cx, "F2 cell editor", |v, _| v.cell_editor.is_some())
        .await?;
    h.update(cx, |v, w, cx| {
        let input = v.cell_editor.as_ref().unwrap().input.clone();
        if let Some(text) = text {
            let len = input.read(cx).value().encode_utf16().count();
            let mut handler = ElementInputHandler::new(w.bounds(), input);
            handler.replace_text_in_range(Some(0..len), text, w, cx);
        } else {
            assert_eq!(
                input.read(cx).value().as_ref(),
                if row == 0 { CELL_WHITESPACE } else { "" },
                "Opening the editor must preserve CRLF, LF and tabs exactly"
            );
        }
    })?;
    h.key_chord(cx, "enter").await?;
    h.wait(cx, "Enter stages cell draft", |v, _| {
        v.cell_editor.is_none()
    })
    .await?;
    require(
        !h.update(cx, |_, w, cx| w.has_active_dialog(cx))?,
        "Cell editor did not close after Enter",
    )?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !h.update(cx, |v, w, cx| {
        v.active_tab().unwrap().grid.focus_handle(cx).is_focused(w)
    })? {
        require(
            Instant::now() < deadline,
            "Cell editor did not restore grid focus",
        )?;
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
    Ok(())
}
async fn table_data_case(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    h.action(cx, Connect).await?;
    ready_fixture(h, cx).await?;
    require(
        h.update(cx, |v, _, _| {
            v.active_tab().unwrap().state.transaction == jdbc::TransactionState::ManualIdle
        })?,
        "New worksheet did not start in manual commit mode",
    )?;
    h.sql(cx,"CREATE TABLE \"cell fixture\"(a INTEGER,b INTEGER,note TEXT,qty INTEGER CHECK(qty>0),PRIMARY KEY(a,b))").await?;
    h.sql(
        cx,
        "INSERT INTO \"cell fixture\" VALUES(1,1,'old'||char(13)||char(10)||char(9)||'line'||char(10)||'end',1),(1,2,NULL,2)",
    )
    .await?;
    h.action(cx, Commit).await?;
    h.wait(cx, "fixture committed", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    h.update(cx, |v, _, cx| {
        v.open_table_data(String::new(), "cell fixture".into(), cx)
    })?;
    h.wait(cx, "verified table loaded", |v, _| {
        v.active_tab()
            .is_some_and(|t| !t.busy && t.table_data.is_some())
    })
    .await?;
    require(
        h.update(cx, |v, _, _| {
            v.active_tab()
                .unwrap()
                .table_data
                .as_ref()
                .unwrap()
                .schema
                .primary_key
                == vec![0, 1]
        })?,
        "Composite key not loaded",
    )?;
    native_stage_cell(h, cx, 0, 2, None).await?;
    native_stage_cell(h, cx, 1, 2, None).await?;
    require(
        h.update(cx, |v, _, _| {
            v.active_tab()
                .unwrap()
                .table_data
                .as_ref()
                .unwrap()
                .drafts
                .is_empty()
        })?,
        "Keeping untouched multiline text must not create a draft",
    )?;
    native_stage_cell(h, cx, 0, 2, Some("한글 ' draft\r\n\tsecond\nend")).await?;
    require(
        h.update(cx, |v, _, cx| {
            let t = v.active_tab().unwrap();
            t.table_data.as_ref().unwrap().drafts.len() == 1
                && t.grid.read(cx).delegate().buffer.rows()[0][2]
                    == jdbc::Value::Text(CELL_WHITESPACE.into())
        })?,
        "Draft overwrote the original snapshot",
    )?;
    h.action(cx, CloseQuery).await?;
    require(
        h.update(cx, |_, w, cx| w.has_active_dialog(cx))?,
        "Closing unsent drafts did not ask Stay/Discard",
    )?;
    h.update(cx, |_, w, cx| w.close_dialog(cx))?;
    h.update(cx, |v, _, cx| v.apply_table_drafts(cx))?;
    h.wait(cx, "native Apply", |v, _| {
        v.active_tab().is_some_and(|t| {
            !t.busy
                && t.table_data
                    .as_ref()
                    .is_some_and(|d| d.drafts.is_empty() && d.applied)
        })
    })
    .await?;
    require(
        table_observe(h, cx, "SELECT note FROM \"cell fixture\" WHERE b=1").await?
            == vec![vec![jdbc::Value::Text(CELL_WHITESPACE.into())]],
        "Apply implicitly committed",
    )?;
    h.action(cx, Commit).await?;
    h.wait(cx, "native cell commit", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    require(
        table_observe(h, cx, "SELECT note FROM \"cell fixture\" WHERE b=1").await?
            == vec![vec![jdbc::Value::Text(
                "한글 ' draft\r\n\tsecond\nend".into(),
            )]],
        "Commit did not expose applied cell",
    )?;
    h.update(cx, |v, _, cx| v.refresh_table_data(cx))?;
    h.wait(cx, "table refresh after commit", |v, _| {
        v.active_tab()
            .is_some_and(|t| !t.busy && t.table_data.as_ref().is_some_and(|d| !d.stale))
    })
    .await?;
    native_stage_cell(h, cx, 0, 2, Some("must roll back")).await?;
    native_stage_cell(h, cx, 1, 3, Some("-1")).await?;
    h.update(cx, |v, _, cx| v.apply_table_drafts(cx))?;
    h.wait(cx, "constraint failure retains drafts", |v, _| {
        v.active_tab().is_some_and(|t| {
            !t.busy && t.error && t.table_data.as_ref().is_some_and(|d| d.drafts.len() == 2)
        })
    })
    .await?;
    require(
        table_observe(h, cx, "SELECT note FROM \"cell fixture\" WHERE b=1").await?
            == vec![vec![jdbc::Value::Text(
                "한글 ' draft\r\n\tsecond\nend".into(),
            )]],
        "Failed Apply partially changed data",
    )?;
    h.action(cx, Commit).await?;
    h.wait(cx, "commit without implicit draft apply", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    require(
        h.update(cx, |v, _, _| {
            v.active_tab()
                .unwrap()
                .table_data
                .as_ref()
                .unwrap()
                .drafts
                .len()
                == 2
        })?,
        "Commit submitted or lost unsent drafts",
    )?;
    require(
        h.update(cx, |v, _, _| {
            Workbench::table_can_edit(v.active_tab().unwrap())
        })?,
        "Commit stranded preserved drafts in stale state",
    )?;
    h.action(cx, Rollback).await?;
    h.wait(cx, "rollback preserves editable drafts", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    require(
        h.update(cx, |v, _, _| {
            let tab = v.active_tab().unwrap();
            Workbench::table_can_edit(tab) && tab.table_data.as_ref().unwrap().drafts.len() == 2
        })?,
        "Rollback stranded or discarded unsent drafts",
    )?;
    native_stage_cell(h, cx, 1, 3, Some("3")).await?;
    h.update(cx, |v, _, cx| v.apply_table_drafts(cx))?;
    h.wait(cx, "preserved drafts apply in fresh transaction", |v, _| {
        v.active_tab().is_some_and(|tab| {
            !tab.busy
                && tab
                    .table_data
                    .as_ref()
                    .is_some_and(|data| data.applied && data.drafts.is_empty())
        })
    })
    .await?;
    h.action(cx, Rollback).await?;
    h.wait(cx, "rollback newly applied drafts", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    require(
        table_observe(h, cx, "SELECT qty FROM \"cell fixture\" WHERE b=2").await?
            == vec![vec![jdbc::Value::Int32(2)]],
        "Rollback did not undo the later Apply",
    )?;
    h.update(cx, |v, _, cx| {
        v.discard_table_drafts(cx);
        v.refresh_table_data(cx);
    })?;
    h.wait(cx, "refresh discarded drafts", |v, _| {
        v.active_tab().is_some_and(|t| {
            !t.busy
                && t.table_data
                    .as_ref()
                    .is_some_and(|d| !d.stale && d.drafts.is_empty())
        })
    })
    .await?;
    h.action(cx, Rollback).await?;
    h.wait(cx, "close read transaction", |v, _| {
        !v.active_tab().unwrap().busy
    })
    .await?;
    disconnected_fixture(h, cx).await?;
    println!(
        "PASS native table data: verified composite key, F2/Enter local draft, close guard, typed Apply versus Commit, atomic constraint failure, preserved unsent drafts and explicit discard"
    );
    Ok(())
}
