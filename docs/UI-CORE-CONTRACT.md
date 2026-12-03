# UI ↔ core contract (implementation baseline proposal)

The product plan remains the source of required behavior. This document names the
Rust boundary used to implement that plan. The root agent owns `db-core`; the UI
agent owns `db-gpui`. Changing this boundary requires communicating through the
root agent, updating this document and compiling both consumers.

## Storage

`Profile` contains stable string ID, name, JDBC URL, username, driver JAR path(s),
driver class, recorded JAR SHA256, allowlisted public connection properties,
`SecretPolicy` (Never / UntilExit / OsStore), and connection/query timeout values.
No password field is serializable in Profile. Unknown driver property values are
not silently persisted as public data. The initial dialect is PostgreSQL.

`Store::open(path)` and `Store::open_default()` open SQLite with schema version
checks and atomic writes. `profiles()`, `save_profile(&Profile)` and
`delete_profile(id)` manage profiles. App preferences are validated typed values.
`NativeSecrets` implements an injectable `SecretStore` with set/get/delete.
Secret identifiers bind stable profile ID to endpoint/user/driver identity;
changing an endpoint never silently reuses a saved credential. Unsupported native
stores return Unsupported, never a mock success or a plaintext fallback.

## Execution

`ConnectionWorker` owns a single session thread and one JDBC session/Java worker.
`connect(runtime, profile, credentials)` returns without waiting for network I/O.
`submit(Command) -> Result<JobId>` is nonblocking and rejects an occupied worker.
`poll() -> Option<WorkerEvent>` receives events without blocking the UI thread.
`cancel()` queues a control request through the runtime cancellation handle,
independent of the JDBC executor. A cancellation acknowledgement is not a terminal
SQL result. `force_close()` terminates only this isolated session and marks its
outcome uncertain. Dropping the UI owner must initiate bounded shutdown.

Commands: Execute{sql,parameters,options}, Fetch{result_id,page_rows},
CloseResult{result_id}, Metadata{request,options}, SetAutoCommit(bool), Commit,
Rollback, Close{policy}. The canonical JDBC types come from `jdbc-for-rust`.
No Java object, GPUI context or raw VM handle is part of the core public API.

Events carry epoch and job identity plus the actual resulting transaction state.
Event kinds: Connected, Executed, Fetched, Metadata, AutoCommitChanged, Committed,
RolledBack, ResultClosed, CancelAcknowledged, Closed, Failed. Failed includes a
safe typed error and whether reconnect is required. Stale generation events are
not applied to a replacement connection.

Each SQL tab owns one ConnectionWorker. A connection-test action uses a temporary
worker, closes it, and never changes the tab's transaction. UI state only advances
on returned events, except explicit pending states (Connecting/Running/etc.).

## Result and SQL helpers

`ResultBuffer` maintains a bounded set of loaded rows (10,000 rows / 64 MiB default)
and preserves typed NULL/text/number/decimal/temporal/binary values. `append(Page)`
checks width and budgets; it never silently discards incoming data then labels the
result complete. The UI closes the server cursor when its own cap is reached.
`format_cell` and `copy_tsv` distinguish NULL (`\\N`) from empty text and escape
TSV quoting. Cell preview truncation happens on UTF-8 boundaries.

`quote_identifier` and `table_preview_sql` are dialect helpers. Metadata is
requested through JDBC, never through UI-authored system catalog SQL.
`validate_statement` uses the session dialect. The older `validate_single_statement` entry point retains PostgreSQL semantics.
SQL command/parameter text never enters default diagnostics or persistent history.

## Runtime paths

`RuntimePaths::discover()` resolves resources relative to the executable/bundle.
Explicit development overrides are supported; packaged mode does not silently
fall back to a system Java. Missing resources produce actionable errors.

## UI operation rules

All file/SQLite/native-secret operations that may wait run in background tasks.
The UI can perform short, pure validation/render operations synchronously.
A shared action registry owns menu labels, keyboard bindings and enabled states.
DataGrip keymaps are references, not a promise of full IDE shortcut compatibility.
Dirty-tab save/discard/cancel and transaction commit/rollback/cancel are separate
choices. Neither choice may imply the other or replay SQL automatically.
