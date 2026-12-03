# DB Workbench

<img src="assets/app-icon-titlebar.png" alt="DB Workbench application icon" width="48" height="48">

DB Workbench is a native desktop SQL client written in Rust. Each worksheet owns a JDBC session in a separate Java process. Open two tabs to work with independent transactions. The sidebar shows connections and database objects, and the result grid loads data a page at a time.

[한국어 사용 안내](docs/QUICKSTART.ko.md) · [주요 DB 클라이언트 4종 기능 비교](docs/CLIENT-COMPARISON.ko.md) · [기능별 검수 결과](docs/04-acceptance-review.md) · [워크시트 편집 기능과 검수 기준](docs/WORKSHEET-EDITING-PLAN.ko.md)

![A SQLite worksheet and its result grid on Windows in dark mode](docs/screenshots/windows-dark.png)

The worksheet shows a real SQLite aggregate over sample orders. [macOS light appearance](docs/screenshots/macos-light.png)

## Install the developer preview

Choose the Windows x64 MSI installer or the portable archive for your operating system from [Releases](https://github.com/goeo1066/db-workbench/releases). On Apple Silicon, move the extracted app to Applications. The MSI installs the app under Program Files and creates a Start menu shortcut. For the Windows portable ZIP, extract the app to an ASCII path such as `C:\Apps\DBWorkbench`. The bundled Java 17 launcher requires this for the installation directory. The macOS preview is ad hoc sealed and lacks Apple notarization. The Windows preview has no publisher signature. Database files, profiles and driver JARs can use Unicode paths.

## Try a worksheet

1. Open the app and choose **New connection**. Pick **SQLite** for a local worksheet, or **PostgreSQL** for a server.
2. Register a local driver once under **Connections → Drivers… → Register driver**, then choose the DBMS in the connection form to use its default. You can keep named versions side by side. For SQLite, use the official [Xerial driver](https://github.com/xerial/sqlite-jdbc/releases), class `org.sqlite.JDBC`, and URL `jdbc:sqlite::memory:`. For PostgreSQL, use [pgJDBC](https://jdbc.postgresql.org/download/), class `org.postgresql.Driver`, and your database host. The packaged app includes its Java runtime.
3. Test and save the connection. Connect the worksheet and enter `SELECT 1 AS answer`. Press **⌘ Enter** on macOS or **Ctrl Enter** on Windows. Select a single statement when the editor contains several.
4. For a persistent local database use an absolute SQLite file path. An in-memory database lasts for one connection. Refresh the explorer after creating a table. Use **Fetch next** to read another page of a query.

In a basic Oracle Thin connection, choose **Service name** for a service such as `FREEPDB1`, or **SID** for a TCP instance address such as `jdbc:oracle:thin:@localhost:1521:FREE`. Register your Oracle JDBC driver JAR. TCPS connections use the service name. Consult the [driver compatibility report](https://github.com/goeo1066/jdbc-for-rust/blob/develop/docs/COMPATIBILITY.md) for tested combinations.

## Work with connections

- **Transactions.** Transactional worksheets start in manual mode. Commit makes pending changes visible to other sessions. Rollback discards them. The Auto setting applies only to the current session. Drivers without transactions display Auto only. Check the tab's transaction state before disconnecting. Following a broken connection, verify the outcome of a write on the server.
- **Multi-caret SQL editing.** Add a caret with Option/Alt+Shift+Click. Select the next occurrence with Ctrl+G on macOS or Alt+J on Windows. Undo reverses one edit across the selections. Esc returns to one caret so you can execute a statement.
- **Table data.** Choose **Open data** on a table with a verified primary key. Double-click an editable cell or press F2, keep the draft, then choose **Apply**. The change stays pending in the worksheet transaction until you choose **Commit**. A failed batch rolls back to its savepoint and keeps earlier worksheet changes.
- **Oracle routine results.** Choose **Call routine…**, enter the signature and review it before running. Each returned SYS_REFCURSOR has its own result tab. Next page reads that cursor without repeating the call.
- **Credentials.** Password storage defaults to the current connection. You can retain a password until exit or store it in macOS Keychain or Windows Credential Manager. Moving the same driver JAR preserves the saved login. Changing the connection target or replacing the driver binary requires credentials for the new configuration.
- **SQL files and recovery.** Save a worksheet with **⌘ S** or **Ctrl S**. The recovery option in Settings retains local plaintext SQL drafts after an interruption. It starts disabled. Turning it off removes saved drafts from the application's recovery list. A restored worksheet opens disconnected.
- **Appearance and shortcuts.** Select System, Light or Dark in Settings. Find Action opens with **⌘ ⇧ A** or **Ctrl Shift A**. The same action registry supplies customizable shortcuts and menu bindings.

Use a JAR from a source you trust. Register companion JARs together when your driver needs them. Profiles record the selected files' SHA-256 digests. A changed file requires registration again.

## Build from source

Install the Rust toolchain selected by `rust-toolchain.toml` and the native build tools for your OS. The supported build targets are Apple Silicon macOS and x64 Windows. Run:

```sh
cargo build --locked --release -p db-gpui
```

The executable discovers its Java and worker resources relative to the installed application. To run an unpackaged development build, set **both** `DB_WORKBENCH_JAVA` (absolute path to the Java executable) and `DB_WORKBENCH_WORKER` (absolute path to the built JDBC worker JAR). Build the worker using the pinned library revision in `Cargo.toml`. For an isolated profile directory set `DB_WORKBENCH_STATE_DIR` to an absolute path.

See [native packaging](docs/PACKAGING.md) for assembly and package verification, [native UI validation](docs/UI-VALIDATION.md) for exercised interactions, and [contributing](CONTRIBUTING.md) for Gitflow.

## Design and acceptance

[Goals and tests](docs/01-goals-and-tests.md) · [Detailed product specification](docs/02-product-spec.md) · [DataGrip, DBeaver, SQL Developer and Postico design references](docs/03-reference-review.md)

MIT license. JDBC drivers remain subject to their respective licenses.

The [worksheet endurance report](docs/STABILITY.md) covers five hours of local Apple Silicon input and four hours each on hosted macOS and Windows. It includes exact recovery, input timing and separate native/JVM memory measurements.
