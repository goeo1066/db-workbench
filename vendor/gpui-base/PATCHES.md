# DB Workbench worksheet compatibility patch

Source: crates.io `gpui-base` 0.12.0, https://crates.io/crates/gpui-base/0.12.0.
Upstream repository: https://github.com/longbridge/gpui-kit . Published VCS revision:
`7fa360ad951364126c9d76b4842e2765b054c19f`, path `crates/base`.
The published source snapshot, manifest, README, LICENSE-APACHE and upstream tests
are retained. This is Apache-2.0 third-party code; the application's MIT license
does not replace its license.

Local changes are confined to `src/input/base/state.rs` and the new
`src/input/base/worksheet_multicaret.rs`. The latter is included in the state
module to keep the existing private history and native text engine authoritative.

- Opt-in `worksheet_multicaret(true)` on SQL editors only; default behavior unchanged.
- Read-only selection count/ranges for execution guard and native acceptance.
- Exact next-occurrence selection with wrap and overlap exclusion.
- Option/Alt+Shift+Click adds/removes a caret rather than starting a rectangle.
- Paste broadcasts the whole payload, even when line and cursor counts match.
- One multi-caret input action is an atomic undo transaction.
- Native marked text retains secondary targets, confirms them within the same
  history transaction and restores selected original text on cancellation.
- Native preceding-character rewrites used by Korean IME broadcast only across
  matching source text at each caret.

`crates/db-gpui/tests/support/multicaret.rs` tests production editor/action paths.
Native protocol tests are not evidence of real OS candidate-window behavior.
