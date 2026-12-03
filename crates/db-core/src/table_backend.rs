// Included by worker.rs; all JDBC calls remain on this worksheet's actor thread.
impl JdbcBackend {
    fn table_metadata(
        &mut self,
        request: MetadataRequest,
        options: &ExecuteOptions,
    ) -> CoreResult<crate::MetadataRows> {
        let mut options = options.clone();
        options.page_rows = 256;
        options.row_limit = 1025;
        let result = self.session.metadata(request, options)?;
        let QueryResult::Rows {
            result_id,
            columns,
            page,
        } = result
        else {
            return Err(CoreError::Validation(
                "Driver did not return table metadata".into(),
            ));
        };
        let mut data = crate::MetadataRows {
            columns,
            rows: vec![],
        };
        let mut page = page;
        loop {
            data.rows.extend(page.rows);
            if data.rows.len() > 1024 || page.limit_reached {
                let _ = self.session.close_result(result_id);
                return Err(CoreError::Validation(
                    "Table metadata exceeds the supported bound".into(),
                ));
            }
            if !page.has_more {
                break;
            }
            page = self.session.fetch(result_id, 256)?;
        }
        Ok(data)
    }
    fn load_table(
        &mut self,
        identity: crate::TableIdentity,
        options: ExecuteOptions,
    ) -> CoreResult<EventKind> {
        self.clear_result()?;
        let tables = self.table_metadata(
            MetadataRequest::Tables {
                catalog: identity.catalog.clone(),
                schema_pattern: (!identity.schema.is_empty())
                    .then(|| crate::metadata_exact_pattern_for_dialect(&identity.schema, self.dialect)),
                table_pattern: Some(crate::metadata_exact_pattern_for_dialect(&identity.table, self.dialect)),
                types: vec!["TABLE".into(), "VIEW".into()],
            },
            &options,
        )?;
        let columns = self.table_metadata(
            MetadataRequest::Columns {
                catalog: identity.catalog.clone(),
                schema_pattern: (!identity.schema.is_empty())
                    .then(|| crate::metadata_exact_pattern_for_dialect(&identity.schema, self.dialect)),
                table_pattern: Some(crate::metadata_exact_pattern_for_dialect(&identity.table, self.dialect)),
                column_pattern: None,
            },
            &options,
        )?;
        let keys = self.table_metadata(
            MetadataRequest::PrimaryKeys {
                catalog: identity.catalog.clone(),
                schema: identity.schema.clone(),
                table: identity.table.clone(),
            },
            &options,
        )?;
        let mut schema =
            crate::table_schema_from_metadata(identity, self.dialect, tables, columns, keys)?;
        if self.worksheet.savepoints != Support::Supported {
            schema.readonly_reason =
                Some("This driver does not confirm savepoint support; table is read-only".into());
        }
        let result = self.session.execute(&schema.select_sql()?, &[], options)?;
        self.remember(&result);
        Ok(EventKind::TableLoaded { schema, result })
    }
    fn apply_table(
        &mut self,
        updates: Vec<crate::TableUpdate>,
        refresh: crate::TableUpdate,
        options: ExecuteOptions,
    ) -> CoreResult<EventKind> {
        self.clear_result()?;
        let updates = updates
            .into_iter()
            .map(|u| TypedUpdate {
                sql: u.sql,
                parameters: u.parameters,
            })
            .collect::<Vec<_>>();
        let outcome = self.session.apply_updates(&updates, options.clone())?;
        let mut reread_options = options;
        reread_options.page_rows = 1000;
        let refreshed = self
            .session
            .execute(&refresh.sql, &refresh.parameters, reread_options)
            .map_err(CoreError::from);
        if let Ok(result) = &refreshed {
            self.remember(result);
        }
        Ok(EventKind::TableApplied { outcome, refreshed })
    }
}
