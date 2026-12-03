use db_core::{
    ResultBuffer, format_cell,
    jdbc::{Column as DbColumn, Value},
    value_text,
};
use gpui_kit::{
    component::{
        ActiveTheme,
        table::{Column, TableDelegate, TableSelection, TableState},
    },
    *,
};

/// Owns the only UI copy of bounded, typed query data. Rendering never clones a page.
pub struct ResultGrid {
    pub buffer: ResultBuffer,
}

const COPY_LIMIT: usize = 1024 * 1024;
const COPY_LIMIT_MESSAGE: &str = "Selection exceeds the 1 MiB clipboard limit. Select fewer cells.";

fn clipboard_size(value: &Value) -> usize {
    match value {
        Value::Text(s)
        | Value::Decimal(s)
        | Value::Date(s)
        | Value::Time(s)
        | Value::Timestamp(s)
        | Value::TimestampTz(s) => s.len(),
        Value::Bytes(b) => b.len().saturating_mul(2).saturating_add(2),
        _ => 32,
    }
}

impl ResultGrid {
    pub fn new(columns: Vec<DbColumn>, max_rows: usize, max_bytes: usize) -> Self {
        Self {
            buffer: ResultBuffer::new(columns, max_rows, max_bytes),
        }
    }
    pub fn cell_text_to_copy(&self, row: usize, column: usize) -> Result<String, &'static str> {
        let value = self
            .buffer
            .rows()
            .get(row)
            .and_then(|r| r.get(column))
            .ok_or("Selection is no longer available.")?;
        if clipboard_size(value) > COPY_LIMIT {
            return Err(COPY_LIMIT_MESSAGE);
        }
        Ok(value_text(value))
    }

    pub fn selected_values(
        &self,
        selection: TableSelection,
    ) -> Result<Vec<Vec<Value>>, &'static str> {
        let rows = self.buffer.rows();
        let mut selected = Vec::new();
        let mut bytes = 0usize;
        let mut push = |values: &[Value]| -> Result<(), &'static str> {
            for value in values {
                bytes = bytes.saturating_add(clipboard_size(value));
            }
            if bytes > COPY_LIMIT {
                return Err(COPY_LIMIT_MESSAGE);
            }
            selected.push(values.to_vec());
            Ok(())
        };
        match selection {
            TableSelection::None => return Err("Select a result cell, row or column to copy."),
            TableSelection::Row(row) => {
                push(rows.get(row).ok_or("Selection is no longer available.")?)?
            }
            TableSelection::Column(col) => {
                for row in rows {
                    push(std::slice::from_ref(
                        row.get(col).ok_or("Selection is no longer available.")?,
                    ))?;
                }
            }
            TableSelection::Cell(row, col) => push(std::slice::from_ref(
                rows.get(row)
                    .and_then(|row| row.get(col))
                    .ok_or("Selection is no longer available.")?,
            ))?,
        }
        Ok(selected)
    }
}
impl TableDelegate for ResultGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.buffer.columns().len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.buffer.rows().len()
    }
    fn column(&self, index: usize, _: &App) -> Column {
        let Some(column) = self.buffer.columns().get(index) else {
            return Column::new("missing", "Unavailable");
        };
        let label = format!("{} · {}", column.label, column.type_name);
        let column = Column::new(format!("result-column-{index}"), label).width(180.);
        if matches!(
            self.buffer.columns()[index].jdbc_type,
            -6 | 5 | 4 | -5 | 2 | 3 | 6 | 7 | 8
        ) {
            column.text_right()
        } else {
            column
        }
    }
    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .truncate()
            .text_color(cx.theme().foreground)
            .child(self.column(column, cx).name)
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let value = self.buffer.rows().get(row).and_then(|row| row.get(col));
        let text = value
            .map(|value| format_cell(value, 4096))
            .unwrap_or_default();
        let color = if matches!(value, Some(Value::Null)) {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        };
        div().truncate().text_color(color).child(text)
    }
    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        self.buffer
            .rows()
            .get(row)
            .and_then(|row| row.get(col))
            .map(|value| format_cell(value, 4096).into())
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child("No rows in this result")
    }
}

#[cfg(test)]
mod tests {
    use super::{DbColumn, ResultGrid, TableSelection, Value};
    use db_core::jdbc::Page;
    fn grid(rows: Vec<Vec<Value>>) -> ResultGrid {
        let column = DbColumn {
            ordinal: 1,
            name: "value".into(),
            label: "value".into(),
            jdbc_type: 12,
            type_name: "text".into(),
            nullable: Some(true),
            precision: 0,
            scale: 0,
        };
        let mut grid = ResultGrid::new(vec![column], 10, 4 * 1024 * 1024);
        grid.buffer
            .append(Page {
                rows,
                has_more: false,
                limit_reached: false,
                rows_read: 0,
            })
            .unwrap();
        grid
    }
    #[test]
    fn single_cell_copy_preserves_delimiters_and_checks_the_selection_and_size() {
        let text = "한글\t\"quoted\"\nnext";
        let grid = grid(vec![
            vec![Value::Text(text.into())],
            vec![Value::Text(String::new())],
            vec![Value::Null],
            vec![Value::Text("x".repeat(super::COPY_LIMIT + 1))],
        ]);
        assert_eq!(grid.cell_text_to_copy(0, 0).unwrap(), text);
        assert_eq!(grid.cell_text_to_copy(1, 0).unwrap(), "");
        assert_eq!(grid.cell_text_to_copy(2, 0).unwrap(), "\\N");
        assert!(grid.cell_text_to_copy(3, 0).is_err());
        assert!(grid.cell_text_to_copy(4, 0).is_err());
        assert!(grid.cell_text_to_copy(0, 1).is_err());
    }
    #[test]
    fn clipboard_preserves_exact_values_and_rejects_stale_selection() {
        let grid = grid(vec![
            vec![Value::Int64(9007199254740993)],
            vec![Value::Null],
        ]);
        assert_eq!(
            db_core::copy_tsv(&grid.selected_values(TableSelection::Column(0)).unwrap()),
            "9007199254740993\n\\N"
        );
        assert!(grid.selected_values(TableSelection::Cell(99, 0)).is_err());
        assert!(grid.selected_values(TableSelection::None).is_err());
    }
    #[test]
    fn clipboard_budget_blocks_combined_selection_without_losing_source() {
        let grid = grid(vec![
            vec![Value::Text("a".repeat(600_000))],
            vec![Value::Text("b".repeat(600_000))],
        ]);
        assert!(grid.selected_values(TableSelection::Column(0)).is_err());
        assert!(grid.selected_values(TableSelection::Cell(0, 0)).is_ok());
        assert_eq!(grid.buffer.rows().len(), 2);
    }
}
