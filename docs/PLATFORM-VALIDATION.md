# DB Workbench platform validation

## Current developer preview

The release workflow builds macOS ARM64 and Windows x64 archives and verifies their inventory, exact application version and bundled JDBC revision. The macOS app uses an ad hoc signature with strict verification after extraction. Developer ID, Apple notarization and a Windows publisher signature remain outstanding. Each public release links to the native jobs that produced its files. [Developer preview releases](https://github.com/goeo1066/db-workbench/releases)

Both platforms exercised the real worksheet, driver JAR and result grid. Fresh processes recovered the recorded SQL after five hours on a local Mac and four hours each on hosted Mac and Windows runners. Physical Korean IME candidate selection and high-DPI display transitions still need manual testing. [Native UI results](UI-VALIDATION.md) · [Endurance evidence](STABILITY.md)

## Earlier package baseline

Package acceptance passed on both targets at client `e9d863b` with immutable JDBC
`3d1392a7cb98e174ba91c42267fedce4bdc77b9e`:
[run46935515771](https://github.com/goeo1066/db-workbench/actions/runs/46935515771).
macOS job143656027718 and Windows job143656027816 are both successful.

| Gate | macOS ARM64 | Windows x64 |
|---|---|---|
| GPUI native release build and version command | PASS | PASS |
| Core tests including concurrent Korean state path | PASS,22 integration tests | PASS,22 integration tests |
| Actual PostgreSQL actor test | PASS | PASS |
| OS credential store round-trip | PASS, explicitly executed ignored test | PASS, explicitly executed ignored test |
| App bundle layout/manifest/archive inventory | PASS | PASS |
| Extracted package runtime JDBC smoke, no system Java PATH | PASS | PASS |
| Full Unicode runtime relocation | PASS | UNSUPPORTED observed Java17 DLL lookup failure |
| Fresh ASCII application folder with spaces | Covered by Unicode+space relocation | PASS |
| Hangul IME, GUI query/grid interaction | Separate UI acceptance | Separate UI acceptance |
| Clean host installation without Java | NOT RUN | NOT RUN |
| Signing/notarization | NOT RUN | NOT RUN |

UI evidence is maintained in [UI-VALIDATION.md](UI-VALIDATION.md). This earlier package
workflow did not launch the interactive GUI and must not be used as IME/GPU
acceptance. The credential-store test was not merely listed as ignored: the
workflow executes it separately and checks the actual result.

`target/platform-evidence/<platform>.json` reports app layout, app inventory, archive extraction, and nested runtime checks. Until specifically executed elsewhere, the report deliberately retains:

- `native_gui_launch: not_run`
- `ime_and_interaction: not_run`
- `clean_machine_install: not_run`
- `signing: unsigned developer artifact`

Before release, attach exact native runner URLs, source SHAs, package SHA-256, device/OS/GPU/display scaling, and the explicit UI acceptance checklist from the product plan. Missing platform access must remain visible rather than being relabelled as a successful test.

A GPUI dependency trial found a toolchain mismatch: selected gpui-pre-macros0.3.15 uses `trim_prefix`, which failed under local Rust1.98.1. The native CI therefore pins Rust1.100.0. This is a concrete correction to the initial upstream documentation-based toolchain assumption; both native compile jobs above verified the corrected toolchain.

## JDBC revision used in the earlier baseline

This baseline pinned library commit
`3d1392a7cb98e174ba91c42267fedce4bdc77b9e`, which passed both native targets in
[run46935225583](https://github.com/goeo1066/jdbc-for-rust/actions/runs/46935225583).
Cargo's immutable git revision must match this workflow input before running the
client release gate. This is library/runtime evidence, not proof of GUI, IME,
credential-store or client packaging completion. Windows Unicode runtime installs
remain explicitly unsupported; the fresh ASCII/space installation passes.

The dedicated `codex/feature/hosted-stability` branch invokes the sustained worksheet workflow through the registered native CI entry point. Its two optimized four-hour jobs replace the ordinary package jobs for that branch. The same workload can be dispatched manually. The result records elapsed time, input checks, query pages, process memory and recovery in a fresh process.
