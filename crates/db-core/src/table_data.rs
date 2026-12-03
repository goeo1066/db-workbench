//! Conservative table provenance, typed local drafts and optimistic UPDATE plans.
use crate::{
    CoreError, CoreResult,
    jdbc::{Column, Parameter, SqlDialect, Value},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableIdentity {
    pub catalog: Option<String>,
    pub schema: String,
    pub table: String,
}
#[derive(Clone, Debug)]
pub struct TableColumn {
    pub column: Column,
    pub generated: bool,
}
#[derive(Clone, Debug)]
pub struct TableSchema {
    pub identity: TableIdentity,
    pub dialect: SqlDialect,
    pub columns: Vec<TableColumn>,
    pub primary_key: Vec<usize>,
    pub readonly_reason: Option<String>,
}
#[derive(Clone, Debug)]
pub struct TableUpdate {
    pub sql: String,
    pub parameters: Vec<Parameter>,
}
#[derive(Clone, Debug, Default)]
pub struct CellDrafts {
    changes: BTreeMap<(usize, usize), Value>,
}
fn invalid(message: &str) -> CoreError {
    CoreError::Validation(message.into())
}
fn quote(name: &str) -> CoreResult<String> {
    if name.is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
        return Err(invalid("Invalid metadata identifier"));
    }
    Ok(format!("\"{}\"", name.replace('"', "\"\"")))
}
impl TableSchema {
    pub fn qualified_name(&self) -> CoreResult<String> {
        let name = quote(&self.identity.table)?;
        Ok(if self.identity.schema.is_empty() {
            name
        } else {
            format!("{}.{}", quote(&self.identity.schema)?, name)
        })
    }
    pub fn select_sql(&self) -> CoreResult<String> {
        let cols = self
            .columns
            .iter()
            .map(|c| quote(&c.column.name))
            .collect::<CoreResult<Vec<_>>>()?
            .join(", ");
        if cols.is_empty() {
            return Err(invalid("Table metadata has no columns"));
        }
        let order = self
            .primary_key
            .iter()
            .map(|i| quote(&self.columns[*i].column.name))
            .collect::<CoreResult<Vec<_>>>()?
            .join(", ");
        Ok(format!(
            "SELECT {cols} FROM {}{}",
            self.qualified_name()?,
            if order.is_empty() {
                String::new()
            } else {
                format!(" ORDER BY {order}")
            }
        ))
    }
    pub fn type_reason(&self, index: usize) -> Option<&'static str> {
        let c = &self.columns.get(index)?.column;
        match c.jdbc_type {
            -6 | 5 | 4 | -5 => None,
            2 | 3
                if matches!(self.dialect, SqlDialect::PostgreSql | SqlDialect::Oracle)
                    && c.scale >= 0 =>
            {
                None
            }
            12 | -9 if self.dialect == SqlDialect::PostgreSql => None,
            12 | -1 if self.dialect == SqlDialect::SQLite => None,
            12 if self.dialect == SqlDialect::Oracle && c.precision <= 2000 => None,
            _ => {
                Some("This column's exact typed comparison is not supported; inspect it read-only")
            }
        }
    }
    pub fn edit_reason(&self, index: usize) -> Option<String> {
        if let Some(reason) = &self.readonly_reason {
            return Some(reason.clone());
        }
        if index >= self.columns.len() {
            return Some("Column is no longer available".into());
        }
        if self.primary_key.contains(&index) {
            return Some("Primary-key editing is not supported".into());
        }
        if self.columns[index].generated {
            return Some("Generated columns are read-only".into());
        }
        self.type_reason(index).map(str::to_owned)
    }
    pub fn parse_cell(&self, index: usize, text: &str, null: bool) -> CoreResult<Value> {
        if let Some(reason) = self.edit_reason(index) {
            return Err(invalid(&reason));
        }
        let c = &self.columns[index].column;
        if null {
            return if c.nullable == Some(true) {
                Ok(Value::Null)
            } else {
                Err(invalid("This column is not known to allow NULL"))
            };
        }
        if text.len() > 1024 * 1024 {
            return Err(invalid("Cell value exceeds the 1 MiB limit"));
        }
        let bad = || invalid("Enter a valid value for this column; no value was submitted");
        match c.jdbc_type {
            -6 => text
                .parse::<i8>()
                .map(|v| Value::Int32(v.into()))
                .map_err(|_| bad()),
            5 => text
                .parse::<i16>()
                .map(|v| Value::Int32(v.into()))
                .map_err(|_| bad()),
            4 if self.dialect == SqlDialect::SQLite => {
                text.parse::<i64>().map(Value::Int64).map_err(|_| bad())
            }
            4 => text.parse::<i32>().map(Value::Int32).map_err(|_| bad()),
            -5 => text.parse::<i64>().map(Value::Int64).map_err(|_| bad()),
            2 | 3 => {
                let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
                let parts = unsigned.split('.').collect::<Vec<_>>();
                if parts.len() > 2
                    || parts.iter().any(|p| !p.bytes().all(|b| b.is_ascii_digit()))
                    || !unsigned.bytes().any(|b| b.is_ascii_digit())
                {
                    return Err(bad());
                }
                let fraction = parts.get(1).map_or(0, |p| p.len());
                let integral = parts[0].trim_start_matches('0').len();
                if c.precision > 0
                    && (fraction > c.scale as usize
                        || integral > c.precision.saturating_sub(c.scale as u32) as usize)
                {
                    return Err(invalid(
                        "Decimal exceeds the declared precision or scale; rounding is not performed",
                    ));
                }
                Ok(Value::Decimal(text.to_owned()))
            }
            _ => {
                if self.dialect == SqlDialect::Oracle && text.len() > 2000 {
                    return Err(invalid(
                        "Oracle exact text editing is limited to 2000 UTF-8 bytes",
                    ));
                }
                if c.precision > 0 && text.chars().count() > c.precision as usize {
                    return Err(invalid("Text exceeds the declared column length"));
                }
                Ok(Value::Text(text.to_owned()))
            }
        }
    }
    pub fn exact_value(&self, index: usize, value: &Value) -> bool {
        if matches!(value, Value::Null) {
            return true;
        }
        let Some(column) = self.columns.get(index) else {
            return false;
        };
        if self.type_reason(index).is_some() {
            return false;
        }
        match (column.column.jdbc_type, value) {
            (-6 | 5 | 4 | -5, Value::Int32(_) | Value::Int64(_)) => true,
            (2 | 3, Value::Decimal(_)) => true,
            (12 | -9 | -1, Value::Text(text)) => {
                self.dialect != SqlDialect::Oracle || text.len() <= 2000
            }
            _ => false,
        }
    }
    fn predicate(
        &self,
        index: usize,
        value: &Value,
        parameters: &mut Vec<Parameter>,
    ) -> CoreResult<String> {
        let col = &self.columns[index].column;
        let name = quote(&col.name)?;
        if matches!(value, Value::Null) {
            return Ok(format!("{name} IS NULL"));
        }
        if !self.exact_value(index, value) {
            return Err(invalid(
                "A key or original value cannot be compared exactly",
            ));
        }
        bind(parameters, col, value.clone());
        Ok(if matches!(value, Value::Text(_)) {
            match self.dialect {
                SqlDialect::PostgreSql => format!("{name} COLLATE \"C\" = ?"),
                SqlDialect::SQLite => format!("{name} COLLATE BINARY = ?"),
                SqlDialect::Oracle => {
                    format!("UTL_RAW.CAST_TO_RAW({name}) = UTL_RAW.CAST_TO_RAW(?)")
                }
                _ => return Err(invalid("Unsupported comparison dialect")),
            }
        } else {
            format!("{name} = ?")
        })
    }
}
fn bind(parameters: &mut Vec<Parameter>, col: &Column, value: Value) {
    parameters.push(Parameter {
        index: parameters.len() as u32 + 1,
        value,
        sql_type: col.jdbc_type,
        scale_or_length: col.scale,
        type_name: None,
    });
}
impl CellDrafts {
    pub fn len(&self) -> usize {
        self.changes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
    pub fn clear(&mut self) {
        self.changes.clear();
    }
    pub fn revert(&mut self, row: usize, col: usize) {
        self.changes.remove(&(row, col));
    }
    pub fn values(&self) -> &BTreeMap<(usize, usize), Value> {
        &self.changes
    }
    pub fn stage(
        &mut self,
        schema: &TableSchema,
        rows: &[Vec<Value>],
        row: usize,
        col: usize,
        value: Value,
    ) -> CoreResult<()> {
        if let Some(reason) = schema.edit_reason(col) {
            return Err(invalid(&reason));
        }
        let original = rows
            .get(row)
            .and_then(|r| r.get(col))
            .ok_or_else(|| invalid("Row is no longer available"))?;
        if rows[row].len() != schema.columns.len()
            || schema
                .primary_key
                .iter()
                .any(|i| matches!(rows[row].get(*i), None | Some(Value::Null)))
        {
            return Err(invalid("The complete non-NULL primary key is required"));
        }
        if !schema.exact_value(col, original)
            || schema
                .primary_key
                .iter()
                .any(|i| !schema.exact_value(*i, &rows[row][*i]))
        {
            return Err(invalid(
                "This row contains a key or original value that cannot be compared exactly",
            ));
        }
        let value = schema.parse_cell(
            col,
            &crate::value_text(&value),
            matches!(value, Value::Null),
        )?;
        let bytes = |v: &Value| match v {
            Value::Text(s) | Value::Decimal(s) => s.len(),
            _ => 32,
        };
        if self
            .changes
            .iter()
            .filter(|(key, _)| **key != (row, col))
            .map(|(_, v)| bytes(v))
            .sum::<usize>()
            .saturating_add(bytes(&value))
            > 8 * 1024 * 1024
        {
            return Err(invalid("Cell drafts exceed the 8 MiB memory budget"));
        }
        if &value == original {
            self.changes.remove(&(row, col));
        } else {
            if self.changes.len() >= 1000 && !self.changes.contains_key(&(row, col)) {
                return Err(invalid(
                    "Apply or discard the current 1000 cell drafts first",
                ));
            }
            self.changes.insert((row, col), value);
        }
        Ok(())
    }
    pub fn reread(&self, schema: &TableSchema, rows: &[Vec<Value>]) -> CoreResult<TableUpdate> {
        if schema.primary_key.is_empty() || self.is_empty() {
            return Err(invalid("No keyed drafts to reread"));
        }
        let mut parameters = vec![];
        let mut predicates = vec![];
        for row_index in self
            .changes
            .keys()
            .map(|(r, _)| *r)
            .collect::<BTreeSet<_>>()
        {
            let row = rows
                .get(row_index)
                .ok_or_else(|| invalid("Draft row no longer available"))?;
            let mut key = vec![];
            for i in &schema.primary_key {
                key.push(schema.predicate(
                    *i,
                    row.get(*i).ok_or_else(|| invalid("Incomplete key"))?,
                    &mut parameters,
                )?);
            }
            predicates.push(format!("({})", key.join(" AND ")));
        }
        if predicates.len() > 250 || parameters.len() > 512 {
            return Err(invalid(
                "Apply is limited to 250 rows and 512 primary-key values per batch",
            ));
        }
        let columns = schema
            .columns
            .iter()
            .map(|c| quote(&c.column.name))
            .collect::<CoreResult<Vec<_>>>()?
            .join(", ");
        Ok(TableUpdate {
            sql: format!(
                "SELECT {columns} FROM {} WHERE {}",
                schema.qualified_name()?,
                predicates.join(" OR ")
            ),
            parameters,
        })
    }
    pub fn updates(
        &self,
        schema: &TableSchema,
        rows: &[Vec<Value>],
    ) -> CoreResult<Vec<TableUpdate>> {
        if let Some(reason) = &schema.readonly_reason {
            return Err(invalid(reason));
        }
        if schema.primary_key.is_empty() {
            return Err(invalid("A complete primary key is required"));
        }
        let row_indexes = self
            .changes
            .keys()
            .map(|(r, _)| *r)
            .collect::<BTreeSet<_>>();
        let mut updates = vec![];
        for row_index in row_indexes {
            let row = rows
                .get(row_index)
                .ok_or_else(|| invalid("Draft row is no longer available"))?;
            if row.len() != schema.columns.len() {
                return Err(invalid("Incomplete original row"));
            }
            let mut parameters = vec![];
            let mut assignments = vec![];
            let mut predicates = vec![];
            for ((r, c), value) in self.changes.iter().filter(|((r, _), _)| *r == row_index) {
                let _ = r;
                if let Some(reason) = schema.edit_reason(*c) {
                    return Err(invalid(&reason));
                }
                assignments.push(format!("{} = ?", quote(&schema.columns[*c].column.name)?));
                bind(&mut parameters, &schema.columns[*c].column, value.clone());
            }
            for i in &schema.primary_key {
                predicates.push(schema.predicate(*i, &row[*i], &mut parameters)?);
            }
            for ((_, c), _) in self.changes.iter().filter(|((r, _), _)| *r == row_index) {
                predicates.push(schema.predicate(*c, &row[*c], &mut parameters)?);
            }
            updates.push(TableUpdate {
                sql: format!(
                    "UPDATE {} SET {} WHERE {}",
                    schema.qualified_name()?,
                    assignments.join(", "),
                    predicates.join(" AND ")
                ),
                parameters,
            });
        }
        Ok(updates)
    }
}

#[derive(Clone, Debug)]
pub struct MetadataRows {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
}
impl MetadataRows {
    fn value<'a>(&self, row: &'a [Value], name: &str) -> Option<&'a Value> {
        self.columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name) || c.label.eq_ignore_ascii_case(name))
            .and_then(|i| row.get(i))
    }
    fn text(&self, row: &[Value], name: &str) -> Option<String> {
        match self.value(row, name) {
            Some(Value::Text(s)) => Some(s.clone()),
            _ => None,
        }
    }
    fn number(&self, row: &[Value], name: &str) -> Option<i64> {
        match self.value(row, name) {
            Some(Value::Int32(v)) => Some((*v).into()),
            Some(Value::Int64(v)) => Some(*v),
            // Oracle describes JDBC metadata numbers as NUMBER. The worker
            // preserves those as BigDecimal.toPlainString(), including scale.
            Some(Value::Decimal(v)) => metadata_decimal_integer(v),
            _ => None,
        }
    }
    fn identity_matches(&self, row: &[Value], id: &TableIdentity) -> bool {
        self.text(row, "TABLE_NAME").as_deref() == Some(&id.table)
            && self.text(row, "TABLE_SCHEM").unwrap_or_default() == id.schema
            && id
                .catalog
                .as_ref()
                .is_none_or(|catalog| self.text(row, "TABLE_CAT").as_ref() == Some(catalog))
    }
}
pub fn table_schema_from_metadata(
    identity: TableIdentity,
    dialect: SqlDialect,
    tables: MetadataRows,
    columns: MetadataRows,
    keys: MetadataRows,
) -> CoreResult<TableSchema> {
    if !matches!(
        dialect,
        SqlDialect::PostgreSql | SqlDialect::SQLite | SqlDialect::Oracle
    ) {
        return Err(invalid("Table editing is not validated for this database"));
    }
    let matched = tables
        .rows
        .iter()
        .filter(|r| tables.identity_matches(r, &identity))
        .collect::<Vec<_>>();
    if matched.len() != 1 {
        return Err(invalid(
            "Table identity is ambiguous or no longer available",
        ));
    }
    let mut readonly = (!matches!(
        tables.text(matched[0], "TABLE_TYPE").as_deref(),
        Some("TABLE" | "BASE TABLE")
    ))
    .then(|| "Views and derived results are read-only".to_owned());
    let mut collected = vec![];
    for row in columns
        .rows
        .iter()
        .filter(|r| columns.identity_matches(r, &identity))
    {
        let name = columns
            .text(row, "COLUMN_NAME")
            .ok_or_else(|| invalid("Missing column name"))?;
        let jdbc_type = columns
            .number(row, "DATA_TYPE")
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| invalid("Missing JDBC column type"))?;
        let ordinal = columns
            .number(row, "ORDINAL_POSITION")
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| invalid("Missing column ordinal"))?;
        collected.push(TableColumn {
            column: Column {
                ordinal,
                name: name.clone(),
                label: name,
                jdbc_type,
                type_name: columns.text(row, "TYPE_NAME").unwrap_or_default(),
                nullable: match columns.number(row, "NULLABLE") {
                    Some(0) => Some(false),
                    Some(1) => Some(true),
                    _ => None,
                },
                precision: columns
                    .number(row, "COLUMN_SIZE")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
                scale: columns
                    .number(row, "DECIMAL_DIGITS")
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0),
            },
            generated: columns.text(row, "IS_GENERATEDCOLUMN").as_deref() == Some("YES"),
        });
    }
    collected.sort_by_key(|c| c.column.ordinal);
    if collected.is_empty()
        || collected.len() > 1024
        || collected
            .iter()
            .enumerate()
            .any(|(i, c)| c.column.ordinal as usize != i + 1)
        || collected
            .iter()
            .map(|c| &c.column.name)
            .collect::<BTreeSet<_>>()
            .len()
            != collected.len()
    {
        return Err(invalid("Complete unique column metadata is required"));
    }
    let mut pk = vec![];
    for row in keys
        .rows
        .iter()
        .filter(|r| keys.identity_matches(r, &identity))
    {
        let name = keys
            .text(row, "COLUMN_NAME")
            .ok_or_else(|| invalid("Incomplete primary-key metadata"))?;
        let index = collected
            .iter()
            .position(|c| c.column.name == name)
            .ok_or_else(|| invalid("Primary-key column missing from table"))?;
        let sequence = keys
            .number(row, "KEY_SEQ")
            .ok_or_else(|| invalid("Primary-key sequence missing"))?;
        pk.push((sequence, index));
    }
    pk.sort_unstable();
    if pk.is_empty() {
        readonly = Some("No primary key: rows are read-only".into());
    }
    if pk
        .iter()
        .enumerate()
        .any(|(i, (seq, _))| *seq != i as i64 + 1)
        || pk.iter().map(|(_, i)| i).collect::<BTreeSet<_>>().len() != pk.len()
    {
        return Err(invalid("Complete primary-key metadata is required"));
    }
    let mut schema = TableSchema {
        identity,
        dialect,
        columns: collected,
        primary_key: pk.into_iter().map(|(_, i)| i).collect(),
        readonly_reason: readonly,
    };
    if schema
        .primary_key
        .iter()
        .any(|i| schema.type_reason(*i).is_some())
    {
        schema.readonly_reason =
            Some("Primary-key type cannot be compared exactly; rows are read-only".into());
    }
    Ok(schema)
}

fn metadata_decimal_integer(value: &str) -> Option<i64> {
    let integer = match value.split_once('.') {
        Some((integer, fraction)) => {
            if fraction.is_empty() || !fraction.bytes().all(|byte| byte == b'0') {
                return None;
            }
            integer
        }
        None => value,
    };
    integer.parse().ok()
}

#[cfg(test)]
mod metadata_number_tests {
    use super::metadata_decimal_integer;

    #[test]
    fn decimal_metadata_accepts_only_exact_in_range_integers() {
        for (value, expected) in [
            ("2", 2),
            ("12.000", 12),
            ("-3.0", -3),
            ("0.00", 0),
            ("9223372036854775807.0", i64::MAX),
            ("-9223372036854775808.00", i64::MIN),
        ] {
            assert_eq!(metadata_decimal_integer(value), Some(expected));
        }
        for value in [
            "1.01",
            "-0.01",
            "1e2",
            "NaN",
            "Infinity",
            "9223372036854775808",
            "-9223372036854775809.0",
            "1.",
            ".0",
            "1.0.0",
            " 1",
        ] {
            assert_eq!(metadata_decimal_integer(value), None, "{value}");
        }
    }
}
