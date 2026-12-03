// Included only by the native integration executable.
fn hosted_runner() -> bool {
    std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
}
impl NativeHarness {
    fn frame(&self, cx: &mut AsyncApp) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            })
            .map_err(|error| error.to_string())
    }
    async fn mouse_click(&self, cx: &mut AsyncApp, position: Point<Pixels>) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
            })
            .map_err(|error| error.to_string())?;
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        self.handle
            .update(cx, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            })
            .map_err(|error| error.to_string())?;
        self.frame(cx)
    }
}

async fn hosted_copy(h: &NativeHarness, cx: &mut AsyncApp, chord: &str, expected: &str) -> Result<(), String> {
    require(
        hosted_runner(),
        "Clipboard access is restricted to hosted CI",
    )?;
    h.update(cx, |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("fixture before copy".into()));
    })?;
    h.key_chord(cx, chord).await?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let copied = h.update(cx, |_, _, cx| {
            cx.read_from_clipboard().and_then(|item| item.text())
        })?;
        if copied.as_deref() == Some(expected) || (expected.is_empty() && copied.is_none()) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("Actual hosted clipboard mismatch: expected {} bytes, received {:?} bytes, prefix {:?}", expected.len(), copied.as_ref().map(String::len), copied.as_ref().map(|text| text.chars().take(24).collect::<String>())));
        }
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
}

async fn grid_workflow(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    use gpui_kit::component::table::TableDelegate;
    h.update(cx, |_, window, _| window.resize(size(px(900.), px(640.))))?;
    h.frame(cx)?;
    let columns = (0..80)
        .map(|column| format!("i * 1000 + {column} AS c{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "WITH RECURSIVE n(i) AS (VALUES (1) UNION ALL SELECT i+1 FROM n WHERE i<1300) SELECT {columns} FROM n ORDER BY i"
    );
    h.sql(cx, &sql).await?;
    loop {
        let more = h.update(cx, |view, _, cx| {
            view.active_tab()
                .unwrap()
                .grid
                .read(cx)
                .delegate()
                .buffer
                .has_more()
        })?;
        if !more {
            break;
        }
        h.action(cx, FetchNext).await?;
        h.wait(cx, "wide result page", |view, _| {
            view.active_tab().is_some_and(|tab| !tab.busy)
        })
        .await?;
    }
    h.frame(cx)?;
    require(
        h.update(cx, |view, _, cx| {
            let tab = view.active_tab().unwrap();
            let table = tab.grid.read(cx);
            table.delegate().buffer.rows().len() == 1000
                && table.delegate().buffer.columns().len() == 80
                && table.delegate().buffer.limited()
                && !table.delegate().buffer.has_more()
                && tab.result_id.is_none()
                && tab.status.contains("limit reached")
        })?,
        "Row cap status, cursor closure and displayed result model disagree",
    )?;
    // Native resize/layout callbacks are asynchronous; allow one event-loop turn
    // before reading virtualization state, without pumping frames while waiting on JDBC.
    cx.background_executor().timer(Duration::from_millis(150)).await;
    h.frame(cx)?;
    let initial = h.update(cx, |view, _, cx| {
        let table = view.active_tab().unwrap().grid.read(cx);
        (
            table.visible_range().rows().clone(),
            table.visible_range().cols().clone(),
        )
    })?;
    println!("MEASURE initial virtual ranges: {initial:?}");
    let geometry = h.update(cx, |view, window, cx| {
        let table = view.active_tab().unwrap().grid.read(cx);
        format!("window={:?}, viewport={:?}, visible={:?}, grid={:?}", window.bounds(), window.viewport_size(), window.fully_visible_bounds(), table.vertical_scroll_handle.0.borrow().base_handle.bounds())
    })?;
    println!("MEASURE native grid geometry: {geometry}");
    if hosted_runner() && (initial.0.is_empty() || initial.1.is_empty()) {
        let output = PathBuf::from(std::env::var_os("DB_WORKBENCH_STATE_DIR").unwrap()).join("layout-diagnostic.png");
        let result = cx.background_spawn(async move {
            std::process::Command::new("python")
                .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/capture_window.py"))
                .arg(std::process::id().to_string()).arg(output).output()
        }).await;
        if let Ok(result) = result { println!("CAPTURE layout diagnostic: {} {}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr)); }
    }

    require(
        !initial.0.is_empty()
            && initial.0.len() < 1000
            && !initial.1.is_empty()
            && initial.1.len() < 80,
        "Wide table did not expose bounded virtual row/column ranges",
    )?;
    h.action(cx, FocusNext).await?;
    require(
        h.update(cx, |view, window, cx| {
            view.active_tab()
                .unwrap()
                .grid
                .focus_handle(cx)
                .is_focused(window)
        })?,
        "Editor-to-grid focus action failed",
    )?;
    h.update(cx, |view, _, cx| {
        view.active_tab().unwrap().grid.update(cx, |table, cx| {
            table.set_selected_cell(900, 70, cx);
            table.scroll_to_row(900, cx);
            table.scroll_to_col(70, cx);
        });
    })?;
    h.frame(cx)?;
    h.key_chord(cx, "down").await?;
    h.key_chord(cx, "right").await?;
    h.frame(cx)?;
    let moved = h.update(cx, |view, _, cx| {
        let table = view.active_tab().unwrap().grid.read(cx);
        (
            table.selection(),
            table.visible_range().rows().clone(),
            table.visible_range().cols().clone(),
        )
    })?;
    require(
        matches!(moved.0, TableSelection::Cell(901, 71))
            && moved.1.contains(&901)
            && moved.2.contains(&71),
        "Virtual scrolling/key navigation targeted the wrong row or column",
    )?;
    h.update(cx, |view, window, cx| {
        let table = view.active_tab().unwrap().grid.read(cx);
        let bounds = table.vertical_scroll_handle.0.borrow().base_handle.bounds();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: bounds.center(),
                delta: ScrollDelta::Pixels(point(px(-300.), px(-120.))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    h.frame(cx)?;
    h.action(cx, FetchNext).await?;
    require(
        h.update(cx, |view, _, cx| {
            view.active_tab()
                .unwrap()
                .grid
                .read(cx)
                .delegate()
                .buffer
                .rows()
                .len()
                == 1000
        })?,
        "Fetch after row cap changed the result",
    )?;
    h.action(cx, FocusNext).await?; // grid -> explorer search
    h.action(cx, FocusNext).await?; // explorer -> SQL editor
    require(
        h.update(cx, |view, window, cx| {
            view.active_tab()
                .unwrap()
                .editor
                .focus_handle(cx)
                .is_focused(window)
        })?,
        "Focus cycle did not return to the SQL editor",
    )?;
    println!(
        "PASS 80-column/1000-row virtual ranges {initial:?} -> {moved:?}, scroll/key navigation, focus and row-cap guard"
    );

    h.sql(cx, "SELECT NULL AS missing, '' AS empty_text, replace(hex(zeroblob(6000)), '0', 'x') AS long_text, '한글' || char(9) || '\"값\"' || char(10) || '끝' AS unicode_text").await?;
    h.frame(cx)?;
    let long = "x".repeat(12000);
    require(h.update(cx, |view, _, cx| {
        let table = view.active_tab().unwrap().grid.read(cx);
        let preview = table.delegate().cell_label(0, 2, cx).unwrap();
        table.delegate().cell_label(0, 0, cx).as_deref() == Some("NULL")
            && table.delegate().cell_label(0, 1, cx).as_deref() == Some("''")
            && preview.len() < 12000 && preview.ends_with('…')
            && matches!(&table.delegate().buffer.rows()[0][2], jdbc::Value::Text(text) if text == &long)
    })?, "NULL/empty/long-value preview did not preserve the typed source")?;
    let bounds = h.update(cx, |view, _, cx| {
        view.active_tab()
            .unwrap()
            .grid
            .read(cx)
            .vertical_scroll_handle
            .0
            .borrow()
            .base_handle
            .bounds()
    })?;
    h.mouse_click(
        cx,
        point(bounds.origin.x + px(450.), bounds.origin.y + px(12.)),
    )
    .await?;
    let (selection, focused, copy_bound) = h.update(cx, |view, window, cx| {
        let grid = &view.active_tab().unwrap().grid;
        let focus = grid.focus_handle(cx);
        (grid.read(cx).selection(), focus.is_focused(window),
         !window.bindings_for_action_in(&CopyGridSelection, &focus).is_empty())
    })?;
    require(selection == TableSelection::Cell(0, 2), "Click did not select the long-value cell")?;
    require(focused, "Clicking the cell kept keyboard focus outside the grid")?;
    require(copy_bound, "Focused grid has no standard copy binding")?;
    if hosted_runner() {
        let primary_copy = if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" };
        hosted_copy(h, cx, "ctrl-c", &long).await?;
        h.key_chord(cx, "right").await?;
        hosted_copy(h, cx, primary_copy, "한글\t\"값\"\n끝").await?;
        println!("PASS grid click and copy keystrokes copy full and multiline cell values");
        h.mouse_click(
            cx,
            point(bounds.origin.x + px(5.), bounds.origin.y + px(12.)),
        )
        .await?;
        require(
            h.update(cx, |view, _, cx| {
                matches!(
                    view.active_tab().unwrap().grid.read(cx).selection(),
                    TableSelection::Row(0)
                )
            })?,
            "Native row-header mouse event did not select row zero",
        )?;
        let row = format!("\\N\t\"\"\t{long}\t\"한글\t\"\"값\"\"\n끝\"");
        hosted_copy(h, cx, primary_copy, &row).await?;
        let tsv_copy = if cfg!(target_os = "macos") { "cmd-shift-c" } else { "ctrl-shift-c" };
        hosted_copy(h, cx, tsv_copy, &row).await?;
        h.update(cx, |view, window, cx| {
            view.focus_query(window, cx);
            view.active_tab().unwrap().editor.update(cx, |editor, cx| {
                editor.set_selected_range(0..6, cx);
            });
        })?;
        hosted_copy(h, cx, primary_copy, "SELECT").await?;
        println!(
            "PASS grid row TSV and focused SQL editor copy through real clipboard"
        );
    } else {
        println!(
            "NOT_RUN hosted-only clipboard checks; local clipboard was neither read nor written"
        );
    }
    h.update(cx, |view, window, cx| {
        view.active_tab()
            .unwrap()
            .grid
            .update(cx, |table, cx| table.set_selected_cell(0, 2, cx));
        view.inspect_cell(window, cx);
    })?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if h.update(cx, |_, window, cx| window.has_active_dialog(cx))? {
            break;
        }
        require(Instant::now() < deadline, "Cell inspector did not open")?;
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
    h.frame(cx)?;
    require(
        h.update(cx, |view, window, cx| {
            let Some(input) = window.focused_input(cx) else {
                return false;
            };
            let Some(editor) = input.as_editor().cloned() else {
                return false;
            };
            if editor.entity_id() == view.active_tab().unwrap().editor.entity_id() {
                return false;
            }
            let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
            handler.replace_text_in_range(
                Some(0..12000),
                "must not modify readonly value",
                window,
                cx,
            );
            editor.read(cx).value().as_ref() == long
        })?,
        "Readonly focused inspector did not preserve the complete delivered value",
    )?;
    h.update(cx, |view, window, cx| {
        window.close_dialog(cx);
        view.focus_query(window, cx);
    })?;
    h.frame(cx)?;
    println!(
        "PASS native cell selection, bounded preview, NULL/empty distinction and readonly full-value inspector"
    );
    hosted_screenshots(h, cx).await?;
    Ok(())
}

async fn hosted_screenshots(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    h.sql(cx, "WITH orders(customer_id, region, quantity, price) AS (\n  VALUES (1, 'Seoul', 3, 24.5), (1, 'Tokyo', 2, 39.0),\n         (1, 'Seoul', 4, 18.0), (1, 'London', 5, 21.0),\n         (1, 'Paris', 2, 45.0)\n)\nSELECT o.region, count(*) AS orders,\n       sum(o.quantity) AS units,\n       sum(o.quantity * o.price) AS revenue\nFROM orders o JOIN e2e_items i ON i.id = o.customer_id\nGROUP BY o.region\nORDER BY revenue DESC").await?;
    require(h.rows(cx)?.len() == 4, "Screenshot aggregate fixture did not produce four real rows")?;
    if !hosted_runner() {
        println!("NOT_RUN own-window screenshots: hosted runners only");
        return Ok(());
    }
    h.update(cx, |_, window, _| window.resize(size(px(1044.), px(900.))))?;
    for name in ["light", "dark", "dark-narrow"] {
        if name == "dark" {
            h.action(cx, ToggleTheme).await?;
            h.wait(cx, "screenshot dark theme", |view, cx| {
                !view.storage_busy && cx.theme().is_dark()
            }).await?;
        }
        if name == "dark-narrow" {
            h.update(cx, |view, window, cx| {
                window.resize(size(px(900.), px(850.)));
                view.active_tab().unwrap().grid.update(cx, |table, cx| table.set_selected_col(2, cx));
            })?;
        }
        h.frame(cx)?;
        cx.background_executor().timer(Duration::from_millis(150)).await;
        let output = PathBuf::from(std::env::var_os("DB_WORKBENCH_STATE_DIR").unwrap()).join(format!("{name}.png"));
        let result = cx.background_spawn(async move {
            std::process::Command::new("python")
                .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/capture_window.py"))
                .arg(std::process::id().to_string()).arg(output).output()
        }).await;
        match result {
            Ok(result) => println!("CAPTURE {name}: {} {}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr)),
            Err(error) => println!("UNAVAILABLE {name} screenshot: {error}"),
        }
    }
    h.update(cx, |_, window, _| window.resize(size(px(900.), px(850.))))?;
    h.action(cx, ToggleTheme).await?;
    h.wait(cx, "restore light after screenshots", |view, cx| {
        !view.storage_busy && !cx.theme().is_dark()
    }).await?;
    Ok(())
}
