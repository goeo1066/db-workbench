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
    } else if phase == "remembered-offline-save" {
        let mut profile = postgres_fixture_profile()?;
        profile.name = "Offline save synthetic fixture".into();
        profile.jdbc_url = "jdbc:postgresql://127.0.0.1:1/offline_fixture".into();
        profile.secret_policy = SecretPolicy::OsStore;
        h.action(cx, NewConnection).await?;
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
