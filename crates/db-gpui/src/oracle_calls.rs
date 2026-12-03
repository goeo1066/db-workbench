// Oracle's cursor values belong to the routine invocation and its worksheet.
// Keep the ordinary SQL document and grid intact while viewing OUT parameters.
use gpui_kit::component::{IndexPath, select::SelectState};

const CURSOR_SQL_TYPE: i32 = 2012;
const ROUTINE_TYPES: &[&str] = &[
    "OUT SYS_REFCURSOR",
    "OUT VARCHAR",
    "OUT NUMBER",
    "OUT INTEGER",
    "IN VARCHAR",
    "IN NUMBER",
    "IN INTEGER",
    "IN NULL VARCHAR",
    "IN NULL NUMBER",
];
type RoutineType = Entity<SelectState<Vec<&'static str>>>;

struct RoutineArgument {
    kind: RoutineType,
    input: Entity<InputState>,
}

impl RoutineArgument {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            kind: cx.new(|cx| {
                SelectState::new(
                    ROUTINE_TYPES.to_vec(),
                    Some(IndexPath::default()),
                    window,
                    cx,
                )
            }),
            input: cx.new(|cx| InputState::new(window, cx).placeholder("IN value")),
        }
    }
}

pub(super) struct RoutineForm {
    name: Entity<InputState>,
    has_return: bool,
    args: Vec<RoutineArgument>,
    page_rows: u32,
}

fn routine_name(input: &str) -> core::CoreResult<Vec<String>> {
    let invalid = || {
        core::CoreError::Validation("Enter one to three Oracle identifiers, such as SCHEMA.PACKAGE.ROUTINE. Double-quote case-sensitive names.".into())
    };
    let mut chars = input.trim().chars().peekable();
    let mut names = vec![];
    loop {
        let mut part = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_some() => part.push('"'),
                    Some('"') => break,
                    Some(c) if !c.is_control() => part.push(c),
                    _ => return Err(invalid()),
                }
            }
        } else {
            while let Some(c) =
                chars.next_if(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '#'))
            {
                part.push(c.to_ascii_uppercase());
            }
            if !part.starts_with(|c: char| c.is_ascii_alphabetic()) {
                return Err(invalid());
            }
        }
        if part.is_empty() || part.len() > 128 || names.len() == 3 {
            return Err(invalid());
        }
        names.push(part);
        match chars.next() {
            None => return Ok(names),
            Some('.') => (),
            _ => return Err(invalid()),
        }
    }
}

fn call_argument(index: u32, kind: &str, text: &str) -> core::CoreResult<jdbc::CallParameter> {
    use jdbc::{
        ParameterMode::{In, Out},
        Value,
    };
    let (direction, sql_type, value, scale_or_length) = match kind {
        "OUT SYS_REFCURSOR" => (Out, CURSOR_SQL_TYPE, None, 0),
        "OUT VARCHAR" => (Out, 12, None, 0),
        "OUT NUMBER" => (Out, 2, None, 0),
        "OUT INTEGER" => (Out, 4, None, 0),
        "IN NULL VARCHAR" => (In, 12, Some(Value::Null), 0),
        "IN NULL NUMBER" => (In, 2, Some(Value::Null), 0),
        _ => {
            let ty = match kind {
                "IN VARCHAR" => "Text",
                "IN NUMBER" => "Decimal",
                "IN INTEGER" => "Integer",
                _ => {
                    return Err(core::CoreError::Validation(
                        "Unsupported routine parameter type".into(),
                    ));
                }
            };
            let parameter = crate::parameters::parse_parameter(index, ty, text)?;
            (
                In,
                parameter.sql_type,
                Some(parameter.value),
                parameter.scale_or_length,
            )
        }
    };
    Ok(jdbc::CallParameter {
        index,
        direction,
        sql_type,
        value,
        scale_or_length,
        type_name: None,
    })
}

impl RoutineForm {
    fn request(&self, cx: &App) -> core::CoreResult<(jdbc::CallRequest, String)> {
        let name = routine_name(self.name.read(cx).value().as_ref())?;
        let mut parameters = Vec::new();
        let mut signature = vec![];
        if self.has_return {
            parameters.push(call_argument(1, "OUT SYS_REFCURSOR", "")?);
        }
        for arg in &self.args {
            let ty = arg
                .kind
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(ROUTINE_TYPES[0]);
            parameters.push(call_argument(
                parameters.len() as u32 + 1,
                ty,
                arg.input.read(cx).value().as_ref(),
            )?);
            signature.push(ty);
        }
        let suffix = if self.has_return {
            " → SYS_REFCURSOR"
        } else {
            ""
        };
        let quoted = name
            .iter()
            .map(|part| format!("\"{}\"", part.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(".");
        let signature = format!("{quoted}({}){suffix}", signature.join(", "));
        Ok((
            jdbc::CallRequest {
                name,
                parameters,
                has_return: self.has_return,
            },
            signature,
        ))
    }
}

pub(super) struct RoutineResults {
    id: jdbc::CallId,
    outputs: Vec<RoutineOutput>,
    active: usize,
    page_rows: u32,
    pub(super) failed: bool,
    // A memory limit closes the JDBC cursor while retaining readable buffered rows.
    budget_close: Option<jdbc::ResultId>,
}
struct RoutineOutput {
    label: String,
    value: RoutineValue,
}
enum RoutineValue {
    Scalar(String),
    NullCursor,
    Cursor {
        id: jdbc::ResultId,
        grid: Entity<TableState<ResultGrid>>,
        started: bool,
        open: bool,
    },
}
impl RoutineResults {
    pub(super) fn remove_cursor(&mut self, id: jdbc::ResultId) {
        if self.budget_close.take() == Some(id) {
            if let Some(RoutineValue::Cursor { open, .. }) = self.cursor_mut(id) {
                *open = false;
            }
            return;
        }
        if let Some(ix) = self
            .outputs
            .iter()
            .position(|out| matches!(out.value, RoutineValue::Cursor { id: own, .. } if own == id))
        {
            self.outputs.remove(ix);
            self.active = self
                .active
                .saturating_sub(usize::from(ix < self.active))
                .min(self.outputs.len().saturating_sub(1));
        }
    }

    fn cursor_mut(&mut self, id: jdbc::ResultId) -> Option<&mut RoutineValue> {
        self.outputs
            .iter_mut()
            .map(|out| &mut out.value)
            .find(|value| matches!(value, RoutineValue::Cursor { id: own, .. } if *own == id))
    }
}

impl QueryTab {
    pub(super) fn routine_has_page(&self) -> bool {
        self.oracle_results.as_ref().is_some_and(|results| {
            !results.failed
                && matches!(
                    results.outputs.get(results.active).map(|out| &out.value),
                    Some(RoutineValue::Cursor { open: true, .. })
                )
        })
    }

    pub(super) fn visible_result_grid(&self) -> Option<&Entity<TableState<ResultGrid>>> {
        if let Some(results) = &self.oracle_results {
            return match results.outputs.get(results.active).map(|out| &out.value) {
                Some(RoutineValue::Cursor { grid, .. }) => Some(grid),
                _ => None,
            };
        }
        self.oracle_form.is_none().then_some(&self.grid)
    }
}

impl Workbench {
    pub(super) fn open_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page_rows = self.preferences.page_rows;
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.busy
            || tab.worker.is_none()
            || tab.worksheet_capabilities.callable_ref_cursors != jdbc::Support::Supported
        {
            return;
        }
        if tab.table_data.as_ref().is_some_and(|table| !table.drafts.is_empty()) {
            tab.status = "Apply or discard the pending cell edits before opening a routine.".into();
            tab.error = true;
            cx.notify();
            return;
        }
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("SCHEMA.PACKAGE.ROUTINE"));
        let focus = name.focus_handle(cx);
        focus.focus(window, cx);
        window.on_next_frame(move |window, cx| focus.focus(window, cx));
        tab.oracle_form = Some(RoutineForm {
            name,
            has_return: false,
            args: vec![RoutineArgument::new(window, cx)],
            page_rows,
        });
        cx.notify();
    }

    pub(super) fn confirm_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else { return };
        let Some(form) = &tab.oracle_form else { return };
        if tab.busy || tab.worker.is_none() {
            return;
        }
        let id = tab.id;
        let epoch = tab.worker.as_ref().map(ConnectionWorker::epoch);
        let (request, signature) = match form.request(cx) {
            Ok(data) => data,
            Err(e) => {
                self.message(e.to_string(), true, cx);
                return;
            }
        };
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            let request = request.clone();
            dialog.title("Run Oracle routine").child(signature.clone())
                .child("This routine may change data or commit internally. Fetching later pages will not call it again.")
                .show_cancel(true).ok_text("Run once").on_ok(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this.active_tab().is_some_and(|tab| tab.id == id && tab.oracle_form.is_some() && tab.worker.as_ref().map(ConnectionWorker::epoch) == epoch) {
                            let mut options = this.execute_options();
                            options.page_rows = this.active_tab().and_then(|tab| tab.oracle_form.as_ref()).map_or(options.page_rows, |form| form.page_rows);
                            if this.submit_active(core::Command::CallOracle { request: request.clone(), options }, "Calling Oracle routine…", cx)
                                && let Some(tab) = this.active_tab_mut() {
                                tab.result_id = None;
                                tab.metadata_result_id = None;
                                tab.metadata_target = None;
                            }
                        }
                    });
                    true
                })
        });
    }

    pub(super) fn accept_call(
        tab: &mut QueryTab,
        result: jdbc::CallResult,
        limits: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = tab.oracle_form.take();
        let has_return = form.as_ref().is_some_and(|form| form.has_return);
        let page_rows = form.as_ref().map_or(1, |form| form.page_rows);
        let count = result
            .outputs
            .iter()
            .filter(|out| matches!(out.value, jdbc::CallValue::Cursor { .. }))
            .count()
            .max(1);
        let outputs = result
            .outputs
            .into_iter()
            .map(|out| {
                let label = if has_return && out.index == 1 {
                    "Return".to_owned()
                } else {
                    format!("OUT {}", out.index - u32::from(has_return))
                };
                let value = match out.value {
                    jdbc::CallValue::Scalar(value) => RoutineValue::Scalar(format!(
                        "{} · {}",
                        match value {
                            jdbc::Value::Null => "NULL",
                            jdbc::Value::Text(_) => "Text",
                            jdbc::Value::Decimal(_) => "Decimal",
                            jdbc::Value::Int32(_) | jdbc::Value::Int64(_) => "Integer",
                            _ => "Value",
                        },
                        core::format_cell(&value, 16384)
                    )),
                    jdbc::CallValue::NullCursor => RoutineValue::NullCursor,
                    jdbc::CallValue::Cursor { result_id, columns } => {
                        let grid = cx.new(|cx| {
                            TableState::new(
                                ResultGrid::new(columns, limits.0, limits.1 / count),
                                window,
                                cx,
                            )
                            .cell_selectable(true)
                            .row_selectable(true)
                            .col_selectable(true)
                            .row_header(true)
                            .col_movable(false)
                        });
                        RoutineValue::Cursor {
                            id: result_id,
                            grid,
                            started: false,
                            open: true,
                        }
                    }
                };
                RoutineOutput { label, value }
            })
            .collect::<Vec<_>>();
        let active = outputs
            .iter()
            .position(|out| matches!(out.value, RoutineValue::Cursor { .. }))
            .unwrap_or(0);
        tab.oracle_results = Some(RoutineResults {
            id: result.call_id,
            outputs,
            active,
            page_rows,
            failed: false,
            budget_close: None,
        });
        tab.status = "Routine completed".into();
        Self::fetch_routine_page(tab, true);
    }

    pub(super) fn fetch_routine_page(tab: &mut QueryTab, initial_only: bool) {
        let Some(results) = &tab.oracle_results else {
            return;
        };
        let Some(RoutineValue::Cursor {
            id,
            open: true,
            started,
            ..
        }) = results.outputs.get(results.active).map(|out| &out.value)
        else {
            return;
        };
        if tab.busy || results.failed || (initial_only && *started) {
            return;
        }
        if let Some(worker) = &tab.worker {
            match worker.submit(core::Command::FetchCall {
                result_id: *id,
                page_rows: results.page_rows,
            }) {
                Ok(_) => {
                    tab.busy = true;
                    tab.started = Some(Instant::now());
                    tab.status = "Reading cursor…".into();
                }
                Err(e) => {
                    tab.status = e.to_string();
                    tab.error = true;
                }
            }
        }
    }

    pub(super) fn accept_call_page(
        tab: &mut QueryTab,
        id: jdbc::ResultId,
        page: jdbc::Page,
        cx: &mut Context<Self>,
    ) {
        let Some(results) = &mut tab.oracle_results else {
            return;
        };
        let Some(RoutineValue::Cursor {
            started,
            open,
            grid,
            ..
        }) = results.cursor_mut(id)
        else {
            return;
        };
        let more = page.has_more;
        *started = true;
        *open = more;
        let outcome = grid.update(cx, |table, cx| {
            let outcome = table.delegate_mut().buffer.append(page);
            table.refresh(cx);
            outcome
        });
        match outcome {
            Ok(outcome) if outcome.limited => {
                tab.status = "Cursor display limit reached".into();
                if more && let Some(worker) = &tab.worker {
                    match worker.submit(core::Command::CloseCallCursor(id)) {
                        Ok(_) => {
                            results.budget_close = Some(id);
                            tab.busy = true;
                        }
                        Err(e) => {
                            tab.error = true;
                            tab.status = e.to_string();
                            results.failed = true;
                        }
                    }
                }
            }
            Ok(_) => {
                tab.status = if more {
                    "More cursor rows available"
                } else {
                    "All cursor rows loaded"
                }
                .into();
            }
            Err(e) => {
                tab.status = e.to_string();
                tab.error = true;
                results.failed = true;
            }
        }
    }

    pub(super) fn exit_routine(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.busy {
            return;
        }
        if tab.worker.is_some()
            && let Some(results) = &tab.oracle_results
        {
            let id = results.id;
            self.submit_active(core::Command::CloseCall(id), "Closing routine results…", cx);
        } else {
            tab.oracle_form = None;
            tab.oracle_results = None;
            cx.notify();
        }
    }
}

impl Workbench {
    pub(super) fn render_routine(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.active_tab().expect("routine panel has a worksheet");
        let busy = tab.busy;
        let title = if tab.oracle_results.is_some() {
            "Oracle routine results"
        } else {
            "Call Oracle routine"
        };
        let mut pane = div().v_flex().size_full().gap_2().p_4().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_lg().font_semibold().child(title))
                .child(div().flex_1())
                .when(busy, |el| {
                    el.child(
                        Button::new("cancel-routine")
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                })
                .when(busy && tab.cancelling, |el| {
                    el.child(
                        Button::new("terminate-routine")
                            .small()
                            .danger()
                            .label("Terminate session")
                            .on_click(cx.listener(|this, _, _, cx| this.force_close(cx))),
                    )
                })
                .child(
                    Button::new("exit-routine")
                        .small()
                        .label(if tab.oracle_results.is_some() {
                            "Close results"
                        } else {
                            "Back to SQL"
                        })
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.exit_routine(cx))),
                ),
        );
        if let Some(form) = &tab.oracle_form {
            let function = form.has_return;
            pane = pane.child(div().flex().items_center().gap_2()
                .child(Button::new("routine-kind").small().label(if function { "Function → SYS_REFCURSOR" } else { "Procedure" })
                    .tooltip("Switch between procedure and a function returning SYS_REFCURSOR")
                    .disabled(busy).on_click(cx.listener(|this, _, _, cx| { if let Some(form) = this.active_tab_mut().and_then(|tab| tab.oracle_form.as_mut()) { form.has_return = !form.has_return; } cx.notify(); })))
                .child(Input::new(&form.name).disabled(busy).flex_1()))
                .child(div().id("oracle-argument-list").flex_1().min_h_0().overflow_y_scroll().v_flex().gap_2()
                    .children(form.args.iter().enumerate().map(|(ix, arg)| {
                        div().flex().items_center().gap_2().child(format!("#{}", ix + 1))
                            .child(Select::new(&arg.kind).small().w(px(180.)).disabled(busy).accessibility_label("Argument direction and type"))
                            .child(Input::new(&arg.input).small().flex_1().disabled(busy))
                            .child(Button::new(("remove-call-arg", ix)).small().ghost().label("Remove").disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(form) = this.active_tab_mut().and_then(|tab| tab.oracle_form.as_mut()) && ix < form.args.len() { form.args.remove(ix); }
                                    cx.notify();
                                })))
                    })))
                .child(div().flex().gap_2()
                    .child(Button::new("add-call-arg").small().label("Add argument").disabled(busy || form.args.len() >= 31)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(form) = this.active_tab_mut().and_then(|tab| tab.oracle_form.as_mut()) { form.args.push(RoutineArgument::new(window, cx)); }
                            cx.notify();
                        })))
                    .child(Button::new("run-call").small().primary().label("Review call…").disabled(busy || tab.worker.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.confirm_routine(window, cx)))));
        } else if let Some(results) = &tab.oracle_results {
            pane = pane.child(
                div()
                    .id("oracle-outputs")
                    .flex()
                    .gap_2()
                    .overflow_x_scroll()
                    .children(results.outputs.iter().enumerate().map(|(ix, out)| {
                        Button::new(("call-output", ix))
                            .small()
                            .label(out.label.clone())
                            .selected(ix == results.active)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tab) = this.active_tab_mut()
                                    && let Some(results) = &mut tab.oracle_results
                                {
                                    results.active = ix;
                                    Self::fetch_routine_page(tab, true);
                                }
                                cx.notify();
                            }))
                    })),
            );
            match results.outputs.get(results.active).map(|out| &out.value) {
                None => pane = pane.child("No output parameters"),
                Some(RoutineValue::NullCursor) => {
                    pane = pane.child("NULL · no cursor was returned")
                }
                Some(RoutineValue::Scalar(text)) => {
                    pane = pane.child(div().text_sm().child(text.clone()))
                }
                Some(RoutineValue::Cursor {
                    id,
                    grid,
                    started,
                    open,
                }) => {
                    let id = *id;
                    let has_handle = *open && tab.worker.is_some();
                    let data = &grid.read(cx).delegate().buffer;
                    let label = if !*started {
                        "Reading metadata complete".into()
                    } else {
                        format!(
                            "{} rows loaded{}",
                            data.rows().len(),
                            if data.limited() {
                                " · limit reached"
                            } else {
                                ""
                            }
                        )
                    };
                    let selected_grid = grid.clone();
                    pane = pane
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .key_context("ResultGrid")
                                .on_action(cx.listener(
                                    move |this, _: &CopyGridSelection, _, cx| {
                                        let table = selected_grid.read(cx);
                                        let result = match table.selection() {
                                            TableSelection::Cell(row, column) => {
                                                table.delegate().cell_text_to_copy(row, column)
                                            }
                                            selection => table
                                                .delegate()
                                                .selected_values(selection)
                                                .map(|rows| core::copy_tsv(&rows)),
                                        };
                                        match result {
                                            Ok(value) => cx.write_to_clipboard(
                                                ClipboardItem::new_string(value),
                                            ),
                                            Err(e) => this.message(e, true, cx),
                                        }
                                    },
                                ))
                                .child(DataTable::new(grid)),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .items_center()
                                .child(label)
                                .child(div().flex_1())
                                .child(
                                    Button::new("fetch-call-page")
                                        .small()
                                        .label("Next page")
                                        .disabled(busy || results.failed || !has_handle)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(tab) = this.active_tab_mut() {
                                                Self::fetch_routine_page(tab, false);
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("close-call-cursor")
                                        .small()
                                        .label("Close cursor")
                                        .disabled(busy || results.failed)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if has_handle {
                                                this.submit_active(
                                                    core::Command::CloseCallCursor(id),
                                                    "Closing cursor…",
                                                    cx,
                                                );
                                            } else if let Some(results) = this
                                                .active_tab_mut()
                                                .and_then(|tab| tab.oracle_results.as_mut())
                                            {
                                                results.remove_cursor(id);
                                                cx.notify();
                                            }
                                        })),
                                ),
                        );
                }
            }
        }
        pane.child(
            div()
                .border_t_1()
                .border_color(cx.theme().border)
                .py_2()
                .text_sm()
                .text_color(if tab.error {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(tab.status.clone()),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod routine_form_tests {
    use super::{call_argument, jdbc, routine_name};
    #[test]
    fn routine_signature_preserves_quoted_parts_and_ordinals() {
        assert_eq!(
            routine_name(r#"  app."My.Package"."say""hello" "#).unwrap(),
            ["APP", "My.Package", "say\"hello"]
        );
        for name in [
            "a..b",
            "a.",
            ".b",
            "pkg.do_it()",
            "pkg.do;call",
            "a.b.c.d",
            "\"\"",
            "9BAD",
        ] {
            assert!(routine_name(name).is_err(), "{name}");
        }
        let arg = call_argument(2, "IN NUMBER", "9007199254740993.0001").unwrap();
        assert_eq!(
            arg.value,
            Some(jdbc::Value::Decimal("9007199254740993.0001".into()))
        );
        assert_eq!(arg.index, 2);
        assert_eq!(
            call_argument(2, "IN NULL VARCHAR", "").unwrap().value,
            Some(jdbc::Value::Null)
        );
        assert_eq!(
            call_argument(1, "OUT SYS_REFCURSOR", "unused")
                .unwrap()
                .value,
            None
        );
    }
}
