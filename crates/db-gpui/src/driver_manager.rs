// Driver catalog controllers live in the Workbench module so connection forms and
// native workflow tests use the same entry points as the visible buttons.
impl Workbench {
    fn open_driver_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage_busy || self.driver_saving {
            return;
        }
        self.show_drivers = true;
        self.settings = None;
        self.show_commands = false;
        self.refresh_drivers(window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn refresh_drivers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.driver_loading || self.driver_saving || self.storage_busy {
            return;
        }
        self.driver_loading = true;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    let store = Store::open_default()?;
                    Ok::<_, core::CoreError>((store.drivers()?, store.profiles()?))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.driver_loading = false;
                match loaded {
                    Ok((drivers, profiles)) => this.accept_driver_catalog(drivers, profiles),
                    Err(error) => this.message(error.to_string(), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn accept_driver_catalog(
        &mut self,
        drivers: Vec<core::DriverDefinition>,
        profiles: Vec<Profile>,
    ) {
        self.drivers = drivers;
        self.profiles = profiles;
        for tab in &mut self.tabs {
            if tab.worker.is_none()
                && !tab.busy
                && let Some(profile) = &tab.profile
            {
                tab.profile = Some(latest_registered_profile(profile, &self.profiles));
            }
        }
    }

    fn edit_driver(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.driver_saving {
            return;
        }
        let driver = match id {
            Some(id) => self.drivers.iter().find(|driver| driver.id == id).cloned(),
            None => Some(core::DriverDefinition::new(
                "postgresql",
                "",
                "org.postgresql.Driver",
                Vec::new(),
            )),
        };
        if let Some(driver) = driver {
            self.driver_form = Some(DriverForm::new(driver, window, cx));
            self.driver_form
                .as_ref()
                .unwrap()
                .name
                .focus_handle(cx)
                .focus(window, cx);
        }
        cx.notify();
    }

    fn save_driver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.driver_saving || self.driver_loading || self.storage_busy {
            return;
        }
        let Some(form) = &self.driver_form else {
            return;
        };
        let (mut driver, paths) = form.draft(cx);
        let stamp = form.snapshot(cx);
        self.driver_saving = true;
        self.message("Registering local driver files…", false, cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx.background_spawn(async move {
                driver.driver_jars = paths.iter().map(core::DriverJar::register).collect::<core::CoreResult<_>>()?;
                let mut store = Store::open_default()?;
                let saved = store.save_driver(&driver)?;
                Ok::<_, core::CoreError>((saved, store.drivers()?, store.profiles()?))
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.driver_saving = false;
                match saved {
                    Ok((saved, drivers, profiles)) => {
                        this.accept_driver_catalog(drivers, profiles);
                        let unchanged = this.driver_form.as_ref().is_some_and(|form| form.snapshot(cx) == stamp);
                        if unchanged {
                            this.driver_form = None;
                            this.focus.focus(window, cx);
                        } else if let Some(form) = &mut this.driver_form {
                            form.base = saved;
                        }
                        this.message("Driver saved. Existing sessions keep their driver; new connections use this revision.", false, cx);
                    }
                    Err(error) => this.message(error.to_string(), true, cx),
                }
                cx.notify();
            });
        }).detach();
    }

    fn delete_driver(&mut self, id: String, cx: &mut Context<Self>) {
        if self.driver_saving || self.driver_loading {
            return;
        }
        self.driver_saving = true;
        cx.spawn(async move |this, cx| {
            let deleted = cx
                .background_spawn(async move {
                    let mut store = Store::open_default()?;
                    store.delete_driver(&id)?;
                    Ok::<_, core::CoreError>((store.drivers()?, store.profiles()?))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.driver_saving = false;
                match deleted {
                    Ok((drivers, profiles)) => {
                        this.accept_driver_catalog(drivers, profiles);
                        this.driver_form = None;
                        this.message(
                            "Driver definition removed. Local JAR files were kept.",
                            false,
                            cx,
                        );
                    }
                    Err(error) => this.message(error.to_string(), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_driver_jars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.driver_form else {
            return;
        };
        if self.driver_saving {
            return;
        }
        let input = form.jars.clone();
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose trusted JDBC driver JARs".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let paths = paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = cx.update(|window, cx| {
                    input.update(cx, |input, cx| input.set_value(paths, window, cx))
                });
            }
        })
        .detach();
    }

    fn apply_default_driver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        let profile = Profile {
            jdbc_url: form.url.read(cx).value().to_string(),
            ..form.base.clone()
        };
        let driver = self
            .drivers
            .iter()
            .find(|driver| driver.dbms == profile.dbms() && driver.is_default);
        form.select_driver(driver, window, cx);
        cx.notify();
    }

    fn select_driver(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let driver = id.and_then(|id| self.drivers.iter().find(|driver| driver.id == id));
        if let Some(form) = &mut self.form {
            form.select_driver(driver, window, cx);
        }
        cx.notify();
    }

    fn render_driver_selector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.form else {
            return div().into_any_element();
        };
        let profile = Profile {
            jdbc_url: form.url.read(cx).value().to_string(),
            ..form.base.clone()
        };
        let selected = form.base.driver_id.clone();
        let options = self
            .drivers
            .iter()
            .filter(|driver| driver.dbms == profile.dbms())
            .map(|driver| {
                let id = driver.id.clone();
                Button::new(SharedString::from(format!("choose-driver-{id}")))
                    .small()
                    .label(format!(
                        "{}{}",
                        driver.name,
                        if driver.is_default { " · Default" } else { "" }
                    ))
                    .selected(selected.as_ref() == Some(&id))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_driver(Some(id.clone()), window, cx)
                    }))
            });
        let description = selected.as_ref().and_then(|id| self.drivers.iter().find(|driver| &driver.id == id))
            .map(|driver| format!("{} · {} JARs · Shared definition. Edit in Drivers to update every linked connection.", driver.driver_class, driver.driver_jars.len()))
            .unwrap_or_else(|| if selected.is_some() { "Driver definition unavailable. Refresh Drivers or select a local alternative.".into() } else { "Manual JAR paths apply only to this connection.".into() });
        div()
            .v_flex()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_4()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_medium().child("JDBC driver version"))
                    .child(
                        Button::new("connection-manage-drivers")
                            .small()
                            .label("Manage drivers…")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_driver_manager(window, cx)
                            })),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_2().children(options).child(
                    Button::new("manual-connection-driver")
                        .small()
                        .label("Manual / connection only")
                        .selected(selected.is_none())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.select_driver(None, window, cx)),
                        ),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(description),
            )
            .into_any_element()
    }

    fn render_driver_manager(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.driver_saving || self.driver_loading;
        let rows = self.drivers.iter().map(|driver| {
            let id = driver.id.clone();
            let usages = self
                .profiles
                .iter()
                .filter(|profile| profile.driver_id.as_ref() == Some(&id))
                .map(|profile| profile.name.clone())
                .collect::<Vec<_>>();
            let count = usages.len();
            div()
                .v_flex()
                .gap_1()
                .py_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_medium().child(format!(
                            "{} · {}{}",
                            driver.name,
                            driver.dbms,
                            if driver.is_default { " · Default" } else { "" }
                        )))
                        .child(
                            Button::new(SharedString::from(format!("edit-driver-{id}")))
                                .small()
                                .label("Edit")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_driver(Some(id.clone()), window, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{} · {} JARs · Used by {count} connections",
                            driver.driver_class,
                            driver.driver_jars.len()
                        )),
                )
                .when(count > 0, |el| {
                    el.child(div().text_xs().child(usages.join(", ")))
                })
        });
        let editor = self.driver_form.as_ref().map(|form| {
            let is_default = form.is_default;
            let id = form.base.id.clone();
            let existing = form.base.revision != 0;
            let in_use = self.profiles.iter().any(|profile| profile.driver_id.as_ref() == Some(&id));
            div().v_flex().gap_3().border_t_1().border_color(cx.theme().border).pt_4()
                .child(div().font_semibold().child(if existing { "Edit shared driver" } else { "Register driver" }))
                .child(Self::field("Name / version", form.name.clone(), cx))
                .child(Self::field("DBMS (JDBC subprotocol, e.g. postgresql, oracle, sqlite)", form.vendor.clone(), cx))
                .child(Self::field("Driver class", form.class.clone(), cx))
                .child(div().flex().justify_between().items_center().child("Ordered local JAR paths")
                    .child(Button::new("browse-driver-jars").small().label("Choose files…").disabled(busy).on_click(cx.listener(|this, _, window, cx| this.browse_driver_jars(window, cx)))))
                .child(Textarea::new(&form.jars).aria_label("Shared driver JAR paths in classpath order"))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("One path per line; move lines to change classpath order. Only register trusted local JARs. Files are hashed in the background."))
                .child(Button::new("driver-default").small().label("Default for new connections of this DBMS").selected(is_default).disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| { if let Some(form) = &mut this.driver_form { form.is_default = !form.is_default; } cx.notify(); })))
                .when(in_use, |el| el.child(div().text_sm().child("This definition is in use. Changes apply on next connection; active sessions and transactions stay open. Remove its connection links before deleting.")))
                .child(div().flex().justify_end().gap_2()
                    .when(existing, |el| el.child(Button::new("delete-driver").label("Delete").disabled(busy || in_use)
                        .on_click(cx.listener(move |this, _, _, cx| this.delete_driver(id.clone(), cx)))))
                    .child(Button::new("cancel-driver-edit").label("Cancel edit").disabled(busy).on_click(cx.listener(|this, _, _, cx| { this.driver_form = None; cx.notify(); })))
                    .child(Button::new("save-driver").primary().label("Save driver").disabled(busy).on_click(cx.listener(|this, _, window, cx| this.save_driver(window, cx)))))
        });
        div().id("driver-manager-scroll").size_full().overflow_y_scroll().p_6()
            .child(div().max_w(px(850.)).mx_auto().v_flex().gap_4()
                .child(div().flex().items_center().justify_between().child(div().text_2xl().font_semibold().child("JDBC drivers"))
                    .child(Button::new("close-driver-manager").ghost().label("Back").disabled(busy).on_click(cx.listener(|this, _, window, cx| { this.show_drivers = false; this.focus_query(window, cx); cx.notify(); }))))
                .child(div().text_sm().text_color(cx.theme().muted_foreground).child("Install named local versions once, then choose them in any connection. No driver downloads or network access are required."))
                .child(div().flex().gap_2()
                    .child(Button::new("new-driver").primary().label("Register driver").disabled(busy).on_click(cx.listener(|this, _, window, cx| this.edit_driver(None, window, cx))))
                    .child(Button::new("refresh-driver-catalog").label("Refresh").disabled(busy).on_click(cx.listener(|this, _, window, cx| this.refresh_drivers(window, cx)))))
                .when(self.drivers.is_empty(), |el| el.child(div().text_sm().child(if self.driver_loading { "Loading local drivers…" } else { "No shared drivers yet. Register a driver or use manual paths in a connection." })))
                .children(rows)
                .children(editor))
            .into_any_element()
    }
}
