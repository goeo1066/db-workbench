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

Windows execution and hosted clipboard checks were pending at the original local
audit. They subsequently **passed on both operating systems** in candidate
[`f1e55bf` integration CI](https://github.com/goeo1066/db-workbench/actions/runs/47086842281):
[Windows](https://github.com/goeo1066/db-workbench/actions/runs/47086842281/job/144185322207),
[macOS](https://github.com/goeo1066/db-workbench/actions/runs/47086842281/job/144185322737).
Both logs contain `PASS IDE-MC hosted clipboard whole-payload broadcast` and the
complete native actions/Unicode/marked-text/Undo/Redo pass marker. The standard
suite exercises the whole multiline clipboard payload at each caret only when
`GITHUB_ACTIONS=true`; local runs neither read nor write the user clipboard. Physical Korean OS IME and candidate-window behavior on both systems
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

Physical OS IME, historical-binary baseline, long-duration memory behavior and
display latency remain separate open checks. Windows native execution and hosted
clipboard coverage are now complete as linked above.


## Release-profile follow-up

The candidate integration run above used the **unoptimized fixture**, whose
1/10/100-caret p95 values were 3.384/5.233/**21.418 ms** on macOS and
2.918/5.756/**30.222 ms** on Windows. Both 100-caret debug measurements exceeded
the design's 16 ms handler target. Passing functionality did not make those
performance measurements pass.

The dedicated `--phase multicaret-release-performance` uses `cargo --release`
with the same production source as installation candidate
`f1e55bfd509e0995045b4ee54503f5f4a41d67ff`. Changes in the benchmark branch are
limited to test support, scripts, CI and evidence; app/core/vendor sources,
`Cargo.toml` and `Cargo.lock` are unchanged. No product optimization was made to
obtain the release numbers.

Each 1/10/100-caret case starts with 10,000 SQL lines. Four trials of 55 native
text-input operations use varying ASCII, Korean and emoji fragments; the first
five operations per trial warm up the editor, leaving 200 measured operations.
The independently reconstructed **entire text and selection count are checked
after every operation**, including warmup. The event loop runs between inputs.
Timing surrounds only `ElementInputHandler::replace_text_in_range`; validation,
OS IME and frame completion are excluded. This is not a direct optimization
speedup calculation against the earlier 20-sample ASCII-only debug diagnostic.

The existing one-caret policy-off/on reference runs in the **same release binary**
with eight alternating trials, 200 measured samples per mode, and an exact final
text comparison. Its acceptance remains ≤1.2×. This is a same-component policy
comparison, not a historical dependency binary or another product.

Reproduce locally with `python scripts/check_multicaret_release.py`; this builds
the release fixture, opens only its synthetic window, uses a fresh temporary
state directory, and writes JSON/log evidence under
`target/multicaret-release-evidence`. No JDBC endpoint, credentials, user
clipboard or physical IME setting is used. The feature-only/dispatch workflow
`multicaret-release.yml` runs the same command on macOS ARM64 and Windows x64.

Local macOS ARM64 committed-fixture run (`14b21d3`) passed: 1/10/100-caret p95
**2.924/3.119/3.802 ms**, policy-off/on **2.478/2.480 ms**, ratio **1.000807×**.
[Local JSON evidence](evidence/multicaret-release-local.json). The initial local
warmup run of the same fixture implementation measured 2.993/3.597/4.890 ms and
1.002417×; it also passed. These results describe the measured machine/workload,
not a universal 16 ms guarantee.

### Hosted results: both release targets passed

Fixture revision **`14b21d3aae42aff821f5819bce87b4629a747b65`**, production source
identical to **`f1e55bfd509e0995045b4ee54503f5f4a41d67ff`**.
[Complete workflow](https://github.com/goeo1066/db-workbench/actions/runs/47090978197)
completed successfully on 2026-12-03. Each job uploaded its raw native log,
release-build log, measurements, reference comparison and provenance artifact.

| Release host | 1 caret p95 | 10 carets p95 | 100 carets p95 | Policy off / on p95 | Ratio |
|---|---:|---:|---:|---:|---:|
| macOS 15 ARM64 | 4.148 ms | 4.955 ms | 9.366 ms | 2.994 / 3.107 ms | 1.037742× |
| Windows Server 2025 x64 | 3.503 ms | 3.689 ms | 8.138 ms | 2.562 / 2.536 ms | 0.989852× |

- [macOS actual output](https://github.com/goeo1066/db-workbench/actions/runs/47090978197/job/144199523505),
  [extracted JSON](evidence/multicaret-release-macos.json).
- [Windows actual output](https://github.com/goeo1066/db-workbench/actions/runs/47090978197/job/144199523948),
  [extracted JSON](evidence/multicaret-release-windows.json).
- All six size cases passed the 16 ms p95 target and exact text/order/selection
  assertions. Both policy comparisons passed the 1.2× threshold.
- Individual maxima remain visible in JSON: macOS 1/10/100 carets reached
  **8.402/17.324/44.310 ms**; Windows reached **4.688/4.024/9.063 ms**.
  A p95 pass does **not** promise every event finishes within one 16 ms frame.
- These release results do not erase the earlier debug target misses. Neither
  run certifies physical Korean IME, display latency, concurrent database/RSS
  behavior on both hosts, or a historical binary comparison. Separate existing
  functional and local concurrent-query/forced-exit evidence remains applicable
  only to its stated scope.

Verification of this test-only change: `cargo fmt --all --check`, native fixture
clippy with `-D warnings`, Python syntax compilation, local release window run,
and both hosted release window runs passed. No additional product optimization
or packaging/interface change was necessary.
