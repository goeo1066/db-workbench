// Included only by the native_workflow integration target, never by production.
const RECOVERY_SQL: &str = "SELECT 'recovered 한글 🦀' AS saved_draft";

struct NativeHarness {
    handle: AnyWindowHandle,
    view: Entity<Workbench>,
}
impl NativeHarness {
    fn update<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) -> R,
    ) -> Result<R, String> {
        self.handle
            .update(cx, |_, window, cx| {
                self.view.update(cx, |view, cx| f(view, window, cx))
            })
            .map_err(|error| error.to_string())
    }
    async fn wait(
        &self,
        cx: &mut AsyncApp,
        label: &str,
        mut predicate: impl FnMut(&Workbench, &App) -> bool,
    ) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            if self.update(cx, |view, _, cx| predicate(view, cx))? {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let status = self.update(cx, |view, _, _| {
                    format!(
                        "{}; {}",
                        view.status,
                        view.active_tab()
                            .map(|tab| format!(
                                "{}; busy={}; close-intent={}; core={:?}",
                                tab.status,
                                tab.busy,
                                tab.close_when_idle,
                                tab.worker.as_ref().map(|worker| (
                                    worker.state(),
                                    worker.is_busy(),
                                    worker.is_closed()
                                ))
                            ))
                            .unwrap_or_else(|| "no tab".into())
                    )
                })?;
                return Err(format!("Timeout: {label}; {status}"));
            }
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
        }
    }
    async fn action(&self, cx: &mut AsyncApp, action: impl Action) -> Result<(), String> {
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
        self.handle
            .update(cx, |_, window, cx| {
                // A directly launched test process can be occluded by the host
                // application, suppressing display-link callbacks. Paint exactly
                // one frame at the input boundary, never inside the polling loop.
                window.draw(cx).clear(cx);
                window.dispatch_action(Box::new(action), cx)
            })
            .map_err(|e| e.to_string())?;
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        self.update(cx, |_, _, _| ())
    }
    async fn key_chord(&self, cx: &mut AsyncApp, chord: &str) -> Result<(), String> {
        let keystroke = self
            .handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let keystroke = Keystroke::parse_with_os(chord, cx.platform_info().os)
                    .expect("valid test chord");
                window.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    }),
                    cx,
                );
                keystroke
            })
            .map_err(|error| error.to_string())?;
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        self.handle
            .update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            })
            .map_err(|error| error.to_string())?;
        Ok(())
    }
    fn edit_sql(&self, cx: &mut AsyncApp, sql: &str) -> Result<(), String> {
        self.update(cx, |view, window, cx| {
            let editor = view.active_tab().expect("tab").editor.clone();
            let length = editor.read(cx).value().encode_utf16().count();
            editor.focus_handle(cx).focus(window, cx);
            // Public native text-input protocol, including editor Change/undo events.
            let mut handler = ElementInputHandler::new(window.bounds(), editor);
            handler.replace_text_in_range(Some(0..length), sql, window, cx);
        })
    }
    async fn sql(&self, cx: &mut AsyncApp, sql: &str) -> Result<(), String> {
        self.edit_sql(cx, sql)?;
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
        self.action(cx, ExecuteQuery).await?;
        self.wait(cx, "query completed", |view, _| {
            view.active_tab().is_some_and(|tab| !tab.busy)
        })
        .await?;
        self.update(cx, |view, _, _| {
            let tab = view.active_tab().unwrap();
            if tab.error {
                Err(format!("Query failed: {}", tab.status))
            } else {
                Ok(())
            }
        })?
    }
    fn rows(&self, cx: &mut AsyncApp) -> Result<Vec<Vec<jdbc::Value>>, String> {
        self.update(cx, |view, _, cx| {
            view.active_tab()
                .unwrap()
                .grid
                .read(cx)
                .delegate()
                .buffer
                .rows()
                .to_vec()
        })
    }
}

fn require(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}

async fn input_protocol(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    use gpui_kit::component::input::{Redo, Search, Undo};
    h.edit_sql(cx, "A🦀Z")?;
    h.update(cx, |view, window, cx| -> Result<(), String> {
        let editor = view.active_tab().unwrap().editor.clone();
        let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
        let mut adjusted = None;
        require(
            handler
                .text_for_range(1..3, &mut adjusted, window, cx)
                .as_deref()
                == Some("🦀"),
            "UTF-16 emoji range did not preserve the surrogate pair",
        )?;
        for (index, preedit) in ["ㅎ", "하", "한", "한글"].into_iter().enumerate() {
            handler.replace_and_mark_text_in_range(
                (index == 0).then_some(1..3),
                preedit,
                Some(preedit.encode_utf16().count()..preedit.encode_utf16().count()),
                window,
                cx,
            );
            require(
                editor.read(cx).value().as_ref() == format!("A{preedit}Z"),
                "Korean marked text accumulated instead of replacing preedit",
            )?;
            require(
                editor.read(cx).is_composing(),
                "Editor did not mark IME composition active",
            )?;
        }
        handler.unmark_text(window, cx);
        require(
            !editor.read(cx).is_composing() && handler.marked_text_range(window, cx).is_none(),
            "Unmark did not end composition",
        )?;
        Ok(())
    })??;
    h.action(cx, Undo).await?;
    require(
        h.update(cx, |view, _, cx| {
            view.active_tab().unwrap().editor.read(cx).value().as_ref() == "A🦀Z"
        })?,
        "Composition undo did not restore the original emoji",
    )?;
    h.action(cx, Redo).await?;
    require(
        h.update(cx, |view, _, cx| {
            view.active_tab().unwrap().editor.read(cx).value().as_ref() == "A한글Z"
        })?,
        "Composition redo did not restore committed Korean",
    )?;
    h.action(cx, Search).await?;
    require(
        h.update(cx, |view, _, cx| {
            view.active_tab()
                .unwrap()
                .editor
                .read(cx)
                .search_session()
                .open
        })?,
        "Editor Find action did not open search",
    )?;
    h.update(cx, |view, window, cx| {
        let editor = view.active_tab().unwrap().editor.clone();
        editor.update(cx, |editor, cx| editor.close_search(cx));
        editor.focus_handle(cx).focus(window, cx);
    })?;
    println!(
        "PASS native editor protocol Korean composition, UTF-16 emoji, Undo/Redo and Find (not OS IME)"
    );
    Ok(())
}

async fn native_case(h: NativeHarness, phase: String, cx: &mut AsyncApp) -> Result<(), String> {
    eprintln!("STAGE native task entered");
    h.wait(cx, "workspace loaded", |view, _| !view.storage_busy)
        .await?;
    if phase == "stability" || phase == "stability-restore" {
        return stability_case(&h, cx, phase == "stability-restore").await;
    }
    if phase == "multicaret-release-performance" {
        multicaret_release_performance(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "multicaret-reference" {
        multicaret_reference(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "multicaret-soak" || phase == "multicaret-restore" {
        multicaret_soak(&h, cx, phase == "multicaret-restore").await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "multicaret" {
        multicaret_case(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "table-data" {
        table_data_case(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "storage-retry" {
        storage_retry_case(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase.starts_with("catalog-") {
        catalog_case(&h, cx, &phase).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase.starts_with("remembered-") {
        remembered_case(&h, cx, &phase).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "routine" {
        routine_panel_fixture(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "postgres" {
        postgres_case(&h, cx).await?;
        return finish_phase(&h, &phase, cx);
    }
    if phase == "flow" {
        eprintln!("STAGE workspace loaded");
        h.action(cx, NewConnection).await?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            let form = view.form.as_mut().expect("connection form");
            form.apply_example(
                "jdbc:postgresql://localhost:5432/example",
                "org.postgresql.Driver",
                window,
                cx,
            );
            require(
                !form.advanced,
                "PostgreSQL example did not use basic fields",
            )?;
            form.database
                .update(cx, |input, cx| input.set_value("한 글/data", window, cx));
            let roundtrip = form.jdbc_url(cx).map_err(|e| e.to_string())?;
            form.use_advanced(true, window, cx)
                .map_err(|e| e.to_string())?;
            require(
                form.url.read(cx).value().as_ref() == roundtrip,
                "Basic to advanced dropped endpoint data",
            )?;
            form.use_advanced(false, window, cx)
                .map_err(|e| e.to_string())?;
            require(
                form.database.read(cx).value().as_ref() == "한 글/data",
                "Advanced round-trip changed database name",
            )?;
            form.use_advanced(true, window, cx)
                .map_err(|e| e.to_string())?;
            let custom = "jdbc:postgresql://localhost:5432/example?ApplicationName=native-test";
            form.url
                .update(cx, |input, cx| input.set_value(custom, window, cx));
            require(
                form.use_advanced(false, window, cx).is_err()
                    && form.advanced
                    && form.url.read(cx).value().as_ref() == custom,
                "Lossy basic conversion silently dropped URL options",
            )?;
            form.apply_example(
                "jdbc:oracle:thin:@tcps://host:2484/service",
                "oracle.jdbc.OracleDriver",
                window,
                cx,
            );
            require(
                form.oracle_tcps && !form.advanced,
                "Oracle basic TCPS example was not preserved",
            )?;
            let pem_path = std::env::temp_dir().join("native-ca.pem");
            form.oracle_pem.update(cx, |input, cx| {
                input.set_value(pem_path.display().to_string(), window, cx)
            });
            require(
                form.draft(cx)
                    .map_err(|e| e.to_string())?
                    .profile
                    .oracle_pem()
                    .as_deref()
                    == Some(pem_path.as_path()),
                "Oracle PEM path was not retained",
            )?;
            form.oracle_pem
                .update(cx, |input, cx| input.set_value("", window, cx));
            let tcps_url = form.jdbc_url(cx).map_err(|e| e.to_string())?;
            require(
                !form.oracle_sid
                    && form.use_oracle_sid(true).is_err()
                    && form.oracle_tcps
                    && !form.oracle_sid
                    && form.jdbc_url(cx).map_err(|e| e.to_string())? == tcps_url,
                "SID selection silently downgraded or changed a TCPS connection",
            )?;
            form.use_advanced(true, window, cx)
                .map_err(|e| e.to_string())?;
            form.use_advanced(false, window, cx)
                .map_err(|e| e.to_string())?;
            require(
                form.oracle_tcps
                    && !form.oracle_sid
                    && form.jdbc_url(cx).map_err(|e| e.to_string())? == tcps_url,
                "TCPS service round-trip changed transport or identifier mode",
            )?;
            form.apply_example(
                "jdbc:oracle:thin:@//host:1521/service",
                "oracle.jdbc.OracleDriver",
                window,
                cx,
            );
            require(
                !form.oracle_sid && !form.oracle_tcps,
                "Oracle preset must default to Service name",
            )?;
            form.use_oracle_sid(true).map_err(|e| e.to_string())?;
            form.database
                .update(cx, |input, cx| input.set_value("ORCL", window, cx));
            let sid_url = "jdbc:oracle:thin:@host:1521:ORCL";
            require(
                form.jdbc_url(cx).map_err(|e| e.to_string())? == sid_url,
                "Oracle SID did not use TCP shorthand",
            )?;
            require(
                form.use_oracle_tcps(true).is_err()
                    && form.oracle_sid
                    && !form.oracle_tcps
                    && form.jdbc_url(cx).map_err(|e| e.to_string())? == sid_url,
                "Enabling TCPS in SID mode changed the endpoint",
            )?;
            form.use_advanced(true, window, cx)
                .map_err(|e| e.to_string())?;
            require(
                form.url.read(cx).value().as_ref() == sid_url,
                "SID advanced URL changed",
            )?;
            form.use_advanced(false, window, cx)
                .map_err(|e| e.to_string())?;
            require(
                form.oracle_sid
                    && !form.oracle_tcps
                    && !form.advanced
                    && form.database.read(cx).value().as_ref() == "ORCL",
                "SID advanced-to-basic round-trip lost mode or identifier",
            )?;
            let reopened = ConnectionForm::new(
                form.draft(cx).map_err(|e| e.to_string())?.profile,
                window,
                cx,
            );
            require(
                reopened.oracle_sid
                    && !reopened.oracle_tcps
                    && !reopened.advanced
                    && reopened.jdbc_url(cx).map_err(|e| e.to_string())? == sid_url,
                "Reopening a saved SID profile changed the endpoint",
            )?;
            form.use_oracle_sid(false).map_err(|e| e.to_string())?;
            form.use_oracle_tcps(true).map_err(|e| e.to_string())?;
            require(
                form.jdbc_url(cx).map_err(|e| e.to_string())?
                    == "jdbc:oracle:thin:@tcps://host:1521/ORCL",
                "Explicit Service name then TCPS selection did not preserve host/port/identifier",
            )?;
            Ok(())
        })??;
        println!(
            "PASS basic/advanced endpoint round-trip, advanced-option preservation, Oracle PEM and SID/TLS form guards"
        );
        h.update(cx, |view, window, cx| {
            view.form.as_mut().unwrap().apply_example(
                "jdbc:sqlite::memory:",
                "org.sqlite.JDBC",
                window,
                cx,
            )
        })?;
        let jar =
            std::env::var("DB_WORKBENCH_TEST_SQLITE_JAR").map_err(|_| "Missing SQLite JAR")?;
        let state =
            std::env::var("DB_WORKBENCH_STATE_DIR").map_err(|_| "Missing isolated state dir")?;
        let url = format!("jdbc:sqlite:{state}/workflow.sqlite");
        h.update(cx, |view, window, cx| {
            let form = view.form.as_ref().expect("NewConnection action opens form");
            for (field, text) in [
                (&form.name, "SQLite native workflow"),
                (&form.url, url.as_str()),
                (&form.class, "org.sqlite.JDBC"),
                (&form.user, ""),
            ] {
                let length = field.read(cx).value().encode_utf16().count();
                field.focus_handle(cx).focus(window, cx);
                let mut handler = ElementInputHandler::new(window.bounds(), field.clone());
                handler.replace_text_in_range(Some(0..length), text, window, cx);
            }
            let length = form.jars.read(cx).value().encode_utf16().count();
            form.jars.focus_handle(cx).focus(window, cx);
            let mut handler = ElementInputHandler::new(window.bounds(), form.jars.clone());
            handler.replace_text_in_range(Some(0..length), &jar, window, cx);
        })?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            // Deterministically exercise the same in-flight lookup as a slow
            // hosted runner. The visible button and controller share this gate.
            view.refresh_drivers(window, cx);
            require(view.driver_loading && !view.can_test_connection(), "Test button stayed enabled during catalog refresh")?;
            view.test_connection(window, cx);
            require(!view.storage_busy && !view.test_preparing && view.test_worker.is_none(), "Disabled Test started a connection")
        })??;
        h.wait(cx, "connection form Test button re-enabled", |view, _| view.can_test_connection()).await?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            view.test_connection(window, cx);
            require(view.storage_busy, "Enabled Test did not begin background validation")
        })??;
        h.wait(cx, "real form test connection closed", |view, _| {
            !view.storage_busy
                && !view.test_preparing
                && view.test_worker.is_none()
                && view.status == "Connection test succeeded · test session closed"
        })
        .await?;
        require(
            h.update(cx, |view, _, _| {
                view.active_tab().unwrap().worker.is_none() && view.profiles.is_empty()
            })?,
            "Test connection consumed a query session or implicitly saved a profile",
        )?;
        println!("PASS connection-test controller opens and closes a separate real JDBC session");
        // Save button's production controller; no alternate data/worker path.
        h.update(cx, |view, window, cx| view.save_connection(window, cx))?;
        h.wait(cx, "profile saved", |view, _| {
            !view.storage_busy && view.form.is_none()
        })
        .await?;
        require(
            h.update(cx, |view, _, _| {
                view.profiles.len() == 1 && view.profiles[0].dialect() == jdbc::SqlDialect::SQLite
            })?,
            "SQLite profile was not persisted",
        )?;
        println!("PASS native profile inputs and background JAR/store registration");
        h.action(cx, Connect).await?;
        h.wait(cx, "SQLite connected", |view, _| {
            view.active_tab().is_some_and(|tab| {
                !tab.busy
                    && tab.worker.is_some()
                    && tab.state.connection == jdbc::ConnectionState::Ready
            })
        })
        .await?;
        require(h.update(cx, |view, _, _| view.active_tab().unwrap().state.transaction == jdbc::TransactionState::ManualIdle)?, "First SQLite worksheet did not start in manual mode")?;
        println!("PASS native Connect action → core actor → real JVM SQLite with manual commit");
        h.update(cx, |view, window, cx| view.delete_connection(window, cx))?;
        require(
            h.update(cx, |view, window, cx| {
                view.profiles.len() == 1 && !window.has_active_dialog(cx) && view.status_error
            })?,
            "Deleting an active connection was not blocked",
        )?;
        h.action(cx, NewQuery).await?;
        h.edit_sql(cx, "SELECT 'second tab draft'")?;
        h.action(cx, PreviousQuery).await?;
        require(
            h.update(cx, |view, _, cx| {
                view.active_tab().unwrap().worker.is_some()
                    && view.active_tab().unwrap().editor.read(cx).value().as_ref() == INITIAL_SQL
            })?,
            "Tab switch lost the original session or SQL",
        )?;
        h.action(cx, NextQuery).await?;
        require(
            h.update(cx, |view, _, cx| {
                view.active_tab().unwrap().worker.is_none()
                    && view.active_tab().unwrap().editor.read(cx).value().as_ref()
                        == "SELECT 'second tab draft'"
            })?,
            "Tab switch leaked a session or replaced the second draft",
        )?;
        h.action(cx, CloseQuery).await?;
        require(
            h.update(cx, |_, window, cx| window.has_active_dialog(cx))?,
            "Second dirty tab did not prompt on close",
        )?;
        h.update(cx, |view, window, cx| {
            window.close_dialog(cx);
            let tab = view.active_tab_mut().unwrap();
            tab.dirty = false;
            let id = tab.id;
            view.close_tab_after_edits(id, window, cx);
        })?;
        require(
            h.update(cx, |view, _, _| {
                view.tabs.len() == 1 && view.active_tab().unwrap().worker.is_some()
            })?,
            "Closing second tab affected the original session",
        )?;
        println!(
            "PASS tab switch preserves independent SQL/session and active-profile deletion is blocked"
        );
        input_protocol(&h, cx).await?;
        h.sql(
            cx,
            "CREATE TABLE e2e_items (id INTEGER PRIMARY KEY, value TEXT)",
        )
        .await?;
        h.sql(cx, "INSERT INTO e2e_items VALUES (1, '한글')")
            .await?;
        h.sql(cx, "SELECT id, value, NULL AS missing FROM e2e_items")
            .await?;
        let rows = h.rows(cx)?;
        require(
            rows.len() == 1
                && rows[0].len() == 3
                && matches!(&rows[0][1], jdbc::Value::Text(value) if value == "한글")
                && matches!(rows[0][2], jdbc::Value::Null),
            "Typed query grid mismatch",
        )?;
        require(
            h.update(cx, |view, _, _| view.active_tab().unwrap().dirty)?,
            "Native editor Change event did not mark SQL dirty",
        )?;
        println!("PASS native SQL input, Execute action, typed grid and Unicode/NULL");
        h.update(cx, |view, _, cx| {
            view.metadata(MetadataTarget::Tables(String::new()), cx)
        })?;
        h.wait(cx, "table metadata", |view, _| {
            view.active_tab().is_some_and(|tab| {
                !tab.busy && tab.tables.iter().any(|(name, _)| name == "e2e_items")
            })
        })
        .await?;
        h.update(cx, |view, _, cx| {
            view.metadata(
                MetadataTarget::Columns(String::new(), "e2e_items".into()),
                cx,
            )
        })?;
        h.wait(cx, "column metadata", |view, _| {
            view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.has_result)
        })
        .await?;
        require(
            h.rows(cx)?.len() == 2,
            "Column metadata did not contain two columns",
        )?;
        println!("PASS lazy table/column metadata through real worker");
        grid_workflow(&h, cx).await?;
        let selected_sql = "SELECT 999 AS ignored; SELECT 42 AS selected_value; -- keep this";
        h.edit_sql(cx, selected_sql)?;
        h.update(cx, |view, _, cx| {
            view.active_tab().unwrap().editor.update(cx, |editor, cx| {
                editor.set_selected_range(
                    selected_sql.find("SELECT 42").unwrap()..selected_sql.len(),
                    cx,
                );
            });
        })?;
        h.key_chord(
            cx,
            if cfg!(target_os = "macos") {
                "cmd-enter"
            } else {
                "ctrl-enter"
            },
        )
        .await?;
        h.wait(cx, "selected statement result", |view, _| {
            view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.has_result)
        })
        .await?;
        require(
            h.rows(cx)?.first().is_some_and(|row| {
                matches!(
                    row.first(),
                    Some(jdbc::Value::Int32(42) | jdbc::Value::Int64(42))
                )
            }),
            "Selected SQL did not execute independently of other statements",
        )?;
        require(
            h.update(cx, |view, _, cx| {
                view.active_tab().unwrap().editor.read(cx).value().as_ref() == selected_sql
            })?,
            "Executing the selection changed the SQL document",
        )?;
        println!("PASS configured execute keyboard chord runs exactly the selected statement and preserves the document");
        h.action(cx, Commit).await?;
        h.wait(cx, "manual transaction", |view, _| {
            view.active_tab().is_some_and(|tab| {
                !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualIdle
            })
        })
        .await?;
        h.sql(cx, "INSERT INTO e2e_items VALUES (2, 'must rollback')")
            .await?;
        h.edit_sql(cx, "INSERT INTO e2e_items VALUES (1, 'duplicate')")?;
        h.action(cx, ExecuteQuery).await?;
        h.wait(cx, "failed manual transaction", |view, _| {
            view.active_tab().is_some_and(|tab| {
                !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualFailed
            })
        })
        .await?;
        require(
            h.update(cx, |view, _, cx| {
                !view.action_allowed(&ExecuteQuery, cx)
                    && !view.action_allowed(&Commit, cx)
                    && view.action_allowed(&Rollback, cx)
                    && view.action_allowed(&Disconnect, cx)
            })?,
            "Failed transaction action policy mismatch",
        )?;
        h.action(cx, Commit).await?;
        require(
            h.update(cx, |view, _, _| {
                view.active_tab().is_some_and(|tab| {
                    !tab.busy && tab.state.transaction == jdbc::TransactionState::ManualFailed
                })
            })?,
            "Commit escaped the failed transaction guard",
        )?;
        println!("PASS failed transaction blocks execute/commit and preserves rollback/close");
        h.wait(cx, "checkpoint before cancelled close", |view, _| {
            view.active_tab().is_some_and(|tab| tab.persisted_revision == tab.recovery_revision && !view.recovery_busy)
        }).await?;
        let draft_id = h.update(cx, |view, window, cx| {
            let tab = view.active_tab().unwrap();
            let id = tab.id;
            let draft_id = tab.draft_id.clone();
            view.close_tab_after_edits(id, window, cx);
            draft_id
        })?;
        require(h.update(cx, |_, window, cx| window.has_active_dialog(cx))?, "Pending close did not require transaction resolution")?;
        h.update(cx, |view, window, cx| {
            window.close_dialog(cx);
            view.quitting = false;
        })?;
        cx.background_executor().timer(Duration::from_millis(300)).await;
        h.wait(cx, "cancelled-close recovery settled", |view, _| !view.recovery_busy && view.draft_deletions.is_empty()).await?;
        let drafts = cx.background_spawn(async { Store::open_default()?.drafts() }).await.map_err(|e| e.to_string())?;
        require(drafts.iter().any(|draft| draft.tab_id == draft_id && draft.sql.contains("duplicate")), "Cancelled pending-transaction close deleted the still-open SQL recovery checkpoint")?;
        println!("PASS cancelled transaction-close preserves the current SQL recovery checkpoint");

        h.action(cx, Disconnect).await?;
        require(
            h.update(cx, |_, window, cx| window.has_active_dialog(cx))?,
            "Pending transaction did not show a close dialog",
        )?;
        h.update(cx, |view, window, cx| {
            window.close_dialog(cx);
            let id = view.active_tab().unwrap().id;
            view.resolve_and_close(id, false, true, cx);
            let editor = view.active_tab().unwrap().editor.clone();
            let length = editor.read(cx).value().encode_utf16().count();
            let mut handler = ElementInputHandler::new(window.bounds(), editor);
            handler.replace_text_in_range(Some(0..length), "SELECT 'typed while closing'", window, cx);
        })?;
        h.wait(cx, "rollback and disconnect", |view, _| {
            view.tabs.is_empty() || view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.worker.is_none())
        })
        .await?;
        require(h.update(cx, |view, _, cx| view.active_tab().is_some_and(|tab| tab.dirty && tab.editor.read(cx).value().as_ref() == "SELECT 'typed while closing'"))?, "New SQL typed during async close was discarded")?;
        println!("PASS SQL typed during asynchronous close remains in an open disconnected tab");
        h.action(cx, Connect).await?;
        h.wait(cx, "reconnect", |view, _| {
            view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.worker.is_some())
        })
        .await?;
        h.sql(cx, "SELECT count(*) AS n FROM e2e_items").await?;
        let rows = h.rows(cx)?;
        require(
            rows.len() == 1 && matches!(rows[0][0], jdbc::Value::Int32(1) | jdbc::Value::Int64(1)),
            "Rollback-close persisted the uncommitted row",
        )?;
        println!("PASS pending-transaction dialog and rollback-close/reconnect");
        finish_read_transaction(&h, cx).await?;
        h.action(cx, Disconnect).await?;
        h.wait(cx, "final disconnect", |view, _| {
            view.active_tab()
                .is_some_and(|tab| !tab.busy && tab.worker.is_none())
        })
        .await?;
        h.update(cx, |view, window, cx| view.delete_connection(window, cx))?;
        require(
            h.update(cx, |_, window, cx| window.has_active_dialog(cx))?,
            "Disconnected profile deletion did not ask for confirmation",
        )?;
        h.update(cx, |view, window, cx| {
            window.close_dialog(cx);
            let profile = view.selected_profile().unwrap();
            view.delete_profile_background(profile, cx);
        })?;
        h.wait(cx, "profile deleted", |view, _| {
            !view.storage_busy && view.profiles.is_empty()
        })
        .await?;
        require(
            h.update(cx, |view, _, _| {
                view.tabs.len() == 1 && view.active_tab().unwrap().profile.is_none()
            })?,
            "Profile deletion did not retain SQL and remove stale connection context",
        )?;
        println!(
            "PASS confirmed profile deletion preserves SQL and detaches its connection context"
        );
        let sql_path = PathBuf::from(&state).join("saved-query.sql");
        h.edit_sql(cx, "SELECT 10")?;
        h.update(cx, |view, window, cx| {
            let tab = view.active_tab_mut().unwrap();
            tab.path = Some(sql_path.clone());
            tab.file_version = None;
            view.save_sql(false, window, cx);
            require(
                view.active_tab().unwrap().save_pending,
                "First save did not become pending",
            )
            .unwrap();
            let editor = view.active_tab().unwrap().editor.clone();
            let len = editor.read(cx).value().encode_utf16().count();
            let mut handler = ElementInputHandler::new(window.bounds(), editor);
            handler.replace_text_in_range(Some(0..len), "SELECT 20", window, cx);
            view.save_sql(false, window, cx);
            let id = view.active_tab().unwrap().id;
            view.request_close_tab(id, window, cx);
            require(view.tabs.len() == 1, "Close during save discarded tab").unwrap();
        })?;
        h.wait(cx, "first SQL snapshot saved", |view, _| {
            !view.active_tab().unwrap().save_pending
        })
        .await?;
        require(
            std::fs::read_to_string(&sql_path).map_err(|e| e.to_string())? == "SELECT 10",
            "Concurrent save overwrote the in-flight snapshot",
        )?;
        require(
            h.update(cx, |view, _, _| view.active_tab().unwrap().dirty)?,
            "Newer edit lost its dirty state",
        )?;
        h.action(cx, SaveQuery).await?;
        h.wait(cx, "latest SQL saved", |view, _| {
            !view.active_tab().unwrap().save_pending
        })
        .await?;
        require(
            std::fs::read_to_string(&sql_path).map_err(|e| e.to_string())? == "SELECT 20",
            "Latest SQL did not save after pending completed",
        )?;
        std::fs::write(&sql_path, "SELECT external").map_err(|e| e.to_string())?;
        h.edit_sql(cx, "SELECT my_edits")?;
        h.action(cx, SaveQuery).await?;
        h.wait(cx, "external edit conflict", |view, _| {
            !view.active_tab().unwrap().save_pending
        })
        .await?;
        require(
            h.update(cx, |_, window, cx| window.has_active_dialog(cx))?,
            "External modification did not show conflict dialog",
        )?;
        require(
            std::fs::read_to_string(&sql_path).map_err(|e| e.to_string())? == "SELECT external",
            "External file was overwritten",
        )?;
        h.update(cx, |_, window, cx| window.close_dialog(cx))?;
        println!("PASS pending SQL saves, close protection and external-file conflict dialog");
        h.wait(cx, "previous recovery settled", |view, _| !view.recovery_busy && view.active_tab().is_some_and(|tab| tab.persisted_revision == tab.recovery_revision && tab.checkpoint_pending_since.is_none())).await?;
        let draft_id = h.update(cx, |view, _, _| view.active_tab().unwrap().draft_id.clone())?;
        let marker = format!("continuous_{}_{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let started = Instant::now();
        let mut last_input = started;
        let mut max_input_gap = Duration::ZERO;
        let mut input_count = 0;
        let mut disk_checkpoint = None;
        let mut request_observed = None;
        let mut max_pending_age = Duration::ZERO;
        while started.elapsed() < Duration::from_secs(15) && disk_checkpoint.is_none() {
            input_count += 1;
            max_input_gap = max_input_gap.max(last_input.elapsed());
            h.edit_sql(cx, &format!("SELECT {input_count} AS {marker}"))?;
            last_input = Instant::now();
            let (busy, age) = h.update(cx, |view, _, _| (view.recovery_busy, view.active_tab().unwrap().checkpoint_pending_since.map(|at| at.elapsed())))?;
            if busy { request_observed.get_or_insert(started.elapsed()); }
            if let Some(age) = age { max_pending_age = max_pending_age.max(age); }
            let drafts = cx.background_spawn(async { Store::open_default()?.drafts() }).await.map_err(|e| e.to_string())?;
            if drafts.iter().any(|draft| draft.tab_id == draft_id && draft.sql.contains(&marker)) {
                disk_checkpoint = Some(started.elapsed());
            }
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
        println!("MEASURE continuous checkpoint: disk={disk_checkpoint:?}, request_observed={request_observed:?}, max_input_gap={max_input_gap:?}, max_pending_age={max_pending_age:?}, inputs={input_count}");
        require(disk_checkpoint.is_some(), "No current-run continuous-input SQL checkpoint reached disk within the observation window")?;
        require(max_input_gap < Duration::from_secs(1), "Host event-loop stalls introduced an idle interval; continuous-input acceptance is inconclusive")?;
        require(max_pending_age < Duration::from_secs(6), "Responsive event loop exceeded the five-second recovery scheduling contract")?;
        println!("PASS current-run continuous SQL reached disk before any one-second input idle interval");
        h.edit_sql(cx, RECOVERY_SQL)?;
        h.wait(cx, "recovery persisted", |view, _| {
            view.active_tab().is_some_and(|tab| {
                tab.dirty
                    && tab.recovery_revision > 0
                    && tab.persisted_revision == tab.recovery_revision
                    && !tab.recovery_failed
            })
        })
        .await?;
        h.action(cx, CloseQuery).await?;
        require(
            h.update(cx, |view, window, cx| {
                view.tabs.len() == 1 && window.has_active_dialog(cx)
            })?,
            "Dirty close did not preserve tab and prompt",
        )?;
        println!("PASS dirty-close dialog; draft persisted before abrupt process exit");
        // Intentional process exit: skips view Drop and graceful close. The parent
        // launches a different process to prove disk reconstruction, not a mock.
        std::fs::write(
            PathBuf::from(std::env::var_os("DB_WORKBENCH_STATE_DIR").unwrap()).join("flow.done"),
            "passed",
        )
        .unwrap();
        std::process::exit(0);
    }
    require(
        h.update(cx, |view, _, cx| {
            view.tabs.iter().any(|tab| {
                tab.editor.read(cx).value().as_ref() == RECOVERY_SQL
                    && tab.dirty
                    && tab.worker.is_none()
            })
        })?,
        "Restart did not recover SQL without a DB session",
    )?;
    println!("PASS fresh process recovered exact SQL with no automatic connection");
    if phase == "restore" {
        h.action(cx, ShowSettings).await?;
        h.wait(cx, "settings action opened pane", |view, _| {
            view.settings.is_some()
        })
        .await?;
        h.update(cx, |view, window, cx| {
            view.save_settings(window, cx);
            view.toggle_theme(window, cx);
            require(
                view.preferences.theme == core::Theme::Light,
                "Theme wrote an older preference snapshot while Settings was saving",
            )
        })??;
        h.wait(cx, "settings with disabled shortcuts", |view, _| {
            !view.storage_busy && view.settings.is_none()
        })
        .await?;
        let keys = cx
            .background_spawn(async { Store::open_default()?.keybindings() })
            .await
            .map_err(|error| error.to_string())?;
        require(
            keys.values().any(String::is_empty),
            "Disabled shortcuts were not preserved",
        )?;
        println!("PASS atomic settings save with unassigned shortcuts");
        h.action(cx, ToggleTheme).await?;
        h.wait(cx, "dark theme applied", |view, cx| {
            view.preferences.theme == core::Theme::Dark && cx.theme().is_dark()
        })
        .await?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let saved = cx
                .background_spawn(async { Store::open_default()?.preferences() })
                .await
                .map_err(|e| e.to_string())?;
            if saved.theme == core::Theme::Dark {
                break;
            }
            require(Instant::now() < deadline, "Dark theme was not persisted")?;
            cx.background_executor()
                .timer(Duration::from_millis(30))
                .await;
        }
        println!("PASS final dark-mode action and persisted preference");
    } else {
        require(
            h.update(cx, |view, _, cx| {
                view.preferences.theme == core::Theme::Dark && cx.theme().is_dark()
            })?,
            "Dark theme did not restore in fresh native window",
        )?;
        println!("PASS dark mode restored on another process launch");
    }
    finish_phase(&h, &phase, cx)
}

fn finish_phase(h: &NativeHarness, phase: &str, cx: &mut AsyncApp) -> Result<(), String> {
    std::fs::write(
        PathBuf::from(std::env::var_os("DB_WORKBENCH_STATE_DIR").unwrap())
            .join(format!("{phase}.done")),
        "passed",
    )
    .map_err(|error| error.to_string())?;
    h.handle
        .update(cx, |_, window, _| window.remove_window())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn native_test_main() {
    let phase = std::env::args().skip_while(|arg| arg != "--phase").nth(1);
    if let Some(phase) = phase {
        if phase == "catalog-legacy-identity" {
            catalog_legacy_identity().expect("isolated legacy credential identity migration");
            return;
        }
        if phase == "catalog-cleanup" {
            cleanup_catalog().expect("synthetic driver-catalog credential cleanup");
            return;
        }
        if phase == "remembered-cleanup" {
            cleanup_remembered().expect("synthetic credential cleanup");
            return;
        }
        if phase == "remembered-stale" {
            seed_stale_remembered().expect("synthetic stale credential");
        }
        if phase == "table-data" { prepare_table_data_fixture().expect("private table data fixture"); }
        if phase == "postgres" {
            prepare_postgres().expect("isolated loopback PostgreSQL fixtures");
        }
        if phase == "stability" || phase == "multicaret-soak" {
            prepare_stability().expect("isolated stability fixtures");
        }
        let background_stability = phase.starts_with("stability")
            && std::env::var_os("DB_WORKBENCH_FIXTURE_FOREGROUND").is_none();
        // This test models active typing even while its window is occluded. App Nap
        // may otherwise suspend timers. Do not wake the display or prevent system sleep.
        #[cfg(target_os = "macos")]
        let (info, token) = {
            use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
            let info = NSProcessInfo::processInfo();
            let token = info.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                &NSString::from_str("Native SQL worksheet acceptance"),
            );
            (info, token)
        };
        if phase == "flow" || phase == "storage-retry" {
            let prefs = Preferences {
                recovery_enabled: true,
                row_limit: 1000,
                theme: core::Theme::Light,
                ..Preferences::default()
            };
            Store::open_default()
                .expect("isolated store")
                .save_preferences(&prefs)
                .expect("fixture preferences");
        }
        let succeeded = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let result = succeeded.clone();
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                eprintln!("STAGE application run callback");
                gpui_kit::init(cx);
                eprintln!("STAGE GPUI Kit initialized");
                let bounds = Bounds {
                    origin: Point::default(),
                    size: size(px(1600.), px(1200.)),
                };
                let (handle, view) = gpui_kit::open_window(
                    WindowOptions {
                        show: true,
                        focus: !background_stability,
                        titlebar: Some(TitlebarOptions {
                            title: Some("DB Workbench · automated database fixtures".into()),
                            ..TitleBar::title_bar_options()
                        }),
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(900.), px(640.))),
                        ..TitleBar::window_options()
                    },
                    cx,
                    |window, cx| cx.new(|cx| Workbench::new(window, cx)),
                )
                .expect("native test window");
                if !background_stability {
                    cx.activate(true);
                }
                eprintln!("STAGE native window created");
                cx.spawn(async move |cx| {
                    match native_case(NativeHarness { handle, view }, phase, cx).await {
                        Ok(()) => {
                            result.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        Err(error) => {
                            eprintln!("FAIL native workflow: {error}");
                            std::process::exit(1);
                        }
                    }
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        #[cfg(target_os = "macos")]
        {
            // This is the token returned by this NSProcessInfo's beginActivity call.
            unsafe { info.endActivity(&token) };
        }
        if !succeeded.load(std::sync::atomic::Ordering::SeqCst) {
            std::process::exit(1);
        }
        return;
    }
    for name in [
        "DB_WORKBENCH_JAVA",
        "DB_WORKBENCH_WORKER",
        "DB_WORKBENCH_TEST_SQLITE_JAR",
    ] {
        let path = PathBuf::from(
            std::env::var_os(name)
                .unwrap_or_else(|| panic!("Set {name} to an absolute test dependency path")),
        );
        assert!(
            path.is_absolute() && path.is_file(),
            "{name} must identify an existing absolute file"
        );
    }
    let root = std::env::temp_dir().join(format!(
        "db-workbench-native-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("isolated test directory");
    for phase in ["routine", "table-data", "storage-retry", "flow", "restore", "verify-theme", "multicaret"] {
        let phase_state = if matches!(phase, "multicaret" | "routine" | "table-data") {
            root.join(phase)
        } else {
            root.clone()
        };
        std::fs::create_dir_all(&phase_state).expect("isolated phase directory");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--phase", phase])
            .env("DB_WORKBENCH_STATE_DIR", &phase_state)
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .expect("native phase child");
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            if child.try_wait().expect("poll child").is_some() {
                break;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "Native phase {phase} timed out; state retained at {}",
                    root.display()
                );
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let output = child.wait_with_output().expect("phase output");
        print!("{}", String::from_utf8_lossy(&output.stdout));
        if !output.status.success() || !phase_state.join(format!("{phase}.done")).is_file() {
            eprintln!("{}", String::from_utf8_lossy(&output.stderr));
            panic!(
                "Native phase {phase} failed; state retained at {}",
                root.display()
            );
        }
    }
    println!(
        "PASS native workflow suite; isolated evidence: {}",
        root.display()
    );
}
