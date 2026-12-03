use db_core::{jdbc::*, *};
fn schema(dialect: SqlDialect) -> TableSchema {
    TableSchema {
        identity: TableIdentity {
            catalog: None,
            schema: "odd\"schema".into(),
            table: "items".into(),
        },
        dialect,
        columns: vec![
            TableColumn {
                column: Column {
                    ordinal: 1,
                    name: "a".into(),
                    label: "a".into(),
                    jdbc_type: 4,
                    type_name: "INTEGER".into(),
                    nullable: Some(false),
                    precision: 10,
                    scale: 0,
                },
                generated: false,
            },
            TableColumn {
                column: Column {
                    ordinal: 2,
                    name: "b".into(),
                    label: "b".into(),
                    jdbc_type: 4,
                    type_name: "INTEGER".into(),
                    nullable: Some(false),
                    precision: 10,
                    scale: 0,
                },
                generated: false,
            },
            TableColumn {
                column: Column {
                    ordinal: 3,
                    name: "text\"col".into(),
                    label: "text".into(),
                    jdbc_type: 12,
                    type_name: "VARCHAR".into(),
                    nullable: Some(true),
                    precision: 100,
                    scale: 0,
                },
                generated: false,
            },
            TableColumn {
                column: Column {
                    ordinal: 4,
                    name: "amount".into(),
                    label: "amount".into(),
                    jdbc_type: 2,
                    type_name: "NUMERIC".into(),
                    nullable: Some(true),
                    precision: 25,
                    scale: 5,
                },
                generated: false,
            },
        ],
        primary_key: vec![0, 1],
        readonly_reason: None,
    }
}
#[test]
fn updates_bind_values_full_composite_key_and_every_changed_original() {
    let schema = schema(SqlDialect::PostgreSql);
    let rows = vec![vec![
        Value::Int32(1),
        Value::Int32(2),
        Value::Text("original' ; DROP TABLE x".into()),
        Value::Null,
    ]];
    let mut drafts = CellDrafts::default();
    drafts
        .stage(
            &schema,
            &rows,
            0,
            2,
            Value::Text("new' ; DELETE FROM x".into()),
        )
        .unwrap();
    drafts
        .stage(
            &schema,
            &rows,
            0,
            3,
            Value::Decimal("12345678901234567890.00100".into()),
        )
        .unwrap();
    let updates = drafts.updates(&schema, &rows).unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(
        updates[0].sql,
        "UPDATE \"odd\"\"schema\".\"items\" SET \"text\"\"col\" = ?, \"amount\" = ? WHERE \"a\" = ? AND \"b\" = ? AND \"text\"\"col\" COLLATE \"C\" = ? AND \"amount\" IS NULL"
    );
    assert_eq!(updates[0].parameters.len(), 5);
    assert_eq!(
        updates[0].parameters[0].value,
        Value::Text("new' ; DELETE FROM x".into())
    );
    assert_eq!(
        updates[0].parameters[1].value,
        Value::Decimal("12345678901234567890.00100".into())
    );
    assert!(
        updates[0]
            .parameters
            .iter()
            .enumerate()
            .all(|(i, p)| p.index == i as u32 + 1)
    );
}
#[test]
fn unchanged_values_remove_drafts_and_keys_never_edit() {
    let s = schema(SqlDialect::PostgreSql);
    let rows = vec![vec![
        Value::Int32(1),
        Value::Int32(2),
        Value::Text("x".into()),
        Value::Null,
    ]];
    let mut d = CellDrafts::default();
    assert!(d.stage(&s, &rows, 0, 0, Value::Int32(3)).is_err());
    d.stage(&s, &rows, 0, 2, Value::Text("".into())).unwrap();
    assert_eq!(d.len(), 1);
    d.stage(&s, &rows, 0, 2, Value::Text("x".into())).unwrap();
    assert!(d.is_empty());
    d.stage(&s, &rows, 0, 2, Value::Null).unwrap();
    assert_eq!(
        d.updates(&s, &rows).unwrap()[0].parameters[0].value,
        Value::Null
    );
}
#[test]
fn unsupported_dynamic_values_and_decimal_rounding_are_blocked() {
    let s = schema(SqlDialect::SQLite);
    assert!(s.parse_cell(3, "1.23", false).is_err());
    let rows = vec![vec![
        Value::Float64(1.0),
        Value::Int32(2),
        Value::Text("x".into()),
        Value::Null,
    ]];
    assert!(
        CellDrafts::default()
            .stage(&s, &rows, 0, 2, Value::Text("y".into()))
            .is_err()
    );
    let p = schema(SqlDialect::PostgreSql);
    assert!(p.parse_cell(3, "1.000001", false).is_err());
    assert!(p.parse_cell(3, "1e3", false).is_err());
    assert!(p.parse_cell(3, "NaN", false).is_err());
}
#[test]
fn exact_text_predicates_do_not_inherit_folding_collations() {
    for (dialect, expected) in [
        (SqlDialect::SQLite, "COLLATE BINARY"),
        (SqlDialect::Oracle, "UTL_RAW.CAST_TO_RAW"),
        (SqlDialect::PostgreSql, "COLLATE \"C\""),
    ] {
        let s = schema(dialect);
        let rows = vec![vec![
            Value::Int32(1),
            Value::Int32(2),
            Value::Text(" A ".into()),
            Value::Null,
        ]];
        let mut d = CellDrafts::default();
        d.stage(&s, &rows, 0, 2, Value::Text("B".into())).unwrap();
        assert!(d.updates(&s, &rows).unwrap()[0].sql.contains(expected));
    }
}
