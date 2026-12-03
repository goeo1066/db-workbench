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
clipboard. Physical Korean OS IME and candidate-window behavior on both systems,
concurrent fetch input latency/RSS and a multicaret-specific forced-exit recovery
fixture remain unverified. Synthetic native input protocol is reported separately
from those checks. Existing single-editor forced-exit recovery passed the suite.

Standalone invocation: build `native_workflow` with `ui-integration-tests`, set
`DB_WORKBENCH_STATE_DIR` to a fresh absolute directory, run `--phase multicaret`.
This phase needs no JDBC driver or credentials. Running the complete suite also
requires the existing Java, worker and SQLite fixture environment variables.
