# DB Workbench platform validation

Do not infer desktop support from a library test or workflow file. Track each layer independently.

| Gate | macOS ARM64 | Windows x64 |
|---|---|---|
| GPUI native build | Pending UI agent evidence | NOT RUN |
| Hangul IME/edit/undo/selection | NOT RUN | NOT RUN |
| Actual DB query from GUI | NOT RUN | NOT RUN |
| Read-only virtualized grid responsiveness | NOT RUN | NOT RUN |
| OS credential store interaction | NOT RUN | NOT RUN |
| App bundle layout/manifest | Scripts authored; actual UI artifact pending | Scripts authored; actual artifact pending |
| Extracted package runtime JDBC smoke | Pending client artifact | NOT RUN |
| Clean host installation without Java | NOT RUN | NOT RUN |
| Signing/notarization | NOT RUN | NOT RUN |

The library's local macOS Java17 relocation/TLS smoke result is useful prerequisite evidence, but is not marked as a client GUI pass here.

`target/platform-evidence/<platform>.json` reports app layout, app inventory, archive extraction, and nested runtime checks. Until specifically executed elsewhere, the report deliberately retains:

- `native_gui_launch: not_run`
- `ime_and_interaction: not_run`
- `clean_machine_install: not_run`
- `signing: unsigned developer artifact`

Before release, attach exact native runner URLs, source SHAs, package SHA-256, device/OS/GPU/display scaling, and the explicit UI acceptance checklist from the product plan. Missing platform access must remain visible rather than being relabelled as a successful test.

A GPUI dependency trial found a toolchain mismatch: selected gpui-pre-macros0.3.15 uses `trim_prefix`, which failed under local Rust1.98.1. The native CI therefore pins Rust1.100.0. This is a concrete correction to the initial upstream documentation-based toolchain assumption; native compile results must still verify it.

## Verified JDBC input for downstream native CI

The client native workflow pins library commit
`3d1392a7cb98e174ba91c42267fedce4bdc77b9e`, which passed both native targets in
[run46935225583](https://github.com/goeo1066/jdbc-for-rust/actions/runs/46935225583).
Cargo's immutable git revision must match this workflow input before running the
client release gate. This is library/runtime evidence, not proof of GUI, IME,
credential-store or client packaging completion. Windows Unicode runtime installs
remain explicitly unsupported; the fresh ASCII/space installation passes.
