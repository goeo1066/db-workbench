# Native workflow integration tests

This separate executable creates the real Workbench view in a visible native GPUI
window and uses a real Java/JDBC worker with a trusted SQLite driver. Production
has no test-mode switch or fixture injection. Text is entered through GPUI's public
`ElementInputHandler`; actions use normal window dispatch. Buttons without an
application action invoke the same production controller used by their callback.
This verifies native event/state/render integration, not physical mouse targeting,
native OS IME candidate selection, screen-reader behavior, or pixel contrast.
Before dispatch, the harness explicitly prepares a frame with `draw(...).clear(...)`.
A directly launched test process may not receive a native redraw before the action;
without this boundary the recovered editor had no dispatch node. Polling does not
force draws. Foreground display-link behavior remains a separate manual check.

Set these absolute file paths in the invoking environment:

- `DB_WORKBENCH_JAVA`: Java executable.
- `DB_WORKBENCH_WORKER`: built JDBC worker JAR.
- `DB_WORKBENCH_TEST_SQLITE_JAR`: trusted SQLite JDBC JAR.

Run on a desktop-capable native OS session:

```sh
cargo +1.100.0 test -p db-gpui --features ui-integration-tests --test native_workflow
```

The parent runner creates a fresh temporary workspace and passes
`DB_WORKBENCH_STATE_DIR` only to its child processes. It never opens the normal user
workspace. Phases exercise registration, connection, typed query results, metadata,
manual transaction rollback on disconnect, SQL-save conflict protection, dirty close,
abrupt process exit with a persisted draft, fresh-process SQL-only recovery, and
finally dark preference persistence/restoration. It also checks progressive Korean
preedit, UTF-16 emoji ranges, Undo/Redo/Find, selected-statement execution, failed
transaction action policy, basic/advanced connection round-trips and a checkpoint
during continuous input without a one-second idle period. A phase must exit successfully and
write its success marker; GUI quit behavior cannot turn a failed assertion into PASS.
Failed workspaces are retained for investigation. All SQL/data are synthetic fixtures.

GPUI Kit's `test-support` dependency graph was first attempted but its pinned
`gpui-pre-bench-metrics` required `criterion ^0.8.2`, absent from the available registry
index. This native Application path follows the upstream `native_shutdown` approach
and does not alter pinned production dependencies to bypass that conflict.
