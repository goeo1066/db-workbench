# UI implementation and validation log

This log separates GPUI prototype evidence from actual JDBC integration and native
platform acceptance. Requirement IDs and test definitions are in the planning
baseline. No synthetic grid proves database compatibility.

## Native worksheet results

At the minimum supported window size of 900 × 640, the Apple Silicon runner recorded a 648 × 70 result viewport and displayed five of the 80 columns. Both native suites scrolled to distant cells, copied results through the system clipboard and restored saved SQL in a fresh process. The same run captured the worksheet in light and dark themes on each OS. [Minimum-size worksheet verification](https://github.com/goeo1066/db-workbench/actions/runs/47009862828)

Both Apple Silicon and Windows x64 ran the native editor, real SQLite driver, profile forms, cancellation and transaction controls, SQL save and conflict handling, recovery after abrupt exit, and theme restoration. Hangul tests exercise the editor text-input protocol. The physical Korean IME candidate window, screen readers and high-DPI display transitions have separate manual checks. [Two-platform native window run](https://github.com/goeo1066/db-workbench/actions/runs/46940825707)

The expanded grid fixture uses 80 columns and returns 1,300 rows. At a 1,000-row limit the macOS window moved from the first viewport to row 900, column 71, selected cells and rows, and inspected a 12,000-character value. A separate local PostgreSQL 19 worksheet test performed verify-full authentication, retried an incorrect password from the keyboard, checked precise values, observed transaction locks across two server sessions, cancelled a query and reused the same worksheet. The sections below retain the trial history and its original scope.

## 2026-12-03 — GPUI toolchain gate, iteration 1

### 1. Goal and test review

Keep macOS ARM64 and Windows x64 targets. Test a real GPUI Editor configured for
SQL, Korean composition APIs, and DataTable with 100,000 synthetic rows × 20
columns. Build is necessary but does not prove IME, UI latency or memory goals.
Native Windows execution remains NOT_RUN.

### 2. Detailed environment decision

Candidate dependencies: gpui-kit exactly 0.12.0, its pinned gpui-pre 0.3.15;
features gpui-pre/component/assets/tree-sitter-sql. The Kit facade supplies GPUI
without a separate direct GPUI dependency. Runtime shaders avoid requiring a
precompiled application shader cache.

Initial build with Rust 1.98.1 failed with E0658 in
`gpui-pre-macros-0.3.15/src/derive_inspector_reflection.rs`: `str::trim_prefix`
requires Rust 1.100.0. Install the explicit 1.100.0 toolchain with rustfmt/clippy
without changing the user's default toolchain. Project/CI builds use 1.100.0.
This is an environment assumption correction, not a change to product scope.

### 3. Reference and consistency review

The [official GPUI installation guide](https://gpui-kit.com/docs/installation/)
mentions a Rust 1.92 baseline for its dependency graph, but this concrete GPUI
snapshot uses an API stabilized in 1.100.0, as recorded in the
[official Rust source](https://github.com/rust-lang/rust/blob/main/library/core/src/str/mod.rs).
The concrete compiler result takes precedence over the guide's lower baseline.
Both target OSes retain their acceptance tests. SQL exactness, background JDBC
execution, secure storage and statement validation are unchanged.

### 4. Implementation and results

- Independent prototype: SQL Editor plus generated-on-render virtual data table.
- Rust 1.98.1 build: FAIL (compiler/API mismatch above).
- Rust 1.100.0 rebuild: PASS.
- macOS native window/render: PASS; Korean IME, focus, scroll/select/copy: NOT_RUN.
- Windows native build/run: NOT_RUN.
- Real PostgreSQL through UI: NOT_RUN.

## Implementation rules

Every tab owns one core ConnectionWorker. UI never calls blocking JDBC methods.
Disk/SQLite/driver hashing/native secrets run off the GUI thread. SQL execution
ignores commands while IME composition is active. State advances on core events;
cancel request does not mean cancellation complete. Typed values remain in the
result model; display strings are only bounded previews.

## 2026-12-03 — Actual client integration, iteration 2

1. Goals reviewed: keep the full planned connection/editor/result/metadata/transaction
   surface. The user's replacement-client priority makes SQL loss prevention and
   bounded memory acceptance gates, rather than optional polish. Extended JDBC
   database compatibility remains independently verified per engine; the UI does
   not claim an untested driver/version is supported.
2. Detailed implementation: one nonblocking core worker per tab; background file,
   SQLite, driver hashing and credential-store work; selected-or-full SQL and typed
   positional parameters; catalog/schema/table/column/PK metadata; bounded result
   paging and 8 MiB explorer strings; selectable typed virtual grid; transaction
   controls, cancellation/termination and dirty/transaction close prompts. Table
   preview opens a fresh tab so existing SQL is never overwritten. SQL-file writes
   use a flushed temporary file followed by replacement. Recovery is explicitly
   opt-in, debounced for one second, plaintext SQL only, seven-day retention by
   default, restored without a database connection. Draft writes and deletions are
   serialized; failures leave the editor open and display an error. A dirty-tab
   banner makes the recovery setting discoverable. Keyboard customization detects
   duplicate/invalid chords and is applied once at restart, preserving component
   keymaps. System/light/dark selection is saved; system changes are observed.
3. Reference consistency: DataGrip's action-first keyboard flow and tab/session
   clarity, Postico's compact connection and data surfaces, DBeaver's driver and
   metadata model, and SQL Developer's explicit commit/rollback affordances remain
   represented. New persistence behavior preserves the original no-implicit-SQL-
   history rule: recovery is a separate informed opt-in, with no password/results.
4. Validation performed: Rust 1.100.0 actual UI build PASS; typed-parameter unit tests
   3 PASS; Clippy all UI targets with warnings denied PASS before the latest explorer
   memory guard (subsequent check PASS). Prototype native macOS window rendered SQL,
   Korean text and grid under main-agent inspection. IME input itself is NOT_RUN:
   desktop control failed with an app-switch error, which is not an application
   input failure or a pass. Native accessibility exposed window/menu only, so full
   screen-reader acceptance is OPEN. Actual app bundle includes a reduced Java
   runtime and JDBC worker for the main agent's real database checks.
5. Remaining acceptance: native end-to-end connection/result/metadata/transaction
   paths; crash/restart recovery and failed-save UI; selected cell long-value
   inspector; custom keymap behavior in editor focus; OS quit and transaction
   dialogs; latency/RSS under real result load; Windows native build/run; screen
   reader and high-contrast coverage. No desktop acceptance is inferred from core
   tests or synthetic rendering. The user asked that precision performance testing
   follow functional connection/results/metadata checks.


### Iteration 2 follow-up

Merged core dialect profiles and preview API. PG/SQLite/Oracle examples now fill
URL/class explicitly; PG TLS controls are hidden and omitted for other engines.
SQLite skips the password dialog and loads schema-less tables on Refresh. Preview
uses the originating profile and a new dirty tab. Connect prioritizes the tab's
profile so restoring a draft does not silently redirect it to the first sidebar
profile. A full-cell inspector displays only the delivered bounded value in a
read-only searchable editor. Input/editor ARIA labels were added; this does not
resolve the recorded native accessibility verification gap. Recovery banners now
distinguish pending/saved/failed writes, and enabling recovery after prior disable
reschedules existing dirty buffers. These are source/build changes awaiting native
acceptance, not a claim that the entire desktop workflow is verified.

## Native integration acceptance path — iteration 3 (in progress)

The main agent's desktop-control session expired, so a separate `native_workflow`
integration executable uses the production Workbench view, normal action dispatch,
public editor input protocol and actual JDBC worker. No production fixture mode was
added. Headless test-support resolution failed because the pinned GPUI test graph
required an unavailable Criterion version; the native Application test target avoids
that optional graph. Test storage is a fresh temporary directory passed to child
processes. A nonzero exit or absent explicit phase-success marker fails the suite.

Observed before the current rebuild: native profile input/save, SQLite connect,
Unicode/NULL query grid and table/column metadata passed. Registration uncovered a
real focus bug: closing the saved connection form left focus on its destroyed field,
so a subsequent Connect action was lost. Focus now returns to the SQL editor on panel
completion/cancel. The follow-up path exposed a retained `close_when_idle` intention
across reconnect; it is now cleared when Close is submitted/completed and before a
new connection. Full rollback/reconnect and restart acceptance remains pending the
latest build. The first runner's GUI-quit exit-code behavior was also corrected;
those early runs are failures, not acceptance evidence.

SQL saves now have a pending guard, serialized file IO, content fingerprints and a
conflict dialog that preserves both disk and editor content. Source tests cover stale
writers and external changes; the native scenario also attempts repeated save and
close while pending. Recovery has an idle or maximum-age checkpoint to avoid starvation
under continuous typing. Native physical clicks, OS IME, screenshots and screen-reader
acceptance remain distinct open checks. Native Application exposes no direct window
screenshot method in this configured API; full-screen/other-application capture is not
used as a workaround.

### Integration checkpoint (acceptance remains open)

Observed native fixture workflow passes: registration, SQLite connect, typed grid,
metadata, rollback/disconnect/reconnect, pending-save protection, external-file
conflict protection, and abrupt-process SQL recovery. Full suite is **not yet PASS**:
a recovered editor has no painted bounds/dispatch node in the directly launched
native test process while the initial editor retains its frame. Root actions work;
editor actions do not until its new frame is mounted. The harness is being checked
with an explicit `draw(...).clear(...)` boundary before input dispatch, following
the upstream native integration approach. This is not evidence of physical input,
foreground display-link responsiveness, OS IME, or pixel-level dark contrast.

Process-owned recovery sessions are now held by Workbench. Startup claims abandoned
drafts in a background task; new tabs use owner IDs. Claim failure preserves ordinary
profile loading and explicitly disables recovery writes. Closing a tab created
before claim never queues an empty draft deletion. Lock-file release runs outside
the UI thread. Oracle profiles expose an optional local PEM path, and Windows release
builds select the GUI subsystem; `--version`/`--help` return before UI/store startup.
Korean preedit/UTF-16/Undo/Redo/Find protocol checks have been added to the opt-in
native suite and still require a successful full run.

### Native acceptance result — iteration 4

**PASS on macOS ARM64** using the real GPUI Workbench, db-core actor, bundled-Java
worker and trusted SQLite JDBC fixture. All three separately launched processes
exited successfully with explicit completion markers. Expanded coverage passed:

- Basic/advanced PostgreSQL endpoint round-trip (Unicode/reserved characters),
  rejection of lossy URL conversion, Oracle TCPS/local-PEM form values.
- Profile registration/JAR hashing, Connect action, typed Unicode/NULL grid,
  lazy table and column metadata, selected-statement execution.
- Korean `ㅎ → 하 → 한 → 한글` marked-text replacement, unmark, UTF-16 emoji
  range, Undo/Redo and Find through the public editor input/action APIs.
- Manual transaction failure blocks Execute/Commit while preserving Rollback/Close;
  rollback-close and reconnect leave the inserted fixture row uncommitted.
- Repeated save/close while a save is pending, preservation of newer dirty edits,
  and external-file conflict dialog without overwriting either version.
- Continuous input every 200 ms for 6.5 seconds checkpoints before a one-second
  idle period. Final exact Unicode SQL survives abrupt process exit, recovers in
  a new process without opening a DB connection, and remains dirty.
- Atomic settings save preserves unassigned shortcuts. Dark mode applies and
  persists; a third process restores both dark preference and recovered SQL.

The recovered-editor dispatch failure was resolved **in the test driver** by one
`window.draw(cx).clear(cx)` frame boundary before each input action. Before that
boundary its input bounds were zero; the initial empty editor still had the previous
frame. No fallback to root focus or direct controller invocation replaced the
failed Settings/Theme actions. Polling does not force rendering. This verifies the
native view/action/model contract under explicit frame preparation; it does not
certify autonomous foreground display-link repaint, physical mouse targeting,
OS IME candidate handling, accessibility, pixel contrast or Windows native GUI.
These remain open acceptance checks, as do precise typing latency and memory limits.

`cargo clippy -p db-gpui --all-targets --features ui-integration-tests -- -D warnings`
passed after moving the included native helper under `tests/support` so Cargo does
not mistake it for a standalone test crate. This result is scoped to the integration
revision and must be rerun after later changes.

### Hosted native run and Windows stack correction

[GUI run 46935606611](https://github.com/goeo1066/db-workbench/actions/runs/46935606611)
built the native integration executable on both macOS ARM64 and Windows x64 using
immutable JDBC source, checksum-pinned Java/SQLite, and the reduced runtime modules.
The macOS job passed the complete native suite. Windows compilation passed but its
main thread overflowed the stack before the native window was created. This is an
initialization failure, **not** evidence that hosted Windows lacks a usable GPU or
desktop, and is not reported as successful GUI acceptance.

The next correction gives all MSVC executables in db-gpui (production and test) an
8 MiB stack reservation through a package build script. MSVC's x64 default reserve
is 1 MiB; reserve and committed physical pages are distinct. The commit amount is
left at the OS default. See [Microsoft /STACK documentation](https://learn.microsoft.com/en-us/cpp/build/reference/stack-stack-allocations?view=msvc-170).
The hypothesis requires a new Windows native run; increasing the reservation alone
is not acceptance evidence. Additional stage markers distinguish framework init
from window construction. Local reduced-runtime tests also passed separate Test
Connection session cleanup, independent-tab switching, active-profile deletion
rejection and confirmed deletion while preserving SQL and removing stale context.

The second [hosted run 46936834517](https://github.com/goeo1066/db-workbench/actions/runs/46936834517)
passed macOS again. On Windows the 8 MiB reservation eliminated startup overflow:
`native.log` in the Windows evidence artifact contains every scenario PASS and the
final three-process suite marker. The job nevertheless failed because Python tried
to print UTF-8 fixture output through its default Windows charmap encoding. This is
a CI-reporting failure after successful native execution, not a green workflow.
The wrapper now explicitly configures UTF-8 output and erases cached evidence before
preparation so a previous PASS cannot survive an early failure. A fresh run is
required to verify the workflow exit status.

A further regression covers the configured Cmd+Enter/Ctrl+Enter chord through native
GPUI keydown/up dispatch (instead of directly dispatching ExecuteQuery). Theme writes
are serialized with Settings: an old full Preferences snapshot must not overwrite a
new recovery policy. This protects more than the visible color setting.

### T-23 — virtual grid and delivered-value coverage

The staged plan in 01→02→03 adds a real SQLite fixture with 80 columns and 1,300 rows, a 1,000-row UI limit, focus traversal, keyboard and scroll dispatch, NULL/empty/long values, and a readonly inspector. Local native execution observed visible ranges `rows 0..17, columns 0..9` becoming `rows 900..917, columns 64..74` with selected cell `(901, 71)`. The cap closed the cursor and rejected additional fetch. Normal mouse dispatch selected the long-value cell and row header; the focused readonly inspector retained all 12,000 delivered characters after an edit attempt. This verifies the display model and native event path, not pixel contrast or physical input latency.

Clipboard cell/row assertions and own-process window captures are restricted to genuine GitHub-hosted runner environment markers. Local runs print `NOT_RUN` and neither read nor write the user clipboard or capture the desktop. Captures are test-only subprocess helpers: they identify exactly one visible window belonging to the native fixture PID; no desktop/other-process fallback exists. Light/dark PNGs, when available, are `CAPTURED_UNREVIEWED` until visually inspected; permission/GPU/window-server failures are recorded as `UNAVAILABLE` independently from functional test results.

### Independent SQL-loss review

Two real SQLite native regressions were reproduced before fixes. First, choosing SQL discard then cancelling the pending-transaction close removed the saved recovery checkpoint while the dirty tab remained open. Moving draft deletion to actual tab removal made the complete three-process suite pass. Second, SQL typed after an asynchronous rollback-close request was removed by the eventual Closed event. The close request now records the editor revision and keeps the dirty disconnected tab if subsequent edits occurred. These are production data-preservation defects, not additional feature requests. Clipboard row-copy fixture expectations also now distinguish NULL (`\\N`) from quoted empty TSV text (`""`); hosted results are tracked separately.

After correcting the fixture to use the normal `ElementInputHandler.replace_text_in_range` Change path, the asynchronous-close regression failed before the revision guard and passed afterward. The complete local native suite passed both preservation regressions. The current-run continuous-input disk check observed request activity at 5.163 s and persisted SQL at 5.427 s, with a maximum input gap of 269 ms (24 inputs). It reads a unique run marker from SQLite, so an old checkpoint or a delayed UI `persisted_revision` notification cannot produce a false result. A host event-loop gap of one second makes this continuous-input test explicitly inconclusive; it does not silently count an idle-triggered checkpoint as the five-second guarantee.

### Hosted visual review and compact viewport follow-up

Commit `9b0e93f` passed the complete Windows native workflow. Own-process light/dark PNGs show the synthetic multiline JOIN/aggregate, real table explorer and real result rows; the fixed SQLite `Local file` label, single title bar, wrapped transaction buttons at 1044/900 px, and readable dark result headers were inspected. No desktop or unrelated application was captured. [Evidence run](https://github.com/goeo1066/db-workbench/actions/runs/47007881872).

The same run's macOS job passed connection/SQL/metadata/input checks but failed the new virtual-grid assertion with rows `0..1`, columns `0..0`. It is not a passing GUI acceptance result. Local 900×600 reproduction retained a 648×59 grid and passed the entire suite, so the hosted cause is not established by assuming a short display alone. Follow-up records actual window/viewport/grid bounds and an optional own-window failure PNG. The fixture now matches the product's 900×640 minimum and the result pane reserves 180 px, preserving a useful grid body as the editor shrinks.
