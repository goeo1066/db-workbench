# DB Workbench native packages

The macOS developer preview uses an ad hoc bundle signature. The Windows x64 MSI and portable executable have no publisher certificate. Neither package has a production signing identity. The evidence records separate results for package integrity, native worksheets and OS input.

## Layout and runtime discovery contract

```text
macOS:
DB Workbench.app/
  Contents/MacOS/db-workbench
  Contents/Info.plist
  Contents/Resources/DBWorkbench.icns
  Contents/Resources/runtime/bin/java
  Contents/Resources/worker/jdbc-worker.jar
  Contents/Resources/worker/lib/gson-<version>.jar
  Contents/Resources/licenses/
  Contents/Resources/manifest.json
app-manifest.json  (beside the .app in the ZIP)

Windows:
DBWorkbench/
  db-workbench.exe
  runtime/bin/java.exe
  worker/jdbc-worker.jar
  worker/lib/gson-<version>.jar
  licenses/
  manifest.json
  app-manifest.json
```

`current_exe()` is the discovery anchor. On macOS use the executable's parent `../Resources`; on Windows use its parent directory. Never use the launch working directory or silently fall back to a system Java installation. The bundled library smoke executable in `bin/` is retained for package verification.

The stable application identifier is `com.goeo.db-workbench`. Initial macOS minimum is 15.0, matching the selected GPUI Kit candidate. The binary targets are macOS ARM64 and Windows x64 MSVC; packaging runs on each native host.

## Building

Build the `jdbc-for-rust` sibling repository first using its explicit worker/JRE packaging workflow. The runtime package contains a pinned, checksum-verified Java17 jlink image, Gson, legal notices, and the Rust `jdbc-smoke` binary. The client copies this exact runtime package rather than independently reconstructing its Java dependency versions.

```sh
cargo build --locked --release -p db-gpui
python scripts/package_app.py \
  --binary target/release/db-workbench \
  --runtime-bundle ../jdbc-for-rust/target/packages/macos-aarch64 \
  --output target/packages/macos-aarch64
```

On Windows use `target/release/db-workbench.exe` and the `windows-x86_64` runtime. Existing output directories are rejected instead of overwritten. Mutable profiles, SQL drafts, and credentials never go into the installed application directory.

## Validation

```sh
python scripts/verify_app.py 'target/packages/macos-aarch64/DB Workbench.app' \
  --library-repo ../jdbc-for-rust \
  --report target/platform-evidence/app.json
```

A real test database and `JDBC_TEST_URL`, `JDBC_TEST_USER`, `JDBC_TEST_PASSWORD`, `JDBC_TEST_DRIVER_JAR` environment inputs are required. Credentials are test-only and are not inserted into the package or manifest.

The verifier checks all app file hashes, executable/Info.plist consistency, then independently verifies the copied runtime's original manifest. It executes the Rust JDBC smoke in a Unicode/space path, unrelated cwd, and environment without system Java access. This establishes the packaged JDBC dependency path, **not that a user can edit SQL or interact with the GUI**.

Native CI invokes `jdbc-for-rust/scripts/ci_native.py` with this project's `verify_native.py` as its downstream command. The library's disposable TLS PostgreSQL cluster remains alive during client tests. Client verification builds all workspace targets, packages the release UI executable and extracts its ZIP. The executable reports the full Cargo workspace version. Two native GUI scenarios use the extracted Java and worker. SQLite covers editor input, result-grid interaction, recovery and theme restoration. PostgreSQL covers authentication, two independent transactions, cancellation and reconnection state. The prerelease publisher checks the app version and source commit inside both ZIP files against the tag before publication. No scheduled workflows are configured.

Cargo and the native workflows pin the library to an immutable Git commit. Each application manifest records both the application source commit and the runtime package source commit.

## Distribution readiness

macOS packages normalize application resource permissions for shared installation, seal the completed bundle ad hoc and run `codesign --verify --deep --strict` before and after ZIP extraction. The Mac ZIP includes a detached inventory beside the app. It covers the final executable, CodeResources and each bundled runtime file. Separately, general public distribution still requires a Developer ID identity, hardened-runtime review and Apple notarization. The Windows job installs, upgrades and removes the MSI on a disposable runner, then records the installer hash and source revision. Windows publisher signing remains a separate distribution step.

The [GPUI Kit packaging guide](https://gpui-kit.com/docs/packaging/) distinguishes executables, bundles, installers, and signing. Its native build advice informed this layout; application identity, runtime dependency files, and acceptance tests remain this project's responsibility.

## Dependency attribution

Packaging uses the locked Cargo graph for the host target and gathers the dependency versions, license expressions, source locations, and included license or notice files. The app contains this inventory in `licenses/rust-components`. Build and run packaging with the same toolchain and Cargo cache. A missing locked source is a packaging error. The JDBC worker and Java runtime keep their separate license directories. User-selected database drivers stay outside the application archive.

### Windows alpha installation folder

The pinned Java17 launcher has a verified Unicode executable-path limitation on
Windows. Extract the application to an ASCII folder such as
`C:\Apps\DBWorkbench`; spaces in the folder are supported. Move only the
application folder. The Windows account name, database files, JDBC driver JARs,
and local application state may keep their Unicode names. Database and driver
paths are tested separately from the Java executable location.

The library refuses a non-ASCII Java executable location before opening a DB
connection and provides the relocation instruction. Its native package test
records Unicode runtime launch as `unsupported_observed_failure`, separately
from the required successful ASCII/space installation and actual TLS query.
macOS continues to require successful full Unicode relocation. A wide-aware
jpackage worker launcher remains future design work because its JVM/app argument
contract differs from the current configurable `java -jar` process.

## Application artwork

The original [application artwork](../assets/app-icon.png) shows a cyan database stack and an ivory SQL caret on a blue square. On macOS, run `python3 scripts/build_icons.py` to regenerate the multi-resolution ICNS and ICO files from this source. The macOS bundle identifies its ICNS in Info.plist. The Windows binary embeds the icon group as resource 101. Native package verification reads the bundled icon on macOS and queries the executable through the Windows Shell API on Windows.

## Windows Installer

The x64 MSI packages the same verified files as the portable ZIP and installs a Start menu shortcut. WiX 3.14 supplies `candle.exe` and `light.exe` on the Windows build host. After portable package verification, run `python scripts/windows_msi.py target/packages/windows-x86_64/DBWorkbench target/packages/windows-x86_64/db-workbench-windows-x86_64.msi`. Increment the numeric MSI ProductVersion in Cargo workspace metadata for each new installer release. Keep the UpgradeCode constant so Windows can replace an older installation. User profiles, worksheets and OS credentials live outside the MSI payload.

The worksheet development build is `0.1.0-alpha.7`, with MSI ProductVersion
`0.1.7`. Its interactive upgrade fixture installs the published
[alpha.6 MSI](https://github.com/goeo1066/db-workbench/releases/tag/v0.1.0-alpha.6)
first, then upgrades to the development payload. The frozen baseline is
`0.1.0-alpha.6` / MSI `0.1.6`, SHA256
`38580d28ff3ed87bd4dec7283a95ee45778907fac7d0b11ac8b174246450a500`.
On 2026-12-03, the downloaded 41,574,565-byte MSI matched both the release asset
API digest and its published `SHA256SUMS`. The fetch script checks cached and new
bytes against this hash and skips the baseline when the current MSI version is
not newer. Wrong bytes fail without overwriting an existing cache.

The installer still uses the same UpgradeCode, per-machine installation, Start
menu shortcut, portable payload and interactive Welcome/Ready/Progress/Finish
flow. The separate alpha.5 application-data migration fixture remains the schema
upgrade reference. Updating these version fields does not publish a release;
alpha.6-to-alpha.7 install/upgrade/uninstall and interactive Finish behavior must
still pass on the Windows runner for the final candidate.

This developer preview uses an unsigned MSI. Public publisher identification requires an Authenticode signing identity. A managed Windows installation may apply its own application-control policy. [Microsoft Windows Installer signing guidance](https://learn.microsoft.com/windows/win32/msi/authoring-a-fully-verified-signed-installation)


### Worksheet editor attribution

The alpha.7 application builds a modified copy of gpui-base 0.12.0. The vendored tree records the upstream revision and identifies the two changed source files. The macOS arm64 and Windows x64 license inventories each include `LICENSE-APACHE` and `PATCHES.md` under the gpui-base entry. The SQLite, PostgreSQL and Oracle test drivers remain external to the distribution. [Patch record](../vendor/gpui-base/PATCHES.md) · [Apache License 2.0 redistribution terms](https://www.apache.org/licenses/LICENSE-2.0#redistribution)
