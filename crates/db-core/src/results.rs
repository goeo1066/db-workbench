use crate::{
    CoreError, CoreResult,
    jdbc::{Column, Page, Value},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppendOutcome {
    pub accepted_rows: usize,
    pub limited: bool,
}
#[derive(Clone, Debug)]
pub struct ResultBuffer {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    max_rows: usize,
    max_bytes: usize,
    bytes: usize,
    has_more: bool,
    limited: bool,
}
impl ResultBuffer {
    pub fn new(columns: Vec<Column>, max_rows: usize, max_bytes: usize) -> Self {
        Self {
            columns,
            rows: vec![],
            max_rows,
            max_bytes,
            bytes: 0,
            has_more: false,
            limited: false,
        }
    }
    pub fn columns(&self) -> &[Column] {
        &self.columns
    }
    pub fn rows(&self) -> &[Vec<Value>] {
        &self.rows
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn has_more(&self) -> bool {
        self.has_more
    }
    pub fn limited(&self) -> bool {
        self.limited
    }
    pub fn clear(&mut self) {
        self.rows.clear();
        self.bytes = 0;
        self.has_more = false;
        self.limited = false;
    }
    pub fn append(&mut self, page: Page) -> CoreResult<AppendOutcome> {
        if self.limited {
            return Err(CoreError::Validation(
                "Result limit has already been reached".into(),
            ));
        }
        if page.rows.iter().any(|row| row.len() != self.columns.len()) {
            return Err(CoreError::Validation(
                "Result row width differs from metadata".into(),
            ));
        }
        let mut accepted = 0;
        for row in page.rows {
            let bytes =
                row.iter().map(value_size).sum::<usize>() + std::mem::size_of::<Vec<Value>>();
            if self.rows.len() >= self.max_rows || bytes > self.max_bytes.saturating_sub(self.bytes)
            {
                self.limited = true;
                break;
            }
            self.bytes += bytes;
            self.rows.push(row);
            accepted += 1;
        }
        self.limited |= page.limit_reached || (self.rows.len() >= self.max_rows && page.has_more);
        self.has_more = page.has_more && !self.limited;
        Ok(AppendOutcome {
            accepted_rows: accepted,
            limited: self.limited,
        })
    }
}
fn value_size(value: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match value {
            Value::Text(s)
            | Value::Decimal(s)
            | Value::Date(s)
            | Value::Time(s)
            | Value::Timestamp(s)
            | Value::TimestampTz(s) => s.len(),
            Value::Bytes(b) => b.len(),
            _ => 0,
        }
}
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Null => "\\N".into(),
        Value::Boolean(v) => v.to_string(),
        Value::Int32(v) => v.to_string(),
        Value::Int64(v) => v.to_string(),
        Value::Float64(v) => v.to_string(),
        Value::Decimal(v)
        | Value::Text(v)
        | Value::Date(v)
        | Value::Time(v)
        | Value::Timestamp(v)
        | Value::TimestampTz(v) => v.clone(),
        Value::Bytes(v) => {
            let mut s = String::from("\\x");
            for b in v {
                use std::fmt::Write;
                let _ = write!(s, "{b:02x}");
            }
            s
        }
    }
}
pub fn format_cell(value: &Value, max_bytes: usize) -> String {
    if matches!(value, Value::Null) {
        return "NULL".into();
    }
    if matches!(value,Value::Text(s) if s.is_empty()) {
        return "''".into();
    }
    if let Value::Bytes(bytes) = value {
        let count = bytes.len().min(max_bytes.saturating_sub(24) / 2);
        let mut result = format!("{} bytes · 0x", bytes.len());
        for byte in &bytes[..count] {
            use std::fmt::Write;
            let _ = write!(result, "{byte:02x}");
        }
        if count < bytes.len() {
            result.push('…');
        }
        return result;
    }
    match value {
        Value::Text(text)
        | Value::Decimal(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Timestamp(text)
        | Value::TimestampTz(text) => truncate_utf8(text, max_bytes),
        _ => truncate_utf8(&value_text(value), max_bytes),
    }
}
pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.into();
    }
    let mut end = max_bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
pub fn copy_tsv(rows: &[Vec<Value>]) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|value| {
                    if matches!(value, Value::Null) {
                        return "\\N".into();
                    }
                    let text = value_text(value);
                    if text.is_empty() || text == "\\N" || text.contains(['\t', '\n', '\r', '"']) {
                        format!("\"{}\"", text.replace('"', "\"\""))
                    } else {
                        text
                    }
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
}
