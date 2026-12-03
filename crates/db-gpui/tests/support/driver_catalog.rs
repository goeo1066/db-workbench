// Shared-manager acceptance. All JAR removals and OS entries are fixture-owned.
const CATALOG_PROFILE_PREFIX: &str = "Driver catalog synthetic ";
fn catalog_profiles() -> Result<Vec<Profile>, String> {
    let profiles = Store::open_default()
        .and_then(|s| s.profiles())
        .map_err(|e| e.to_string())?;
    require(
        profiles
            .iter()
            .all(|p| p.name.starts_with(CATALOG_PROFILE_PREFIX)),
        "Unexpected profile in catalog fixture",
    )?;
    Ok(profiles)
}
fn cleanup_catalog() -> Result<(), String> {
    let profiles = catalog_profiles()?;
    let ledger = stability_directory()?.join("catalog-credential-keys.txt");
    if ledger.is_file() {
        for key in std::fs::read_to_string(ledger)
            .map_err(|e| e.to_string())?
            .lines()
        {
            require(
                profiles
                    .iter()
                    .any(|p| key.starts_with(&format!("{}:", p.id))),
                "Unexpected synthetic cleanup key",
            )?;
            core::SecretStore::delete(&NativeSecrets, key).map_err(|e| e.to_string())?;
        }
    }
    for profile in profiles {
        core::SecretStore::delete(&NativeSecrets, &profile.credential_key())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn catalog_relocated_path() -> Result<PathBuf, String> {
    Ok(stability_directory()?
        .join("공유 JDBC drivers")
        .join("PostgreSQL 복사본.jar"))
}
async fn catalog_connect_profile(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    profile: &Profile,
) -> Result<(), String> {
    h.update(cx, |view, _, _| {
        view.selected_profile = Some(profile.id.clone())
    })?;
    h.action(cx, NewQuery).await?;
    automatic_remembered_connect(h, cx).await?;
    h.sql(cx, "SELECT current_user::text").await?;
    require(
        h.rows(cx)? == vec![vec![jdbc::Value::Text(profile.username.clone())]],
        "Catalog profile authenticated as another database account",
    )?;
    disconnected_fixture(h, cx).await
}

fn catalog_record_keys(profiles: &[Profile]) -> Result<(), String> {
    std::fs::write(
        stability_directory()?.join("catalog-credential-keys.txt"),
        profiles
            .iter()
            .map(Profile::credential_key)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .map_err(|e| e.to_string())
}
async fn catalog_register_driver(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    name: &str,
    dbms: &str,
    class: &str,
    path: &std::path::Path,
    default: bool,
) -> Result<core::DriverDefinition, String> {
    h.action(cx, ShowDrivers).await?;
    h.wait(cx, "driver manager loaded", |v, _| {
        v.show_drivers && !v.driver_loading
    })
    .await?;
    h.update(cx, |v, window, cx| {
        v.edit_driver(None, window, cx);
        let f = v.driver_form.as_mut().unwrap();
        f.name.update(cx, |i, cx| i.set_value(name, window, cx));
        f.vendor.update(cx, |i, cx| i.set_value(dbms, window, cx));
        f.class.update(cx, |i, cx| i.set_value(class, window, cx));
        f.jars
            .update(cx, |i, cx| i.set_value(path.to_str().unwrap(), window, cx));
        f.is_default = default;
        v.save_driver(window, cx);
    })?;
    h.wait(cx, "offline driver registration", |v, _| {
        !v.driver_saving && v.drivers.iter().any(|d| d.name == name)
    })
    .await?;
    require(
        h.update(cx, |v, _, _| v.tabs.iter().all(|t| t.worker.is_none()))?,
        "Offline driver registration started a database session",
    )?;
    Store::open_default()
        .and_then(|s| s.drivers())
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|d| d.name == name)
        .ok_or("Driver registration missing".into())
}
async fn catalog_create_profile(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    label: &str,
    driver: &core::DriverDefinition,
    select: bool,
) -> Result<(), String> {
    let mut base = postgres_fixture_profile()?;
    let mut password = fixture_var("JDBC_TEST_PASSWORD")?;
    if label == "B" {
        match (
            std::env::var("JDBC_TEST_SECOND_USER"),
            std::env::var("JDBC_TEST_SECOND_PASSWORD"),
        ) {
            (Ok(user), Ok(secret)) => {
                require(user != base.username, "Second fixture account must differ")?;
                base.username = user;
                password = secret;
            }
            (Err(_), Err(_)) => {}
            _ => return Err("Supply both second-account fixture variables".into()),
        }
    }
    h.action(cx, NewConnection).await?;
    h.wait(cx, "new connection defaults loaded", |v, _| {
        !v.driver_loading
    })
    .await?;
    h.update(cx, |v, window, cx| {
        let f = v.form.as_mut().unwrap();
        if driver.dbms == "sqlite" {
            f.apply_example("jdbc:sqlite::memory:", "org.sqlite.JDBC", window, cx);
        } else {
            f.apply_example(&base.jdbc_url, "org.postgresql.Driver", window, cx);
        }
        v.apply_default_driver(window, cx);
        if select {
            v.select_driver(Some(driver.id.clone()), window, cx);
        }
    })?;
    require(
        h.update(cx, |v, _, _| {
            v.form.as_ref().unwrap().base.driver_id.as_deref() == Some(driver.id.as_str())
        })?,
        "New connection did not choose the per-DBMS default/selected driver",
    )?;
    h.update(cx, |v, window, cx| {
        let f = v.form.as_mut().unwrap();
        f.name.update(cx, |i, cx| {
            i.set_value(format!("{CATALOG_PROFILE_PREFIX}{label}"), window, cx)
        });
        if driver.dbms == "postgresql" {
            f.user
                .update(cx, |i, cx| i.set_value(&base.username, window, cx));
            f.root_cert.update(cx, |i, cx| {
                i.set_value(
                    base.public_properties.get("sslrootcert").unwrap(),
                    window,
                    cx,
                )
            });
            f.password
                .update(cx, |i, cx| i.set_value(&password, window, cx));
            f.secret_policy = SecretPolicy::OsStore;
        } else {
            f.secret_policy = SecretPolicy::Never;
        }
        v.save_connection(window, cx);
    })?;
    h.wait(cx, "shared-driver profile saved", |v, _| {
        !v.storage_busy && v.form.is_none()
    })
    .await?;
    Ok(())
}
async fn catalog_case(h: &NativeHarness, cx: &mut AsyncApp, phase: &str) -> Result<(), String> {
    if phase == "catalog-create" {
        require(
            catalog_profiles()?.is_empty(),
            "Catalog fixture requires empty state",
        )?;
        let main = catalog_register_driver(
            h,
            cx,
            "Fixture PostgreSQL default",
            "postgresql",
            "org.postgresql.Driver",
            &PathBuf::from(fixture_var("JDBC_TEST_DRIVER_JAR")?),
            true,
        )
        .await?;
        let alternate = catalog_register_driver(
            h,
            cx,
            "Fixture PostgreSQL alternate",
            "postgresql",
            "org.postgresql.Driver",
            &PathBuf::from(fixture_var("DB_WORKBENCH_CATALOG_ALTERNATE_JAR")?),
            false,
        )
        .await?;
        let sqlite = catalog_register_driver(
            h,
            cx,
            "Fixture SQLite default",
            "sqlite",
            "org.sqlite.JDBC",
            &PathBuf::from(fixture_var("DB_WORKBENCH_CATALOG_SQLITE_JAR")?),
            true,
        )
        .await?;
        let sqlite_alternate = catalog_register_driver(
            h,
            cx,
            "Fixture SQLite alternate",
            "sqlite",
            "org.sqlite.JDBC",
            &PathBuf::from(fixture_var("DB_WORKBENCH_CATALOG_SQLITE_JAR")?),
            false,
        )
        .await?;
        catalog_sqlite_picker(h, cx, &sqlite, &sqlite_alternate).await?;
        catalog_create_profile(h, cx, "A", &main, false).await?;
        catalog_create_profile(h, cx, "B", &main, false).await?;
        catalog_create_profile(h, cx, "alternate", &alternate, true).await?;
        catalog_create_profile(h, cx, "SQLite", &sqlite, false).await?;
        let profiles = catalog_profiles()?;
        require(profiles.len() == 4, "Catalog profile count differs")?;
        require(
            profiles
                .iter()
                .filter(|p| p.driver_id.as_deref() == Some(main.id.as_str()))
                .count()
                == 2,
            "Two profiles did not share one registered driver",
        )?;
        catalog_record_keys(&profiles)?;
        for p in profiles.iter().filter(|p| p.dbms() == "postgresql") {
            catalog_connect_profile(h, cx, p).await?;
        }
        println!(
            "PASS catalog-create: offline manager registration, per-DBMS defaults, two shared PostgreSQL profiles and explicit alternate authenticate with native OS secrets"
        );
    } else if phase == "catalog-relocate" {
        let before = catalog_profiles()?;
        let drivers = Store::open_default()
            .and_then(|s| s.drivers())
            .map_err(|e| e.to_string())?;
        let main = drivers
            .iter()
            .find(|d| d.name == "Fixture PostgreSQL default")
            .ok_or("Default driver missing")?;
        let active_profile = before
            .iter()
            .find(|p| p.name == format!("{CATALOG_PROFILE_PREFIX}A"))
            .ok_or("Shared profile A missing")?;
        h.update(cx, |v, _, _| {
            v.selected_profile = Some(active_profile.id.clone())
        })?;
        h.action(cx, NewQuery).await?;
        automatic_remembered_connect(h, cx).await?;
        h.sql(cx, "SELECT pg_backend_pid()").await?;
        let original_backend = h.rows(cx)?;
        let root = stability_directory()?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let original = &main.driver_jars[0].path;
        require(
            original == &root.join("private catalog original/postgresql.jar")
                && original.starts_with(&root),
            "Refusing to remove a non-fixture driver",
        )?;
        let destination = catalog_relocated_path()?;
        std::fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::copy(original, &destination).map_err(|e| e.to_string())?;
        require(
            core::DriverJar::register(&destination)
                .map_err(|e| e.to_string())?
                .sha256
                == main.driver_jars[0].sha256,
            "Relocation changed driver bytes",
        )?;
        let destination = destination.canonicalize().map_err(|e| e.to_string())?;
        h.action(cx, ShowDrivers).await?;
        h.wait(cx, "manager loaded for relocation", |v, _| {
            v.show_drivers && !v.driver_loading
        })
        .await?;
        h.update(cx, |v, window, cx| {
            v.edit_driver(Some(main.id.clone()), window, cx);
            v.driver_form.as_ref().unwrap().jars.update(cx, |i, cx| {
                i.set_value(destination.to_str().unwrap(), window, cx)
            });
            v.save_driver(window, cx);
        })?;
        h.wait(cx, "global driver location saved", |v, _| {
            !v.driver_saving
                && v.drivers
                    .iter()
                    .any(|d| d.id == main.id && d.driver_jars[0].path == destination)
        })
        .await?;
        let after = catalog_profiles()?;
        for old in &before {
            let p = after
                .iter()
                .find(|p| p.id == old.id)
                .ok_or("Profile lost after driver update")?;
            require(
                p.credential_key() == old.credential_key() && p.jdbc_url == old.jdbc_url,
                "Relocation changed saved authentication or URL",
            )?;
            if p.driver_id.as_deref() == Some(main.id.as_str()) {
                require(
                    p.driver_jars[0].path == destination && p.driver_revision > old.driver_revision,
                    "Shared profile did not receive relocated driver",
                )?;
            } else {
                require(
                    p.driver_jars == old.driver_jars && p.driver_revision == old.driver_revision,
                    "Updating one driver changed another vendor/version profile",
                )?;
            }
        }
        let current_drivers = Store::open_default()
            .and_then(|s| s.drivers())
            .map_err(|e| e.to_string())?;
        for old in drivers.iter().filter(|d| d.id != main.id) {
            let current = current_drivers
                .iter()
                .find(|d| d.id == old.id)
                .ok_or("Independent driver lost")?;
            require(
                current.driver_jars == old.driver_jars
                    && current.revision == old.revision
                    && current.is_default == old.is_default,
                "Independent vendor/version registration changed",
            )?;
        }
        // Same controller transition as the manager's Back button.
        h.update(cx, |v, window, cx| {
            v.show_drivers = false;
            v.focus_query(window, cx);
            cx.notify();
        })?;
        h.sql(cx, "SELECT pg_backend_pid()").await?;
        require(
            h.rows(cx)? == original_backend,
            "Global driver update replaced an active database session",
        )?;
        // Windows holds a loaded JAR open for the life of its JVM. The manager
        // only registers the new path; it never requires deleting loaded files.
        require(
            original.is_file(),
            "Manager unexpectedly removed the original driver",
        )?;
        disconnected_fixture(h, cx).await?;
        h.wait(cx, "original driver worker closed", |v, _| {
            v.active_tab()
                .is_some_and(|t| t.worker.is_none() && !t.busy)
        })
        .await?;
        remove_catalog_original(original, cx).await?;
        require(
            !original.exists(),
            "Fixture original remains after worker shutdown",
        )?;
        for p in after.iter().filter(|p| p.dbms() == "postgresql") {
            catalog_connect_profile(h, cx, p).await?;
        }
        println!(
            "PASS catalog-relocate: global manager updates both saved profiles, same active backend, worker shutdown then original removal, Unicode relocated JAR, preserved secrets and independent vendor/version"
        );
    } else if phase == "catalog-restart" {
        let profiles = catalog_profiles()?;
        require(profiles.len() == 4, "Restart lost shared-driver profiles")?;
        for p in profiles.iter().filter(|p| p.dbms() == "postgresql") {
            catalog_connect_profile(h, cx, p).await?;
        }
        println!(
            "PASS catalog-restart: fresh process resolves shared and alternate driver paths and authenticates without prompting"
        );
    } else {
        return Err("Unknown catalog fixture phase".into());
    }
    Ok(())
}

/// Cross-version identity diagnosis deliberately never initializes GPUI or calls a SecretStore.
fn catalog_legacy_identity() -> Result<(), String> {
    let root = stability_directory()?;
    let database = root.join("state.sqlite3");
    require(
        database.is_file(),
        "Legacy identity needs an existing isolated state database",
    )?;
    let record = std::fs::read_to_string(root.join("relocation-previous-credential-key.txt"))
        .map_err(|e| e.to_string())?;
    let (id, key) = record
        .split_once('\n')
        .ok_or("Missing original credential identity record")?;
    require(
        !key.contains('\n') && key.starts_with(&format!("{id}:")),
        "Invalid original identity record",
    )?;
    let before = rusqlite::Connection::open(&database).map_err(|e| e.to_string())?;
    let version: i64 = before
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    require(matches!(version, 2 | 3), "Unexpected legacy state version")?;
    let profiles: i64 = before
        .query_row("SELECT count(*) FROM profiles", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let synthetic: i64 = before.query_row("SELECT count(*) FROM profiles WHERE id=?1 AND json_extract(body,'$.name')='Remembered login synthetic fixture'", [id], |r| r.get(0)).map_err(|e|e.to_string())?;
    require(
        profiles == 1 && synthetic == 1,
        "Refusing identity migration outside the synthetic legacy fixture",
    )?;
    drop(before);
    // Store::open performs the real migration; no OS-store initialization is involved.
    let store = Store::open(&database).map_err(|e| e.to_string())?;
    let profile = verify_relocated_profile()?;
    require(
        profile.id.as_bytes() == id.as_bytes()
            && profile.credential_key().as_bytes() == key.as_bytes(),
        "Legacy credential identity changed during migration",
    )?;
    require(
        profile.secret_policy == SecretPolicy::OsStore,
        "Legacy OS credential policy changed",
    )?;
    require(
        store
            .pending_secret_deletions()
            .map_err(|e| e.to_string())?
            .is_empty(),
        "Migration queued deletion of a preserved credential",
    )?;
    let driver_id = profile
        .driver_id
        .as_ref()
        .ok_or("Legacy profile was not linked to a driver")?;
    let drivers = store.drivers().map_err(|e| e.to_string())?;
    let driver = drivers
        .iter()
        .find(|d| &d.id == driver_id)
        .ok_or("Migrated driver definition is missing")?;
    require(
        driver.dbms == profile.dbms()
            && driver.driver_class == profile.driver_class
            && driver.revision == profile.driver_revision
            && driver.driver_jars.len() == profile.driver_jars.len()
            && driver
                .driver_jars
                .iter()
                .zip(&profile.driver_jars)
                .all(|(a, b)| a.path == b.path && a.sha256 == b.sha256),
        "Migrated catalog does not resolve the current relocated driver",
    )?;
    let after = rusqlite::Connection::open(&database).map_err(|e| e.to_string())?;
    let current: i64 = after
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    require(current == 3, "Catalog migration did not reach schema 3")?;
    std::fs::write(root.join("catalog-legacy-identity.done"), "passed")
        .map_err(|e| e.to_string())?;
    println!(
        "PASS catalog-legacy-identity: schema {version}->3, exact original credential identity, OS-store policy, empty deletion outbox, current relocated catalog path; no OS secret access"
    );
    Ok(())
}

async fn remove_catalog_original(path: &std::path::Path, cx: &mut AsyncApp) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(error)
                if cfg!(windows)
                    && error.raw_os_error() == Some(32)
                    && Instant::now() < deadline =>
            {
                // Retry only Windows ERROR_SHARING_VIOLATION while the closed
                // worker's process handles finish draining; all other errors fail.
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            Err(error) => {
                return Err(format!(
                    "Cannot remove isolated original after worker shutdown: {error}"
                ));
            }
        }
    }
}

async fn catalog_sqlite_picker(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    default: &core::DriverDefinition,
    alternate: &core::DriverDefinition,
) -> Result<(), String> {
    h.action(cx, NewConnection).await?;
    h.wait(cx, "picker initial PostgreSQL default", |v, _| {
        !v.driver_loading
    })
    .await?;
    require(
        h.update(cx, |v, _, _| {
            v.form.as_ref().unwrap().base.dbms() == "postgresql"
        })?,
        "Picker fixture did not start with PostgreSQL",
    )?;
    let first = stability_directory()?.join("picker first.sqlite");
    let second = stability_directory()?.join("picker 두번째.sqlite");
    std::fs::write(&first, []).map_err(|e| e.to_string())?;
    std::fs::write(&second, []).map_err(|e| e.to_string())?;
    h.update(cx, |v, window, cx| {
        v.form.as_ref().unwrap().password.update(cx, |i, cx| {
            i.set_value("unsaved synthetic picker secret", window, cx)
        });
        v.apply_sqlite_path(first.to_str().unwrap(), window, cx);
    })?;
    h.wait(cx, "picker SQLite default loaded", |v, _| !v.driver_loading)
        .await?;
    require(
        h.update(cx, |v, _, _| {
            v.form.as_ref().unwrap().base.driver_id.as_ref() == Some(&default.id)
        })?,
        "Choosing SQLite file from PostgreSQL did not select SQLite default",
    )?;
    retained_form_secret(h, cx, "unsaved synthetic picker secret")?;
    h.update(cx, |v, window, cx| {
        v.select_driver(Some(alternate.id.clone()), window, cx);
        v.apply_sqlite_path(second.to_str().unwrap(), window, cx);
    })?;
    h.wait(cx, "picker SQLite alternate retained", |v, _| {
        !v.driver_loading
    })
    .await?;
    require(
        h.update(cx, |v, _, cx| {
            let f = v.form.as_ref().unwrap();
            f.base.driver_id.as_ref() == Some(&alternate.id)
                && f.class.read(cx).value().as_ref() == alternate.driver_class
                && f.url.read(cx).value().contains("picker 두번째.sqlite")
        })?,
        "Choosing another SQLite file replaced the selected driver version or path",
    )?;
    retained_form_secret(h, cx, "unsaved synthetic picker secret")?;
    h.update(cx, |v, window, cx| {
        v.form = None;
        v.focus_query(window, cx);
        cx.notify();
    })?;
    println!(
        "PASS catalog SQLite picker: PostgreSQL-to-SQLite default, explicit SQLite alternate preserved, masked form password retained"
    );
    Ok(())
}
