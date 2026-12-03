// Included by app.rs. Table drafts live only in this session's memory.
struct TableView {
    schema: core::TableSchema,
    drafts: core::CellDrafts,
    latest: Option<Vec<Vec<jdbc::Value>>>,
    stale: bool,
    applied: bool,
    touched_only: bool,
}
struct CellEditor {
    tab_id: u64,
    row: usize,
    col: usize,
    input: Entity<gpui_kit::component::input::TextareaState>,
    error: Option<String>,
    initial_null: bool,
}
impl Workbench {
    fn open_table_data(&mut self, schema: String, table: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let identity = core::TableIdentity {
            catalog: tab.selected_catalog.clone(),
            schema,
            table,
        };
        self.submit_active(
            core::Command::LoadTable {
                identity,
                options: self.execute_options(),
            },
            "Reading table identity, columns and complete primary key…",
            cx,
        );
    }
    fn table_can_edit(tab: &QueryTab) -> bool {
        !tab.busy
            && tab.worker.is_some()
            && tab.state.connection == jdbc::ConnectionState::Ready
            && matches!(
                tab.state.transaction,
                jdbc::TransactionState::ManualIdle | jdbc::TransactionState::ManualActive
            )
            && tab
                .table_data
                .as_ref()
                .is_some_and(|t| !t.stale && t.schema.readonly_reason.is_none())
    }
    fn edit_selected_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let TableSelection::Cell(row, col) = tab.grid.read(cx).selection() else {
            self.message("Select a single table cell to edit.", true, cx);
            return;
        };
        self.edit_table_cell(row, col, window, cx);
    }
    fn edit_table_cell(
        &mut self,
        row: usize,
        col: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if !Self::table_can_edit(tab) {
            self.message("Open a verified table in a ready Manual session; refresh after transaction changes.",true,cx);
            return;
        }
        let table = tab.table_data.as_ref().unwrap();
        if let Some(reason) = table.schema.edit_reason(col) {
            self.message(reason, true, cx);
            return;
        }
        let Some(original) = tab
            .grid
            .read(cx)
            .delegate()
            .buffer
            .rows()
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
        else {
            return;
        };
        let pending = table
            .drafts
            .values()
            .get(&(row, col))
            .unwrap_or(&original)
            .clone();
        let original_text = core::format_cell(&original, 4096);
        let latest = table.latest.as_ref().map(|rows| {
            let old = &tab.grid.read(cx).delegate().buffer.rows()[row];
            rows.iter()
                .find(|r| {
                    table
                        .schema
                        .primary_key
                        .iter()
                        .all(|i| r.get(*i) == old.get(*i))
                })
                .and_then(|r| r.get(col))
                .map(|v| core::format_cell(v, 4096))
                .unwrap_or_else(|| "Row not returned (deleted or no longer visible)".into())
        });
        let nullable = table.schema.columns[col].column.nullable == Some(true);
        let title = format!(
            "Edit {} · row {}",
            table.schema.columns[col].column.name,
            row + 1
        );
        let oracle = table.schema.dialect == jdbc::SqlDialect::Oracle;
        let input = cx.new(|cx| {
            gpui_kit::component::input::TextareaState::new(window, cx)
                .submit_on_enter(true)
                .default_value(if matches!(pending, jdbc::Value::Null) {
                    String::new()
                } else {
                    core::value_text(&pending)
                })
        });
        self.cell_editor = Some(CellEditor {
            tab_id: tab.id,
            row,
            col,
            input: input.clone(),
            error: None,
            initial_null: matches!(pending, jdbc::Value::Null),
        });
        let focus_input = input.clone();
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let accept = weak.clone();
            let close = weak.clone();
            let null = weak.clone();
            let save = weak.clone();
            let revert = weak.clone();
            let empty = weak.clone();
            let error = weak.upgrade().and_then(|view| {
                view.read(cx).cell_editor.as_ref().and_then(|edit| edit.error.clone())
            });
            let cancel_button = Button::new("cell-cancel").label("Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx));
            let revert_button = Button::new("cell-revert").label("Revert cell")
                .on_click(move |_, window, cx| {
                    let _ = revert.update(cx, |view, cx| {
                        view.revert_cell_draft(cx);
                        window.close_dialog(cx);
                    });
                });
            let empty_button = Button::new("cell-empty").label("Set empty text")
                .on_click(move |_, window, cx| {
                    let _ = empty.update(cx, |view, cx| {
                        if let Some(edit) = view.cell_editor.as_mut() {
                            edit.initial_null = false;
                            edit.input.update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        if view.store_cell_input(false, window, cx) { window.close_dialog(cx); }
                    });
                });
            let null_button = Button::new("cell-null").label("Set NULL").disabled(!nullable)
                .on_click(move |_, window, cx| {
                    let _ = null.update(cx, |view, cx| {
                        if view.store_cell_input(true, window, cx) { window.close_dialog(cx); }
                    });
                });
            let save_button = Button::new("cell-store").primary().label("Keep draft")
                .on_click(move |_, window, cx| {
                    let _ = save.update(cx, |view, cx| {
                        if view.store_cell_input(false, window, cx) { window.close_dialog(cx); }
                    });
                });
            let instructions = "Enter stores a local draft; Shift+Enter inserts a newline. Apply sends it. Esc cancels this input. Unchanged NULL stays NULL. Use Set empty text to explicitly replace NULL with an empty string.";
            let body = div().v_flex().gap_2()
                .child(div().text_sm().child(format!("Original: {original_text}")))
                .when_some(latest.clone(), |el, value| el.child(div().text_sm().child(format!("Latest session view: {value}"))))
                .child(Textarea::new(&input))
                .when_some(error, |el, error| el.child(div().text_sm().text_color(cx.theme().danger).child(error)))
                .child(div().text_xs().child(instructions))
                .when(oracle, |el| el.child(div().text_xs().child("Oracle stores empty character values as NULL; Apply rereads the server value.")));
            let footer = div().flex().gap_2().justify_end()
                .child(cancel_button).child(revert_button).child(empty_button)
                .child(null_button).child(save_button);
            dialog.title(title.clone()).child(body).footer(footer)
                .on_ok(move |_, window, cx| accept.update(cx, |view, cx| view.store_cell_input(false, window, cx)).unwrap_or(false))
                .on_close(move |_, _, cx| { let _ = close.update(cx, |view, _| view.cell_editor = None); })
        });
        focus_input.focus_handle(cx).focus(window, cx);
    }
    fn store_cell_input(
        &mut self,
        null: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.cell_editor.as_ref() else {
            return false;
        };
        let null = null || (edit.initial_null && edit.input.read(cx).value().is_empty());
        let (id, row, col, text) = (
            edit.tab_id,
            edit.row,
            edit.col,
            edit.input.read(cx).value().to_string(),
        );
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        if !Self::table_can_edit(tab) {
            return false;
        }
        let table = tab.table_data.as_mut().unwrap();
        let result = table.schema.parse_cell(col, &text, null).and_then(|value| {
            table.drafts.stage(
                &table.schema,
                tab.grid.read(cx).delegate().buffer.rows(),
                row,
                col,
                value,
            )
        });
        match result {
            Ok(()) => {
                let values = table.drafts.values().clone();
                tab.grid.update(cx, |g, cx| {
                    g.delegate_mut().draft_values = values;
                    g.refresh(cx);
                });
                tab.status = format!(
                    "{} unsent cell draft(s) · memory only · Apply does not commit",
                    table.drafts.len()
                );
                self.cell_editor = None;
                cx.notify();
                true
            }
            Err(error) => {
                tab.status = error.to_string();
                tab.error = true;
                if let Some(edit) = self.cell_editor.as_mut() {
                    edit.error = Some(error.to_string());
                }
                cx.notify();
                false
            }
        }
    }
    fn revert_cell_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.cell_editor.take()
            && let Some(tab) = self.tab_mut(edit.tab_id)
            && !tab.busy
            && let Some(table) = tab.table_data.as_mut()
        {
            table.drafts.revert(edit.row, edit.col);
            let values = table.drafts.values().clone();
            tab.grid.update(cx, |g, cx| {
                g.delegate_mut().draft_values = values;
                g.refresh(cx);
            });
            cx.notify();
        }
    }
    fn discard_table_drafts(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut()
            && let Some(table) = tab.table_data.as_mut()
        {
            table.drafts.clear();
            table.latest = None;
            tab.grid.update(cx, |g, cx| {
                g.delegate_mut().draft_values.clear();
                g.refresh(cx);
            });
            tab.status = "Unsent cell drafts discarded; server transaction unchanged".into();
            cx.notify();
        }
    }
    fn refresh_table_data(&mut self, cx: &mut Context<Self>) {
        let Some(identity) = self
            .active_tab()
            .and_then(|t| t.table_data.as_ref())
            .map(|t| t.schema.identity.clone())
        else {
            return;
        };
        self.submit_active(
            core::Command::LoadTable {
                identity,
                options: self.execute_options(),
            },
            "Refreshing table values…",
            cx,
        );
    }
    fn apply_table_drafts(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if !Self::table_can_edit(tab) {
            self.message(
                "Apply requires a ready Manual session and a fresh, editable table",
                true,
                cx,
            );
            return;
        }
        let table = tab.table_data.as_ref().unwrap();
        if table.drafts.is_empty() {
            return;
        }
        let updates = table
            .drafts
            .updates(&table.schema, tab.grid.read(cx).delegate().buffer.rows())
            .and_then(|updates| {
                table
                    .drafts
                    .reread(&table.schema, tab.grid.read(cx).delegate().buffer.rows())
                    .map(|refresh| (updates, refresh))
            });
        match updates {
            Ok((updates, refresh)) => {
                self.submit_active(
                    core::Command::ApplyTable {
                        updates,
                        refresh,
                        options: self.execute_options(),
                    },
                    "Applying cell drafts inside a savepoint; not committing…",
                    cx,
                );
            }
            Err(error) => self.message(error.to_string(), true, cx),
        }
    }
    fn accept_table_loaded(
        tab: &mut QueryTab,
        schema: core::TableSchema,
        result: jdbc::QueryResult,
        limits: (usize, usize),
        cx: &mut Context<Self>,
    ) {
        tab.metadata_result_id = None;
        tab.metadata_target = None;
        let mut schema = schema;
        if !matches!(&result, jdbc::QueryResult::Rows { columns, .. } if columns.len()==schema.columns.len() && columns.iter().zip(&schema.columns).all(|(a,b)|a.name==b.column.name))
        {
            schema.readonly_reason =
                Some("Result columns do not match the verified table metadata".into());
        }
        Self::accept_result(tab, result, limits, cx);
        let reason = schema.readonly_reason.clone();
        tab.table_data = Some(TableView {
            schema,
            drafts: Default::default(),
            latest: None,
            stale: false,
            applied: false,
            touched_only: false,
        });
        if let Some(reason) = reason {
            tab.status = reason;
        } else {
            tab.status =
                "Verified table · F2 or double-click to edit · Apply is separate from Commit"
                    .into();
        }
    }
    fn accept_table_applied(
        tab: &mut QueryTab,
        outcome: jdbc::ApplyOutcome,
        refreshed: core::CoreResult<jdbc::QueryResult>,
        limits: (usize, usize),
        cx: &mut Context<Self>,
    ) {
        tab.result_id = None;
        match outcome {
            jdbc::ApplyOutcome::Applied { rows } => {
                if let Some(table) = tab.table_data.as_mut() {
                    table.drafts.clear();
                    table.latest = None;
                    table.applied = true;
                    table.touched_only = true;
                }
                tab.grid.update(cx, |g, cx| {
                    g.delegate_mut().draft_values.clear();
                    g.refresh(cx);
                });
                match refreshed {
                    Ok(result) => {
                        let missing = matches!(&result,jdbc::QueryResult::Rows{page,..} if !page.has_more && page.rows.len()!=rows as usize);
                        Self::accept_result(tab, result, limits, cx);
                        if missing {
                            if let Some(t) = tab.table_data.as_mut() {
                                t.stale = true;
                            }
                            tab.status="Applied, but some keys were not returned (a trigger may have changed them). Do not reapply. Refresh the full table before further editing; transaction is not committed.".into();
                            tab.error = true;
                        } else {
                            tab.status = format!(
                                "Applied {rows} row(s), showing reread edited rows only · NOT COMMITTED · Commit/Rollback affects all SQL in this session"
                            );
                        }
                    }
                    Err(error) => {
                        if let Some(t) = tab.table_data.as_mut() {
                            t.stale = true;
                        }
                        tab.status = format!(
                            "Changes applied but refresh failed: {error}. Do not reapply; inspect transaction status."
                        );
                        tab.error = true;
                    }
                }
            }
            jdbc::ApplyOutcome::Conflict { index, affected } => {
                if let Some(table) = tab.table_data.as_mut() {
                    table.latest = match refreshed {
                        Ok(jdbc::QueryResult::Rows {
                            result_id, page, ..
                        }) => {
                            if page.has_more {
                                tab.result_id = Some(result_id);
                            }
                            Some(page.rows)
                        }
                        _ => None,
                    };
                }
                Self::close_cursor(tab);
                tab.status = format!(
                    "Conflict at edited row {} (affected {affected:?}). This Apply was rolled back; earlier SQL is preserved. Drafts remain: compare Original / Latest in Edit cell, or Discard and Refresh.",
                    index + 1
                );
                tab.error = true;
            }
        }
    }
    fn confirm_cell_discard_before_close(
        &mut self,
        id: u64,
        close_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.table_data.as_ref())
            .is_some_and(|t| !t.drafts.is_empty())
        {
            return false;
        }
        let continue_quit = self.quitting;
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let stay = Button::new("keep-cell-drafts")
                .primary()
                .label("Stay")
                .on_click(|_, window, cx| window.close_dialog(cx));
            let discard = Button::new("discard-cell-drafts-close")
                .danger()
                .label("Discard drafts and continue")
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let _ = weak.update(cx, |view, cx| {
                        view.quitting = continue_quit;
                        if let Some(tab) = view.tab_mut(id) {
                            if let Some(table) = tab.table_data.as_mut() {
                                table.drafts.clear();
                            }
                            tab.grid.update(cx, |grid, cx| {
                                grid.delegate_mut().draft_values.clear();
                                grid.refresh(cx);
                            });
                        }
                        if close_tab {
                            view.request_close_tab(id, window, cx);
                        } else {
                            view.disconnect_tab(id, false, window, cx);
                        }
                    });
                });
            dialog.title("Unsent table edits")
                .child("These cell drafts exist only in memory and have not been sent to the database. Discarding them does not commit or roll back this session's SQL.")
                .footer(div().flex().gap_2().justify_end().child(stay).child(discard))
        });
        self.quitting = false;
        true
    }
    fn render_table_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let Some(table) = &tab.table_data else {
            return div().into_any_element();
        };
        let count = table.drafts.len();
        let can_edit = Self::table_can_edit(tab);
        let busy = tab.busy;
        let caption = table.schema.readonly_reason.clone().unwrap_or_else(|| {
            format!(
                "{} · {count} unsent cells{}{}",
                table.schema.identity.table,
                if table.applied {
                    " · applied, not committed"
                } else {
                    ""
                },
                if table.stale {
                    " · refresh required"
                } else if table.touched_only {
                    " · edited rows only; Refresh for full table"
                } else {
                    ""
                }
            )
        });
        let edit = Button::new("table-edit-cell")
            .small()
            .label("Edit cell · F2")
            .disabled(!can_edit)
            .on_click(cx.listener(|view, _, window, cx| view.edit_selected_cell(window, cx)));
        let apply = Button::new("table-apply")
            .small()
            .primary()
            .label(format!("Apply ({count})"))
            .disabled(!can_edit || count == 0)
            .on_click(cx.listener(|view, _, _, cx| view.apply_table_drafts(cx)));
        let discard = Button::new("table-discard")
            .small()
            .label("Discard drafts")
            .disabled(busy || count == 0)
            .on_click(cx.listener(|view, _, _, cx| view.discard_table_drafts(cx)));
        let refresh = Button::new("table-refresh")
            .small()
            .label("Refresh table")
            .disabled(busy || count > 0)
            .on_click(cx.listener(|view, _, _, cx| view.refresh_table_data(cx)));
        div().px_3().py_2().flex().flex_wrap().gap_2().items_center()
            .child(div().text_sm().child(caption))
            .child(edit).child(apply).child(discard).child(refresh)
            .child(div().text_xs().child("Commit / Rollback includes other SQL in this session; unsent drafts are never implicitly applied."))
            .into_any_element()
    }
}
