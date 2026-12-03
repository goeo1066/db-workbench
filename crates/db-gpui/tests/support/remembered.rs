// Native UI + native OS store. Every entry belongs to this private fixture workspace.
fn remembered_profile() -> Result<Profile, String> {
    let profiles = Store::open_default()
        .and_then(|store| store.profiles())
        .map_err(|e| e.to_string())?;
    require(
        profiles.len() == 1 && profiles[0].name == "Remembered login synthetic fixture",
        "Unexpected profile in private remembered fixture",
    )?;
    Ok(profiles[0].clone())
}
fn cleanup_remembered() -> Result<(), String> {
    let profiles = Store::open_default()
        .and_then(|store| store.profiles())
        .map_err(|e| e.to_string())?;
    let previous_key = stability_directory()?.join("relocation-previous-credential-key.txt");
    if previous_key.is_file() {
        let data = std::fs::read_to_string(previous_key).map_err(|e| e.to_string())?;
        let (profile_id, key) = data
            .split_once('\n')
            .ok_or("Invalid fixture cleanup record")?;
        require(!key.contains('\n'), "Invalid fixture cleanup key")?;
        require(
            profiles.iter().any(|profile| {
                profile.id == profile_id && profile.name == "Remembered login synthetic fixture"
            }) && key.starts_with(&format!("{profile_id}:")),
            "Unexpected relocation cleanup key",
        )?;
        core::SecretStore::delete(&NativeSecrets, key).map_err(|e| e.to_string())?;
    }
    for profile in profiles {
        require(
            matches!(
                profile.name.as_str(),
                "Remembered login synthetic fixture" | "Offline save synthetic fixture"
            ),
            "Unexpected profile during synthetic cleanup",
        )?;
        core::SecretStore::delete(&NativeSecrets, &profile.credential_key())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn seed_stale_remembered() -> Result<(), String> {
    let profile = remembered_profile()?;
    core::SecretStore::set(
        &NativeSecrets,
        &profile.credential_key(),
        &Credentials::new("stale-native-fixture-password"),
    )
    .map_err(|e| e.to_string())
}
async fn wait_password_dialog(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if h.update(cx, |_, window, cx| window.has_active_dialog(cx))? {
            return Ok(());
        }
        require(
            Instant::now() < deadline,
            "Password dialog did not open after credential lookup",
        )?;
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
}
async fn enter_open_password(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    value: &str,
) -> Result<(), String> {
    wait_password_dialog(h, cx).await?;
    h.handle
        .update(cx, |_, window, cx| window.draw(cx).clear(cx))
        .map_err(|e| e.to_string())?;
    h.update(cx, |_, window, cx| {
        let focused = window
            .focused_input(cx)
            .ok_or("Password field has no focus")?;
        let input = focused
            .as_input()
            .ok_or("Password field is not text input")?;
        let mut handler = ElementInputHandler::new(window.bounds(), input.clone());
        let length = input.read(cx).value().encode_utf16().count();
        handler.replace_text_in_range(Some(0..length), value, window, cx);
        Ok::<_, String>(())
    })??;
    h.key_chord(cx, "enter").await
}
fn retained_form_secret(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    expected: &str,
) -> Result<(), String> {
    require(
        h.update(cx, |view, _, cx| {
            view.form.as_ref().is_some_and(|form| {
                form.password.read(cx).presentation().is_masked()
                    && form.password.read(cx).value().as_ref() == expected
            })
        })?,
        "Open form lost its entered password",
    )
}
async fn disconnected_fixture(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    finish_read_transaction(h, cx).await?;
    h.action(cx, Disconnect).await?;
    h.wait(cx, "remembered disconnect", |view, _| {
        view.active_tab()
            .is_some_and(|tab| !tab.busy && tab.worker.is_none())
    })
    .await
}
async fn automatic_remembered_connect(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    h.action(cx, Connect).await?;
    ready_fixture(h, cx).await?;
    require(
        !h.update(cx, |_, window, cx| window.has_active_dialog(cx))?,
        "Remembered login opened a password prompt",
    )?;
    h.sql(cx, "SELECT 1").await?;
    require(
        h.rows(cx)? == vec![vec![jdbc::Value::Int32(1)]],
        "Remembered connection did not execute SELECT1",
    )
}
async fn remembered_case(h: &NativeHarness, cx: &mut AsyncApp, phase: &str) -> Result<(), String> {
    let correct = Credentials::new(fixture_var("JDBC_TEST_PASSWORD")?);
    if phase == "remembered-form" {
        require(
            h.update(cx, |view, _, _| view.profiles.is_empty())?,
            "Form fixture needs empty state",
        )?;
        let mut profile = postgres_fixture_profile()?;
        profile.name = "Remembered login synthetic fixture".into();
        profile.secret_policy = SecretPolicy::OsStore;
        h.action(cx, NewConnection).await?;
        h.wait(cx, "connection driver options loaded", |view, _| {
            !view.driver_loading
        })
        .await?;
        h.update(cx, |view, window, cx| {
            view.form = Some(ConnectionForm::new(profile.clone(), window, cx));
            let form = view.form.as_ref().unwrap();
            let mut handler = ElementInputHandler::new(window.bounds(), form.password.clone());
            handler.replace_text_in_range(None, correct.expose(), window, cx);
        })?;
        h.update(cx, |view, window, cx| {
            let form = view.form.as_mut().unwrap();
            form.use_advanced(true, window, cx).unwrap();
            form.use_advanced(false, window, cx).unwrap();
            form.apply_example(&profile.jdbc_url, &profile.driver_class, window, cx);
        })?;
        retained_form_secret(h, cx, correct.expose())?;
        h.update(cx, |view, window, cx| {
            view.form
                .as_ref()
                .unwrap()
                .name
                .update(cx, |field, cx| field.set_value("", window, cx));
            view.save_connection(window, cx);
        })?;
        h.wait(cx, "invalid profile save completed", |view, _| {
            !view.storage_busy
                && view.status_error
                && view.status.contains("Connection name must contain")
        })
        .await?;
        retained_form_secret(h, cx, correct.expose())?;
        h.update(cx, |view, window, cx| {
            view.form.as_ref().unwrap().name.update(cx, |field, cx| {
                field.set_value(profile.name.clone(), window, cx)
            })
        })?;
        // A real failed authentication must preserve exactly what the user typed.
        h.update(cx, |view, window, cx| {
            view.form
                .as_ref()
                .unwrap()
                .password
                .update(cx, |field, cx| {
                    field.set_value("wrong-form-fixture-password", window, cx)
                })
        })?;
        h.update(cx, |view, window, cx| view.test_connection(window, cx))?;
        h.wait(cx, "failed form test", |view, _| {
            !view.storage_busy
                && !view.test_preparing
                && view.test_worker.is_none()
                && view.status_error
                && view.status.starts_with("Connection test failed:")
        })
        .await?;
        retained_form_secret(h, cx, "wrong-form-fixture-password")?;
        h.update(cx, |view, window, cx| {
            view.form
                .as_ref()
                .unwrap()
                .password
                .update(cx, |field, cx| {
                    field.set_value(correct.expose(), window, cx)
                })
        })?;
        h.update(cx, |view, window, cx| view.test_connection(window, cx))?;
        h.wait(cx, "successful form test", |view, _| {
            !view.storage_busy
                && !view.test_preparing
                && view.test_worker.is_none()
                && view.status.contains("Connection test succeeded")
        })
        .await?;
        retained_form_secret(h, cx, correct.expose())?;
        require(
            core::SecretStore::get(&NativeSecrets, &profile.credential_key())
                .map_err(|e| e.to_string())?
                .is_none(),
            "Test connection saved a draft credential",
        )?;
        // Force real SQLite persistence failure without changing the entered secret.
        let blocker = rusqlite::Connection::open(Store::default_path().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        blocker
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| e.to_string())?;
        h.update(cx, |view, window, cx| view.save_connection(window, cx))?;
        h.wait(cx, "locked profile save", |view, _| !view.storage_busy)
            .await?;
        retained_form_secret(h, cx, correct.expose())?;
        blocker
            .execute_batch("ROLLBACK")
            .map_err(|e| e.to_string())?;
        h.update(cx, |view, window, cx| view.save_connection(window, cx))?;
        h.wait(cx, "profile and explicit password saved", |view, _| {
            !view.storage_busy && view.form.is_none() && view.profiles.len() == 1
        })
        .await?;
        automatic_remembered_connect(h, cx).await?;
        disconnected_fixture(h, cx).await?;
        println!(
            "PASS remembered-form: masked input retained through mode/preset/test/save failure and Test-Save reconnect"
        );
    } else if phase == "remembered-restart" {
        automatic_remembered_connect(h, cx).await?;
        disconnected_fixture(h, cx).await?;
        println!(
            "PASS remembered-restart: new native process retrieved OS credential without a password prompt"
        );
    } else if phase == "remembered-stale" {
        h.action(cx, Connect).await?;
        wait_password_dialog(h, cx).await?;
        enter_open_password(h, cx, "another-invalid-fixture-password").await?;
        wait_password_dialog(h, cx).await?;
        let profile = remembered_profile()?;
        let saved = core::SecretStore::get(&NativeSecrets, &profile.credential_key())
            .map_err(|e| e.to_string())?
            .ok_or("Stored credential disappeared after failed authentication")?;
        require(
            saved.expose() == "stale-native-fixture-password",
            "Failed login overwrote prior OS credential",
        )?;
        enter_open_password(h, cx, correct.expose()).await?;
        ready_fixture(h, cx).await?;
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            if core::SecretStore::get(&NativeSecrets, &profile.credential_key())
                .map_err(|e| e.to_string())?
                .is_some_and(|value| value.expose() == correct.expose())
            {
                break;
            }
            require(
                Instant::now() < deadline,
                "Successful retry credential persistence timed out",
            )?;
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
        }
        let saved = core::SecretStore::get(&NativeSecrets, &profile.credential_key())
            .map_err(|e| e.to_string())?
            .ok_or("Successful login credential absent")?;
        require(
            saved.expose() == correct.expose(),
            "Successful retry did not update OS credential",
        )?;
        disconnected_fixture(h, cx).await?;
        println!(
            "PASS remembered-stale: authentication retry preserves old secret until successful connection"
        );
    } else if phase == "remembered-store-failure" {
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let backend = Arc::new(RememberedSetFailure {
            writes: writes.clone(),
        });
        h.update(cx, |view, _, _| view.secret_store = backend)?;
        h.action(cx, Connect).await?;
        enter_open_password(h, cx, correct.expose()).await?;
        ready_fixture(h, cx).await?;
        h.wait(cx, "injected OS write failure", |_, _| {
            writes.load(std::sync::atomic::Ordering::SeqCst) > 0
        })
        .await?;
        h.wait(cx, "visible OS save failure warning", |view, _| {
            view.status.contains("password was not saved")
        })
        .await?;
        let profile = remembered_profile()?;
        let saved = core::SecretStore::get(&NativeSecrets, &profile.credential_key())
            .map_err(|e| e.to_string())?
            .ok_or("Existing credential vanished after store failure")?;
        require(
            saved.expose() == correct.expose(),
            "Failed OS save changed the existing credential",
        )?;
        h.sql(cx, "SELECT 1").await?;
        disconnected_fixture(h, cx).await?;
        println!(
            "PASS remembered-store-failure: successful DB session and existing OS credential survive injected save failure"
        );
    } else if phase == "remembered-relocate" {
        relocate_remembered_driver(h, cx).await?;
    } else if phase == "remembered-relocated-restart" {
        verify_relocated_profile()?;
        automatic_remembered_connect(h, cx).await?;
        disconnected_fixture(h, cx).await?;
        println!(
            "PASS remembered-relocated-restart: new process uses relocated Unicode JAR and saved OS credential without prompt"
        );
    } else if phase == "remembered-offline-save" {
        let mut profile = postgres_fixture_profile()?;
        profile.name = "Offline save synthetic fixture".into();
        profile.jdbc_url = "jdbc:postgresql://127.0.0.1:1/offline_fixture".into();
        profile.secret_policy = SecretPolicy::OsStore;
        h.action(cx, NewConnection).await?;
        h.wait(cx, "connection driver options loaded", |view, _| {
            !view.driver_loading
        })
        .await?;
        h.update(cx, |view, window, cx| {
            view.form = Some(ConnectionForm::new(profile, window, cx));
            view.form
                .as_ref()
                .unwrap()
                .password
                .update(cx, |field, cx| {
                    field.set_value("explicit-offline-fixture-password", window, cx)
                });
            view.save_connection(window, cx);
        })?;
        h.wait(cx, "offline profile saved without a database", |view, _| {
            !view.storage_busy && view.form.is_none() && view.profiles.len() == 2
        })
        .await?;
        let saved_profile = Store::open_default()
            .and_then(|store| store.profiles())
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|profile| profile.name == "Offline save synthetic fixture")
            .ok_or("Offline profile was not persisted")?;
        let saved = core::SecretStore::get(&NativeSecrets, &saved_profile.credential_key())
            .map_err(|e| e.to_string())?
            .ok_or("Explicit offline password not saved")?;
        require(
            saved.expose() == "explicit-offline-fixture-password",
            "Offline Save changed the explicit password",
        )?;
        println!(
            "PASS remembered-offline-save: explicit profile and password saved without database authentication"
        );
    } else {
        return Err("Unknown remembered phase".into());
    }
    Ok(())
}

struct RememberedSetFailure {
    writes: Arc<std::sync::atomic::AtomicUsize>,
}
impl core::SecretStore for RememberedSetFailure {
    fn get(&self, _: &str) -> core::CoreResult<Option<Credentials>> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &Credentials) -> core::CoreResult<()> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(core::CoreError::SecretStore)
    }
    fn delete(&self, key: &str) -> core::CoreResult<()> {
        core::SecretStore::delete(&NativeSecrets, key)
    }
}

fn relocated_driver_path() -> Result<PathBuf, String> {
    Ok(stability_directory()?
        .join("이동한 JDBC drivers")
        .join("복사본 PostgreSQL driver.jar"))
}
fn verify_relocated_profile() -> Result<Profile, String> {
    let profile = remembered_profile()?;
    let expected =
        core::DriverJar::register(relocated_driver_path()?).map_err(|e| e.to_string())?;
    require(
        profile.driver_jars.len() == 1
            && profile.driver_jars[0].path == expected.path
            && profile.driver_jars[0].sha256 == expected.sha256,
        "Saved profile did not register the relocated canonical driver path/hash",
    )?;
    require(
        !stability_directory()?
            .join("fixture driver original/postgresql-original.jar")
            .exists(),
        "Fixture-owned original driver remains readable",
    )?;
    Ok(profile)
}
async fn relocate_remembered_driver(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let original = remembered_profile()?;
    require(
        original.secret_policy == SecretPolicy::OsStore && original.driver_jars.len() == 1,
        "Relocation needs the saved OS-store fixture profile",
    )?;
    let private_root = stability_directory()?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let source = &original.driver_jars[0].path;
    let owned_original = private_root.join("fixture driver original/postgresql-original.jar");
    require(
        source == &owned_original && source.starts_with(&private_root) && source.is_file(),
        "Refusing to move a driver outside the private fixture",
    )?;
    let destination = relocated_driver_path()?;
    std::fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::copy(source, &destination).map_err(|e| e.to_string())?;
    let relocated = core::DriverJar::register(&destination).map_err(|e| e.to_string())?;
    require(
        relocated.sha256 == original.driver_jars[0].sha256,
        "Relocated driver bytes changed",
    )?;
    std::fs::write(
        private_root.join("relocation-previous-credential-key.txt"),
        format!("{}\n{}", original.id, original.credential_key()),
    )
    .map_err(|e| e.to_string())?;
    // Only the fixture-owned original is removed. The shared CI JAR is untouched.
    std::fs::remove_file(source).map_err(|e| e.to_string())?;
    h.action(cx, EditConnection).await?;
    h.wait(cx, "saved connection edit form", |view, _| {
        view.form.is_some() && !view.driver_loading
    })
    .await?;
    retained_form_secret(h, cx, "")?;
    h.update(cx, |view, window, cx| {
        // The actual local-JAR option is required for migrated managed profiles.
        view.select_driver(None, window, cx);
        let form = view.form.as_ref().unwrap();
        let length = form.jars.read(cx).value().encode_utf16().count();
        let mut input = ElementInputHandler::new(window.bounds(), form.jars.clone());
        input.replace_text_in_range(Some(0..length), destination.to_str().unwrap(), window, cx);
        view.test_connection(window, cx);
    })?;
    h.wait(
        cx,
        "relocated driver Test with untouched blank password",
        |view, _| {
            !view.storage_busy
                && !view.test_preparing
                && view.test_worker.is_none()
                && view.status.contains("Connection test succeeded")
        },
    )
    .await?;
    retained_form_secret(h, cx, "")?;
    require(
        remembered_profile()?.driver_jars == original.driver_jars,
        "Test unexpectedly saved the edited driver path",
    )?;
    h.update(cx, |view, window, cx| view.save_connection(window, cx))?;
    h.wait(cx, "relocated connection saved", |view, _| {
        !view.storage_busy && view.form.is_none()
    })
    .await?;
    let saved = verify_relocated_profile()?;
    require(
        saved.credential_key() == original.credential_key(),
        "Driver relocation changed the existing credential identity",
    )?;
    require(
        saved.jdbc_url == original.jdbc_url,
        "Driver-only edit rewrote the JDBC URL",
    )?;
    automatic_remembered_connect(h, cx).await?;
    disconnected_fixture(h, cx).await?;
    println!(
        "PASS remembered-relocate: Edit blank password, removed private original, byte-identical Unicode JAR Test/Save and SELECT1"
    );
    Ok(())
}
