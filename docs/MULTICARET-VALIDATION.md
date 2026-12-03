# IDE-MC native editing validation

Scope: [worksheet editing plan](WORKSHEET-EDITING-PLAN.ko.md), IDE-MC. This record
covers the local macOS ARM64 implementation; it is not a claim that every item in
IDE-MC acceptance has passed on both platforms.

## Implementation and dependency boundary

SQL editors opt into a native gpui-base editing policy. Other forms, password
inputs, inspectors and table controls retain their existing behavior. The native
editor owns text, selections, history, marked text, layout and rendering. The app
adds an occurrence action (macOS Ctrl+G / Windows Alt+J), command-search help, a
multi-selection Execute guard and excludes active IME preedit from recovery
checkpoints. Option/Alt+Shift+Click toggles a caret; Esc leaves the primary caret.
Newly added targets become primary. Edits merge overlapping ranges and preserve
UTF-8/UTF-16 boundaries through the upstream text engine.

The published gpui-base 0.12.0 did not expose selection count and used different
mouse, multiline-paste and IME policies. Its source is retained under
`vendor/gpui-base`; [patch provenance](../vendor/gpui-base/PATCHES.md) identifies
upstream revision, Apache-2.0 license and changed source files. The Cargo patch is
local to this application. Packaging now includes vendored license and patch
provenance, instead of excluding all path dependencies.

## Local results, 2026-12-03

Rust 1.100 toolchain, macOS ARM64, native GPUI window, unoptimized dev build with
debug information disabled. `cargo check -p db-gpui`, native-workflow compile,
`cargo clippy -p db-gpui --test native_workflow --features ui-integration-tests --
-D warnings`, formatting and both target license collectors passed.

The normal native suite includes `multicaret` in its own state subdirectory after
storage, real SQLite/JVM execution, recovery/restart and theme phases. The entire
local suite passed, including existing grid focus/navigation, execute selection,
transaction rollback/close, SQL save/conflict and crash-recovery regressions.

The additional production-editor fixtures passed:

- Native next-occurrence shortcut, three selections, two consecutive Unicode
  insertions, one Undo per input action, Redo and Esc.
- Multi-selection Execute reports that one cursor is required and creates no
  worker; marked text also blocks execution through the existing composition guard.
- Native `setMarkedText` progression `ㅎ → 하 → 한 → 한글` at differently sized
  selections, both `unmarkText` and `insertText` confirmation paths, and exact
  Undo/Redo. Secondary targets remain untouched during preedit.
- Canceling composition restores selected original text; it leaves no destructive
  undo entry. Overlapping/reversed selections and duplicate carets edit once.
- Native Korean `insertText(range)` preceding-character rewrites preserve all
  targets and the primary caret. History replay is excluded from this input hook.
- Emoji deletion preserves adjacent CRLF. Native mouse events at measured editor
  coordinates toggle an additional caret with Option+Shift+Click.
- 10,000-line documents, 1/10/100 carets, 20 native input events each: exact inserted
  character counts and stable selection counts, with no missing input.

| Carets | Native input-handler p95 (20 samples) |
|---|---:|
| 1 | 2.678 ms |
| 10 | 3.425 ms |
| 100 | 11.794 ms |

These are diagnostic debug-build handler timings, not OS-input-to-frame latency.
They exclude rendering, concurrent query fetch and RSS. The unmodified baseline
comparison required by the plan has not been run.

## Remaining acceptance

Windows execution and hosted clipboard checks are pending integration CI. The
standard suite automatically exercises the whole multiline clipboard payload at
each caret when `GITHUB_ACTIONS=true`; local runs neither read nor write the user
clipboard. Physical Korean OS IME and candidate-window behavior on both systems
remain unverified. The follow-up below completes local concurrent-fetch handler/RSS
and multicaret-specific forced-exit recovery checks. Synthetic native input
protocol remains distinct from physical OS IME and display-latency evidence.

Standalone invocation: build `native_workflow` with `ui-integration-tests`, set
`DB_WORKBENCH_STATE_DIR` to a fresh absolute directory, run `--phase multicaret`.
This phase needs no JDBC driver or credentials. Running the complete suite also
requires the existing Java, worker and SQLite fixture environment variables.

## Follow-up: completed checkpoint, concurrent reads and reference timing

A separate local audit on 2026-12-03 used the same product revision `2ca1800`
with additional test-only phases. [Machine-readable evidence](evidence/native-multicaret-audit.json)
records the toolchain, exact expected SQL digest and measured results.

- **Crash recovery passed:** 10 carets edited synthetic SQL comments during real
  SQLite queries. The fixture first compared the entire final text with the
  actual SQLite recovery record, then published a readiness marker. An external
  controller sent **SIGKILL** to that test-app PID (exit `-9`), without UI close
  handlers. A new app process restored the exact expected SQL in a dirty,
  disconnected tab. No query was automatically rerun.
- **Concurrent reads passed:** 30 seconds, eight real 2-million-row recursive
  queries with sorting, eight additional result pages, 607 native input events
  at ten carets. Sixty-nine input events occurred while the worksheet reported
  DB work in progress. Every event was checked against independently maintained
  expected text; zero omissions or reordering. Handler p95 was **3.774 ms**.
- **Single-caret reference passed:** eight alternating policy-off/on trials on
  the same rendered editor, document, window and build; 10,000 lines, 200 measured
  events per mode after warmup. Native-handler p95 was **2.446 ms** with the
  worksheet policy disabled and **2.457 ms** enabled: **1.0045×**, below 1.2×.
  This isolates the new policy's overhead; it is not a comparison against a
  separately built historical, unmodified dependency binary.
- **RSS observed:** external `ps` sampled only this fixture and its Java child,
  133 samples. Peak app RSS **123.9 MiB**, JVM **102.4 MiB**, combined **226.3 MiB**.
  At five seconds the app/JVM were about 122.2/63.4 MiB; just before termination,
  123.9/102.4 MiB. This short run records heap growth and a peak; it does not
  establish a long-running leak rate or input-to-frame responsiveness.

Optional phase contracts (not part of the standard suite):

- `--phase multicaret-reference`: fresh absolute `DB_WORKBENCH_STATE_DIR`;
  writes `multicaret-reference.json` and exits after the comparison.
- `--phase multicaret-soak`: fresh absolute state directory plus the suite's
  Java/worker/SQLite JAR variables. Writes `multicaret-soak.json`, `mc-expected.sql`
  and **`multicaret-kill-ready` only after disk verification**. It then deliberately
  waits for an external controller to kill that process; do not wait for normal
  completion or add this phase to the standard runner without a kill controller.
- `--phase multicaret-restore`: the same state directory after the killed process
  exits; verifies exact restored text and no automatic connection.

Physical OS IME, Windows execution, hosted clipboard, historical-binary baseline,
long-duration memory behavior and display latency remain separate open checks.
