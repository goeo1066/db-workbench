use crate::{
    actions::*,
    forms::{ConnectionForm, DriverForm, SettingsForm},
    grid::ResultGrid,
    parameters::ParameterInput,
};
use db_core::{
    self as core, ConnectionWorker, CredentialCache, Credentials, NativeSecrets, Preferences,
    Profile, ResultBuffer, RuntimePaths, SecretPolicy, Store, jdbc,
};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Selectable, Sizable, StyledExt, Theme, ThemeMode, TitleBar,
        WindowExt,
        button::{Button, ButtonVariants},
        input::{Editor, EditorState, Input, InputEvent, InputState, Textarea},
        resizable::{h_resizable, resizable_panel, v_resizable},
        select::Select,
        table::{DataTable, TableSelection, TableState},
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const INITIAL_SQL: &str = "-- Select a connection, then connect this tab.\n-- Run one statement, or select the SQL you want to run.\nSELECT 1 AS value;\n";

pub struct QueryTab {
    id: u64,
    title: String,
    editor: Entity<EditorState>,
    grid: Entity<TableState<ResultGrid>>,
    worker: Option<ConnectionWorker>,
    connection_auth: Option<PendingConnectionAuth>,
    connection_attempt: u64,
    profile: Option<Profile>,
    state: jdbc::SessionState,
    capabilities: jdbc::Capabilities,
    worksheet_capabilities: jdbc::WorksheetCapabilities,
    oracle_form: Option<RoutineForm>,
    oracle_results: Option<RoutineResults>,
    routine_boundary: bool,
    dirty: bool,
    draft_id: String,
    edited_at: Option<Instant>,
    checkpoint_pending_since: Option<Instant>,
    recovery_revision: u64,
    attempted_revision: u64,
    persisted_revision: u64,
    recovery_failed: bool,
    path: Option<PathBuf>,
    file_version: Option<crate::sql_file::Version>,
    save_pending: bool,
    status: String,
    error: bool,
    started: Option<Instant>,
    elapsed: Duration,
    busy: bool,
    cancelling: bool,
    result_id: Option<jdbc::ResultId>,
    has_result: bool,
    close_when_idle: bool,
    close_after_disconnect: bool,
    close_revision: Option<u64>,
    catalogs: Vec<String>,
    selected_catalog: Option<String>,
    schemas: Vec<String>,
    metadata_columns: Vec<jdbc::Column>,
    metadata_result_id: Option<jdbc::ResultId>,
    metadata_limited: bool,
    tables: Vec<(String, String)>,
    selected_schema: Option<String>,
    metadata_target: Option<MetadataTarget>,
    parameters: Vec<ParameterInput>,
    show_parameters: bool,
    table_data: Option<TableView>,
    _subscriptions: Vec<Subscription>,
}
#[derive(Clone)]
enum MetadataTarget {
    Catalogs,
    Schemas,
    Tables(String),
    Columns(String, String),
    PrimaryKeys(String, String),
}

pub(super) fn latest_registered_profile(profile: &Profile, registered: &[Profile]) -> Profile {
    registered
        .iter()
        .find(|saved| saved.id == profile.id)
        .unwrap_or(profile)
        .clone()
}

struct PendingConnectionAuth {
    profile: Profile,
    password: Option<Credentials>,
    session_only: bool,
}
struct PasswordPrompt {
    tab_id: u64,
    profile: Profile,
    input: Entity<InputState>,
    session_only: bool,
}
struct PasswordRequest {
    tab_id: u64,
    profile: Profile,
    reason: &'static str,
    session_only: bool,
}
#[derive(Clone, Copy)]
enum ConnectionInputMode {
    Test,
    SavedCredentials,
    Password { session_only: bool },
}
enum PreparedConnection {
    Ready(
        jdbc::RuntimeConfig,
        Profile,
        Credentials,
        Option<Credentials>,
    ),
    Prompt(Profile, &'static str, bool),
}

/// The titlebar shares one decoded 64px bitmap across frames and windows.
fn application_icon(cx: &App) -> Arc<RenderImage> {
    static ICON: OnceLock<Arc<RenderImage>> = OnceLock::new();
    ICON.get_or_init(|| {
        Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../assets/app-icon-titlebar.png").to_vec(),
        )
        .to_image_data(cx.svg_renderer())
        .expect("bundled titlebar icon is a valid PNG")
    })
    .clone()
}

include!("driver_manager.rs");
mod oracle_calls {
    use super::*;
    include!("oracle_calls.rs");
}
use oracle_calls::{RoutineForm, RoutineResults};
include!("multicaret.rs");
include!("table_data.rs");

pub struct Workbench {
    cell_editor: Option<CellEditor>,
    drivers: Vec<core::DriverDefinition>,
    show_drivers: bool,
    driver_form: Option<DriverForm>,
    driver_loading: bool,
    driver_form_refresh: Option<DriverFormRefresh>,
    driver_saving: bool,
    app_icon: Arc<RenderImage>,
    focus: FocusHandle,
    profiles: Vec<Profile>,
    selected_profile: Option<String>,
    tabs: Vec<QueryTab>,
    active: usize,
    next_tab_id: u64,
    preferences: Preferences,
    keybindings: std::collections::BTreeMap<String, String>,
    credentials: Arc<Mutex<CredentialCache>>,
    secret_store: Arc<dyn core::SecretStore>,
    password_prompt: Option<PasswordPrompt>,
    password_requests: Vec<PasswordRequest>,
    search: Entity<InputState>,
    command_search: Entity<InputState>,
    object_search: Entity<InputState>,
    form: Option<ConnectionForm>,
    settings: Option<SettingsForm>,
    show_commands: bool,
    status: String,
    status_error: bool,
    storage_busy: bool,
    recovery_busy: bool,
    recovery_retry_at: Option<Instant>,
    recovery_session: Option<core::RecoverySession>,
    draft_deletions: Vec<String>,
    test_worker: Option<ConnectionWorker>,
    test_preparing: bool,
    test_connected: bool,
    quitting: bool,
    allow_window_close: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections…"));
        let command_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find an action…"));
        let object_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter loaded objects…"));
        let subscriptions = vec![
            cx.subscribe(&object_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&command_search, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        let mut this = Self {
            drivers: Vec::new(),
            show_drivers: false,
            driver_form: None,
            cell_editor: None,
            driver_loading: false,
            driver_form_refresh: None,
            driver_saving: false,
            app_icon: application_icon(cx),
            focus,
            profiles: vec![],
            selected_profile: None,
            tabs: vec![],
            active: 0,
            next_tab_id: 1,
            preferences: Preferences::default(),
            keybindings: Default::default(),
            credentials: Arc::new(Mutex::new(CredentialCache::default())),
            secret_store: Arc::new(NativeSecrets),
            password_prompt: None,
            password_requests: vec![],
            search,
            command_search,
            object_search,
            form: None,
            settings: None,
            show_commands: false,
            status: "Loading local settings…".into(),
            status_error: false,
            storage_busy: true,
            recovery_busy: false,
            recovery_retry_at: None,
            recovery_session: None,
            draft_deletions: vec![],
            test_worker: None,
            test_preparing: false,
            test_connected: false,
            quitting: false,
            allow_window_close: false,
            _subscriptions: subscriptions,
        };
        cx.observe_window_appearance(window, |this, window, cx| {
            if this.preferences.theme == core::Theme::System {
                Theme::sync_system_appearance(Some(window), cx);
            }
        })
        .detach();
        this.new_tab(window, cx);
        this.load_store(window, cx);
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.allow_window_close {
                    true
                } else {
                    this.request_quit(window, cx);
                    false
                }
            })
            .unwrap_or(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(32))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.poll_workers(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn message(&mut self, message: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.status = message.into();
        self.status_error = error;
        cx.notify();
    }
    fn selected_profile(&self) -> Option<Profile> {
        self.selected_profile
            .as_ref()
            .and_then(|id| self.profiles.iter().find(|profile| &profile.id == id))
            .cloned()
    }
    fn active_tab(&self) -> Option<&QueryTab> {
        self.tabs.get(self.active)
    }
    fn active_tab_mut(&mut self) -> Option<&mut QueryTab> {
        self.tabs.get_mut(self.active)
    }
    fn tab_mut(&mut self, id: u64) -> Option<&mut QueryTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .worksheet_multicaret(true)
                .language("sql")
                .soft_wrap(false)
                .line_number(true)
                .searchable(true)
                .default_value(INITIAL_SQL)
        });
        let grid = cx.new(|cx| {
            TableState::new(
                ResultGrid::new(
                    vec![],
                    self.preferences.row_limit as usize,
                    self.preferences.result_bytes,
                ),
                window,
                cx,
            )
            .cell_selectable(true)
            .row_selectable(true)
            .col_selectable(true)
            .row_header(true)
            .col_movable(false)
        });
        let subscription = cx.subscribe(&editor, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(tab) = this.tab_mut(id)
            {
                let repaint_status = !tab.dirty
                    || tab.persisted_revision == tab.recovery_revision
                    || tab.recovery_failed;
                let now = Instant::now();
                tab.dirty = true;
                tab.edited_at = Some(now);
                tab.checkpoint_pending_since.get_or_insert(now);
                tab.recovery_revision += 1;
                tab.recovery_failed = false;
                // Editor invalidates itself. The workspace only needs a frame
                // when dirty/recovery labels actually change.
                if repaint_status {
                    cx.notify();
                }
            }
        });
        let profile = self.selected_profile();
        let grid_subscription = cx.subscribe_in(
            &grid,
            window,
            move |this, _, event: &gpui_kit::component::table::TableEvent, window, cx| {
                if let gpui_kit::component::table::TableEvent::DoubleClickedCell(row, col) = event
                    && this.active_tab().is_some_and(|tab| tab.id == id)
                {
                    this.edit_table_cell(*row, *col, window, cx);
                }
            },
        );
        self.tabs.push(QueryTab {
            id,
            title: format!("Query {id}"),
            editor: editor.clone(),
            grid,
            worker: None,
            connection_auth: None,
            connection_attempt: 0,
            profile,
            state: jdbc::SessionState::default(),
            capabilities: jdbc::Capabilities::default(),
            worksheet_capabilities: jdbc::WorksheetCapabilities::default(),
            oracle_form: None,
            oracle_results: None,
            routine_boundary: false,
            dirty: false,
            draft_id: self
                .recovery_session
                .as_ref()
                .map(|session| session.new_tab_id())
                .unwrap_or_default(),
            edited_at: None,
            checkpoint_pending_since: None,
            recovery_revision: 0,
            attempted_revision: 0,
            persisted_revision: 0,
            recovery_failed: false,
            path: None,
            file_version: None,
            save_pending: false,
            status: "Not connected".into(),
            error: false,
            started: None,
            elapsed: Duration::ZERO,
            busy: false,
            cancelling: false,
            result_id: None,
            has_result: false,
            close_when_idle: false,
            close_after_disconnect: false,
            close_revision: None,
            catalogs: vec![],
            selected_catalog: None,
            schemas: vec![],
            metadata_columns: vec![],
            metadata_result_id: None,
            metadata_limited: false,
            tables: vec![],
            selected_schema: None,
            metadata_target: None,
            parameters: vec![],
            show_parameters: false,
            table_data: None,
            _subscriptions: vec![subscription, grid_subscription],
        });
        self.active = self.tabs.len() - 1;
        self.show_drivers = false;
        self.form = None;
        self.settings = None;
        self.show_commands = false;
        editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn load_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let secrets = self.secret_store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx.background_spawn(async move {
                let mut store = Store::open_default()?;
                let remaining = store.cleanup_secrets(secrets.as_ref())?;
                let profiles = store.profiles()?;
                let drivers = store.drivers()?;
                let preferences = store.preferences()?;
                let keybindings = store.keybindings()?;
                let recovery = store.claim_recovery();
                let installation_error = RuntimePaths::discover().err();
                Ok::<_, core::CoreError>((profiles, drivers, preferences, keybindings, remaining, recovery, installation_error))
            }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.storage_busy = false;
                match loaded {
                    Ok((profiles, drivers, preferences, keybindings, remaining, recovery, installation_error)) => {
                        this.selected_profile = profiles.first().map(|profile| profile.id.clone());
                        this.profiles = profiles;
                        this.drivers = drivers;
                        this.preferences = preferences;
                        if let Some(tab) = this.tabs.first_mut() { tab.profile = this.profiles.first().cloned(); }
                        crate::actions::init(&keybindings, cx);
                        this.keybindings = keybindings;
                        this.apply_theme(window, cx);
                        let (drafts, recovery_error) = match recovery {
                            Ok((session, drafts)) => {
                                for tab in &mut this.tabs { tab.draft_id = session.new_tab_id(); }
                                this.recovery_session = Some(session);
                                (drafts, None)
                            }
                            Err(error) => (Vec::new(), Some(error.to_string())),
                        };
                        for draft in drafts {
                            this.new_tab(window, cx);
                            let profiles = &this.profiles;
                            if let Some(tab) = this.tabs.last_mut() {
                                tab.editor.update(cx, |editor, cx| editor.set_value(draft.sql, window, cx));
                                tab.title = format!("{} (recovered)", draft.title);
                                tab.draft_id = draft.tab_id;
                                tab.profile = draft.profile_id.and_then(|id| profiles.iter().find(|p| p.id == id).cloned());
                                tab.dirty = true;
                                tab.status = "Recovered SQL only · Review before connecting or executing".into();
                            }
                        }
                        // Restored editors are newly mounted. Establish keyboard focus after
                        // their first frame so global actions have a live dispatch path.
                        let focus = this.active_tab().map(|tab| tab.editor.focus_handle(cx));
                        window.on_next_frame(move |window, cx| {
                            if let Some(focus) = focus { focus.focus(window, cx); }
                        });
                        if let Some(error) = recovery_error {
                            this.message(format!("Recovery ownership unavailable: {error}. Save SQL files explicitly; restart to retry."), true, cx);
                        } else if let Some(error) = installation_error {
                            this.message(error.to_string(), true, cx);
                        } else {
                            this.message(if remaining > 0 { "Some OS credentials could not be deleted. Open settings to retry cleanup." } else { "Ready · SQL history is off · Results stay in memory" }, remaining > 0, cx);
                        }
                    }
                    Err(error) => { crate::actions::init(&Default::default(), cx); this.message(error.to_string(), true, cx); },
                }
            });
        }).detach();
    }

    fn open_connection_form(&mut self, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage_busy || self.driver_saving {
            self.message(
                "Wait for the current save to finish before switching connection forms.",
                false,
                cx,
            );
            return;
        }
        let profile = if editing {
            self.selected_profile().unwrap_or_default()
        } else {
            Profile::default()
        };
        self.show_drivers = false;
        self.form = Some(ConnectionForm::new(profile, window, cx));
        if !editing {
            self.apply_default_driver(window, cx);
        }
        let target = self.form.as_ref().map(|form| DriverFormRefresh {
            profile_id: form.base.id.clone(),
            selection_stamp: form.driver_selection_snapshot(cx),
            choose_default: !editing,
        });
        self.refresh_driver_catalog(target, window, cx);
        if let Some(form) = &self.form {
            cx.subscribe(&form.url, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
        }
        self.settings = None;
        self.show_commands = false;
        self.form
            .as_ref()
            .unwrap()
            .name
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    fn save_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage_busy
            || self.driver_loading
            || self.driver_saving
            || self.test_preparing
            || self.test_worker.is_some()
        {
            return;
        }
        let Some(form) = &self.form else {
            return;
        };
        let draft = match form.draft(cx) {
            Ok(value) => value,
            Err(error) => {
                self.message(error.to_string(), true, cx);
                return;
            }
        };
        let password = Credentials::new(form.password.read(cx).value().to_string());
        let stamp = form.snapshot(cx);
        self.storage_busy = true;
        self.message("Validating connection settings…", false, cx);
        cx.spawn_in(window, async move |this, cx| {
            let validated = cx
                .background_spawn(async move { draft.validate_and_register() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match validated {
                Ok(profile) => {
                    let password = (!password.expose().is_empty()
                        && profile.dialect() != jdbc::SqlDialect::SQLite)
                        .then_some(password);
                    this.persist_profile(profile, password, stamp, window, cx);
                }
                Err(error) => {
                    this.storage_busy = false;
                    this.message(error.to_string(), true, cx);
                }
            });
        })
        .detach();
    }

    fn persist_profile(
        &mut self,
        profile: Profile,
        password: Option<Credentials>,
        stamp: [u8; 32],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cache = self.credentials.clone();
        let secrets = self.secret_store.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx.background_spawn(async move {
                let mut store = Store::open_default()?;
                let profile = store.save_registered_profile(&profile)?;
                let mut cache = cache.lock().map_err(|_| core::CoreError::SecretStore)?;
                cache.retain_profile(&profile);
                let credential_result = match password {
                    Some(password) => store.remember_password(&profile, password, &mut cache, secrets.as_ref()),
                    None => Ok(()),
                };
                let remaining = store.cleanup_secrets(secrets.as_ref())?;
                Ok::<_, core::CoreError>((profile, credential_result, remaining))
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.storage_busy = false;
                match saved {
                    Ok((profile, credential_result, remaining)) => {
                        this.profiles.retain(|old| old.id != profile.id);
                        this.profiles.push(profile.clone());
                        this.profiles.sort_by_key(|a| a.name.to_lowercase());
                        this.selected_profile = Some(profile.id.clone());
                        for (index, tab) in this.tabs.iter_mut().enumerate() {
                            let same_profile = tab.profile.as_ref().is_some_and(|old| old.id == profile.id);
                            if tab.worker.is_none() && !tab.busy && (same_profile || index == this.active) {
                                tab.profile = Some(profile.clone());
                            }
                        }
                        let unchanged = this.form.as_ref().is_some_and(|form| form.snapshot(cx) == stamp);
                        if credential_result.is_ok() && unchanged {
                            this.form = None;
                            this.focus_query(window, cx);
                        }
                        if let Err(error) = credential_result {
                            let message = format!(
                                "Connection settings saved, but the password was not saved. {error}. Your form remains open to retry."
                            );
                            this.message(message, true, cx);
                        } else if remaining > 0 {
                            this.message("Connection saved. Old OS credential cleanup needs retry.", true, cx);
                        } else if !unchanged {
                            this.message("Connection snapshot saved; newer form edits remain open.", false, cx);
                        } else {
                            this.message("Connection saved", false, cx);
                        }
                    }
                    Err(error) => this.message(error.to_string(), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_sqlite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose SQLite database".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = selected.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let Some(path) = path.to_str() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.apply_sqlite_path(path, window, cx)
            });
        })
        .detach();
    }

    fn apply_sqlite_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if path.contains(['?', '#']) {
            self.message("This filename contains URI delimiters. Use an explicitly encoded SQLite JDBC URI in advanced mode.", true, cx);
            return;
        }
        let Some(form) = &mut self.form else {
            return;
        };
        let same_dbms = jdbc::SqlDialect::from_jdbc_url(form.url.read(cx).value().as_ref())
            == jdbc::SqlDialect::SQLite;
        let url = format!("jdbc:sqlite:{path}");
        if same_dbms {
            // A file change does not select a different installed driver version.
            form.url
                .update(cx, |field, cx| field.set_value(url, window, cx));
        } else {
            form.apply_example(&url, "org.sqlite.JDBC", window, cx);
            self.apply_default_driver(window, cx);
            let target = self.form.as_ref().map(|form| DriverFormRefresh {
                profile_id: form.base.id.clone(),
                selection_stamp: form.driver_selection_snapshot(cx),
                choose_default: true,
            });
            self.refresh_driver_catalog(target, window, cx);
        }
        cx.notify();
    }

    fn browse_jars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let input = form.jars.clone();
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Register JDBC driver JARs".into()),
        });
        cx.spawn_in(window, async move |_, window| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let value = paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = window.update(|window, cx| {
                    input.update(cx, |state, cx| state.set_value(value, window, cx))
                });
            }
        })
        .detach();
    }

    fn delete_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.selected_profile() else {
            return;
        };
        if self.tabs.iter().any(|tab| {
            (tab.worker.is_some() || tab.busy)
                && tab.profile.as_ref().is_some_and(|p| p.id == profile.id)
        }) {
            self.message(
                "Disconnect tabs using this connection before deleting it.",
                true,
                cx,
            );
            return;
        }
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let profile = profile.clone(); let weak = weak.clone();
            dialog.title("Delete connection?").child("The saved profile and its stored credential will be removed. SQL tabs are kept.")
                .footer({
                    let profile = profile.clone(); let weak = weak.clone();
                    div().flex().justify_end().gap_2().children(vec![Button::new("delete-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)), Button::new("delete-confirm").danger().label("Delete").on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let profile = profile.clone();
                        let _ = weak.update(cx, |this, cx| this.delete_profile_background(profile, cx));
                    })])
                })
        });
    }

    fn delete_profile_background(&mut self, profile: Profile, cx: &mut Context<Self>) {
        let cache = self.credentials.clone();
        let secrets = self.secret_store.clone();
        self.storage_busy = true;
        cx.spawn(async move |this, cx| {
            let id = profile.id.clone();
            let result = cx.background_spawn(async move {
                let mut store = Store::open_default()?; store.delete_profile(&profile.id)?;
                if let Ok(mut cache) = cache.lock() { cache.forget_profile(&profile.id); }
                store.cleanup_secrets(secrets.as_ref())
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.storage_busy = false;
                match result { Ok(remaining) => {
                    this.profiles.retain(|profile| profile.id != id); this.selected_profile = this.profiles.first().map(|p| p.id.clone());
                    for tab in &mut this.tabs {
                        if tab.profile.as_ref().is_some_and(|profile| profile.id == id) {
                            tab.profile = None;
                            tab.status = "Connection removed · SQL is preserved. Choose a connection before executing.".into();
                        }
                    }
                    this.message(if remaining == 0 { "Connection deleted" } else { "Profile deleted; OS credential deletion remains pending. Retry cleanup in settings." }, remaining > 0, cx);
                }, Err(error) => this.message(error.to_string(), true, cx) }
            });
        }).detach();
    }

    fn connect_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.worker.is_some() || tab.busy {
            return;
        }
        let Some(profile) = tab.profile.clone().or_else(|| self.selected_profile()) else {
            self.open_connection_form(false, window, cx);
            return;
        };
        let profile = latest_registered_profile(&profile, &self.profiles);
        self.prepare_connection(tab.id, profile, Credentials::new(String::new()), false, cx);
    }

    fn show_password_request(
        &mut self,
        request: PasswordRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let valid = self.tabs.iter().any(|tab| {
            tab.id == request.tab_id
                && !tab.busy
                && tab.worker.is_none()
                && tab.profile.as_ref().is_some_and(|profile| {
                    profile.credential_key() == request.profile.credential_key()
                })
        });
        if !valid {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password")
        });
        self.password_prompt = Some(PasswordPrompt {
            tab_id: request.tab_id,
            profile: request.profile.clone(),
            input: input.clone(),
            session_only: request.session_only,
        });
        let weak = cx.entity().downgrade();
        let cancel = weak.clone();
        let initial_focus = std::cell::Cell::new(true);
        let title = format!("Connect to {}", request.profile.name);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let weak = weak.clone();
            let cancel = cancel.clone();
            dialog
                .title(title.clone())
                .child(request.reason)
                .child(Input::new(&input).aria_label("Database password"))
                .show_cancel(true)
                .ok_text("Connect")
                .on_ok(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| this.submit_password_prompt(window, cx));
                    false
                })
                .on_cancel(move |_, window, cx| {
                    let _ = cancel.update(cx, |this, cx| {
                        if let Some(prompt) = this.password_prompt.take() {
                            prompt
                                .input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        cx.notify();
                    });
                    true
                })
        });
    }

    fn submit_password_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.password_prompt.take() else {
            return;
        };
        let password = Credentials::new(prompt.input.read(cx).value().to_string());
        prompt
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        window.close_dialog(cx);
        let valid = self.tabs.iter().any(|tab| {
            tab.id == prompt.tab_id
                && !tab.busy
                && tab.worker.is_none()
                && tab.profile.as_ref().is_some_and(|profile| {
                    profile.credential_key() == prompt.profile.credential_key()
                })
        });
        if !valid {
            self.message("The target connection changed or its tab closed. Connect again from the worksheet.", true, cx);
            return;
        }
        self.prepare_connection_input(
            prompt.tab_id,
            prompt.profile,
            password,
            ConnectionInputMode::Password {
                session_only: prompt.session_only,
            },
            cx,
        );
    }

    fn prepare_connection(
        &mut self,
        tab_id: u64,
        profile: Profile,
        entered: Credentials,
        test: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = if test {
            ConnectionInputMode::Test
        } else {
            ConnectionInputMode::SavedCredentials
        };
        self.prepare_connection_input(tab_id, profile, entered, mode, cx);
    }

    fn prepare_connection_input(
        &mut self,
        tab_id: u64,
        profile: Profile,
        entered: Credentials,
        mode: ConnectionInputMode,
        cx: &mut Context<Self>,
    ) {
        let test = matches!(mode, ConnectionInputMode::Test);
        let explicit = matches!(mode, ConnectionInputMode::Password { .. });
        let session_only = matches!(mode, ConnectionInputMode::Password { session_only: true });
        if test && (self.test_preparing || self.test_worker.is_some()) {
            return;
        }
        let occupied = self
            .tabs
            .iter()
            .filter(|tab| tab.busy || tab.worker.is_some())
            .count()
            + usize::from(self.test_preparing || self.test_worker.is_some());
        if occupied >= self.preferences.max_active_sessions {
            self.message(format!("All {} JDBC sessions are in use. Disconnect a worksheet or increase the session limit in Settings.", self.preferences.max_active_sessions), true, cx);
            return;
        }
        let attempt = if test {
            self.test_preparing = true;
            0
        } else {
            let Some(tab) = self.tab_mut(tab_id) else {
                return;
            };
            if tab.worker.is_some() || tab.busy {
                return;
            }
            tab.busy = true;
            tab.connection_attempt += 1;
            tab.connection_auth = None;
            tab.close_when_idle = false;
            tab.close_after_disconnect = false;
            tab.status = "Looking up saved credentials…".into();
            tab.profile = Some(profile.clone());
            tab.connection_attempt
        };
        let cache = self.credentials.clone();
        let secrets = self.secret_store.clone();
        let preparing_profile = profile.clone();
        self.message(
            if test {
                "Testing connection…"
            } else {
                "Preparing isolated JDBC session…"
            },
            false,
            cx,
        );
        cx.spawn(async move |this, cx| {
            let prepared = cx.background_spawn(async move {
                let store = Store::open_default()?;
                let profile = store.resolve_profile_driver(&preparing_profile)?;
                let entered_explicitly = explicit || !entered.expose().is_empty();
                let credentials = if profile.dialect() == jdbc::SqlDialect::SQLite || entered_explicitly {
                    entered
                } else {
                    let cache = cache.lock().map_err(|_| core::CoreError::SecretStore)?;
                    match store.saved_password(&profile, &cache, secrets.as_ref()) {
                        Ok(Some(password)) => password,
                        Ok(None) => {
                            return Ok(PreparedConnection::Prompt(
                                profile,
                                "Enter the password for this connection.",
                                false,
                            ));
                        }
                        Err(core::CoreError::SecretStore) => {
                            return Ok(PreparedConnection::Prompt(
                                profile,
                                "Secure storage could not be read. Enter a password for this session only.",
                                true,
                            ));
                        }
                        Err(error) => return Err(error),
                    }
                };
                let remember = (entered_explicitly
                    && !session_only
                    && !test
                    && profile.secret_policy != SecretPolicy::Never)
                    .then(|| Credentials::new(credentials.expose()));
                Ok::<_, core::CoreError>(PreparedConnection::Ready(RuntimePaths::discover()?.config(), profile, credentials, remember))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if test {
                    this.test_preparing = false;
                } else if !this.tabs.iter().any(|tab| {
                    tab.id == tab_id
                        && tab.busy
                        && tab.connection_attempt == attempt
                        && tab.profile.as_ref().is_some_and(|current| {
                            current.credential_key() == profile.credential_key()
                        })
                }) {
                    this.message("Connection preparation was cancelled because the worksheet changed.", false, cx);
                    return;
                }
                match prepared {
                    Ok(PreparedConnection::Ready(runtime, profile, credentials, remember)) => {
                        if test {
                            this.test_worker = Some(ConnectionWorker::connect(runtime, profile, credentials));
                            this.test_connected = false;
                        } else if let Some(tab) = this.tab_mut(tab_id) {
                            tab.profile = Some(profile.clone());
                            tab.connection_auth = Some(PendingConnectionAuth {
                                profile: profile.clone(),
                                password: remember,
                                session_only,
                            });
                            tab.worker = Some(ConnectionWorker::connect(runtime, profile, credentials));
                            tab.started = Some(Instant::now());
                            tab.status = "Connecting…".into();
                            tab.error = false;
                        }
                    }
                    Ok(PreparedConnection::Prompt(profile, reason, session_only)) => {
                        if test {
                            this.message(reason, session_only, cx);
                        } else {
                            if let Some(tab) = this.tab_mut(tab_id) {
                                tab.busy = false;
                                tab.profile = Some(profile.clone());
                                tab.status = reason.into();
                                tab.error = session_only;
                            }
                            this.password_requests.push(PasswordRequest {
                                tab_id,
                                profile,
                                reason,
                                session_only,
                            });
                        }
                    }
                    Err(error) => {
                        if !test && let Some(tab) = this.tab_mut(tab_id) {
                            tab.busy = false;
                            tab.status = error.to_string();
                            tab.error = true;
                        }
                        this.message(error.to_string(), true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remember_connected_password(
        &mut self,
        profile: Profile,
        password: Credentials,
        cx: &mut Context<Self>,
    ) {
        let cache = self.credentials.clone();
        let secrets = self.secret_store.clone();
        cx.spawn(async move |this, cx| {
            let saved = cx.background_spawn(async move {
                let mut store = Store::open_default()?;
                let mut cache = cache.lock().map_err(|_| core::CoreError::SecretStore)?;
                store.remember_password(&profile, password, &mut cache, secrets.as_ref())
            })
            .await;
            if let Err(error) = saved {
                let _ = this.update(cx, |this, cx| {
                    let message = format!(
                        "Connected, but the password was not saved. {error}. This session remains connected."
                    );
                    this.message(message, true, cx);
                });
            }
        })
        .detach();
    }

    fn can_test_connection(&self) -> bool {
        self.form.is_some()
            && !self.test_preparing
            && self.test_worker.is_none()
            && !self.storage_busy
            && !self.driver_loading
            && !self.driver_saving
    }

    fn test_connection(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_test_connection() {
            return;
        }
        let Some(form) = &self.form else {
            return;
        };
        let draft = match form.draft(cx) {
            Ok(draft) => draft,
            Err(error) => {
                self.message(error.to_string(), true, cx);
                return;
            }
        };
        let credentials = Credentials::new(form.password.read(cx).value().to_string());
        self.storage_busy = true;
        cx.spawn(async move |this, cx| {
            let profile = cx
                .background_spawn(async move { draft.validate_and_register() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.storage_busy = false;
                match profile {
                    Ok(profile) => this.prepare_connection(0, profile, credentials, true, cx),
                    Err(error) => this.message(error.to_string(), true, cx),
                }
            });
        })
        .detach();
    }

    fn execute_options(&self) -> jdbc::ExecuteOptions {
        jdbc::ExecuteOptions {
            page_rows: self.preferences.page_rows,
            row_limit: u64::from(self.preferences.row_limit),
            fetch_size: self.preferences.page_rows,
            query_timeout: Duration::from_secs(
                self.active_tab()
                    .and_then(|tab| tab.profile.as_ref())
                    .map(|profile| profile.query_timeout_secs)
                    .unwrap_or(30),
            ),
            ..Default::default()
        }
    }

    fn submit_active(
        &mut self,
        command: core::Command,
        label: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.active_tab_mut() else {
            return false;
        };
        if tab
            .table_data
            .as_ref()
            .is_some_and(|t| !t.drafts.is_empty())
            && !matches!(
                command,
                core::Command::ApplyTable { .. } | core::Command::Commit | core::Command::Rollback
            )
        {
            tab.status = "Unsent cell drafts remain. Apply them, or explicitly Discard before changing the result or session.".into();
            tab.error = true;
            cx.notify();
            return false;
        }
        let Some(worker) = &tab.worker else {
            self.message("Connect this SQL tab first.", true, cx);
            return false;
        };
        if tab.busy {
            return false;
        }
        if (tab.oracle_form.is_some() || tab.oracle_results.is_some())
            && !matches!(
                command,
                core::Command::CallOracle { .. }
                    | core::Command::FetchCall { .. }
                    | core::Command::CloseCallCursor(_)
                    | core::Command::CloseCall(_)
            )
        {
            tab.status = "Close the routine panel to return to the worksheet.".into();
            cx.notify();
            return false;
        }
        if tab.state.transaction == jdbc::TransactionState::Unknown
            && matches!(
                command,
                core::Command::Execute { .. }
                    | core::Command::CallOracle { .. }
                    | core::Command::ApplyTable { .. }
                    | core::Command::SetAutoCommit(_)
            )
        {
            tab.status = "Transaction outcome unknown. Reconnect and verify pending work before executing SQL.".into();
            tab.error = true;
            cx.notify();
            return false;
        }
        if tab.state.transaction == jdbc::TransactionState::ManualFailed
            && matches!(
                command,
                core::Command::Execute { .. }
                    | core::Command::CallOracle { .. }
                    | core::Command::LoadTable { .. }
                    | core::Command::ApplyTable { .. }
                    | core::Command::Metadata { .. }
                    | core::Command::Fetch { .. }
                    | core::Command::Commit
                    | core::Command::SetAutoCommit(_)
            )
        {
            tab.status = "Roll back to continue. This manual transaction has failed.".into();
            tab.error = true;
            cx.notify();
            return false;
        }
        if matches!(command, core::Command::Commit | core::Command::Rollback)
            && !tab.routine_boundary
            && matches!(
                tab.state.transaction,
                jdbc::TransactionState::AutoCommit | jdbc::TransactionState::Unknown
            )
        {
            tab.status = "Commit and rollback require a known manual transaction state".into();
            tab.error = true;
            cx.notify();
            return false;
        }
        let replaces_table = matches!(
            command,
            core::Command::Execute { .. }
                | core::Command::Metadata { .. }
                | core::Command::CallOracle { .. }
        );
        match worker.submit(command) {
            Ok(_) => {
                if replaces_table && tab.table_data.take().is_some() {
                    tab.grid.update(cx, |grid, cx| {
                        grid.delegate_mut().draft_values.clear();
                        grid.refresh(cx);
                    });
                }
                tab.busy = true;
                tab.cancelling = false;
                tab.error = false;
                tab.started = Some(Instant::now());
                tab.status = label.into();
                cx.notify();
                true
            }
            Err(error) => {
                tab.status = error.to_string();
                tab.error = true;
                cx.notify();
                false
            }
        }
    }

    fn execute(&mut self, cx: &mut Context<Self>) {
        if self.form.is_some() || self.settings.is_some() || self.show_commands || self.show_drivers
        {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.busy || tab.editor.read(cx).is_composing() {
            return;
        }
        let editor = tab.editor.read(cx);
        if editor.selection_count() > 1 {
            self.message(
                "Press Esc to keep one cursor before executing SQL.",
                true,
                cx,
            );
            return;
        }
        let selection = editor.selected_range();
        let sql = if selection.is_empty() {
            editor.value().to_string()
        } else {
            editor.selected_text().to_string()
        };
        // The library repeats its canonical dialect-specific single-statement guard.
        // Parsing is performed on the worker, never on the GUI thread.
        if sql.trim().is_empty() {
            self.message("Enter or select one SQL statement.", true, cx);
            return;
        }
        let parameters = match tab
            .parameters
            .iter()
            .enumerate()
            .map(|(index, input)| input.parameter(index as u32 + 1, cx))
            .collect::<core::CoreResult<Vec<_>>>()
        {
            Ok(parameters) => parameters,
            Err(error) => {
                self.message(error.to_string(), true, cx);
                return;
            }
        };
        let options = self.execute_options();
        if self.submit_active(
            core::Command::Execute {
                sql,
                parameters,
                options,
            },
            "Running…",
            cx,
        ) && let Some(tab) = self.active_tab_mut()
        {
            tab.result_id = None;
            tab.metadata_target = None;
            tab.metadata_result_id = None;
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if let Some(worker) = &tab.worker {
            match worker.cancel() {
                Ok(()) => {
                    tab.cancelling = true;
                    tab.status = "Cancellation requested — waiting for the driver…".into();
                }
                Err(error) => {
                    tab.status = error.to_string();
                    tab.error = true;
                }
            }
        }
        cx.notify();
    }

    fn force_close(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut()
            && let Some(worker) = &tab.worker
        {
            match worker.force_close() {
                Ok(()) => {
                    tab.status = "Terminating session — transaction outcome is uncertain".into();
                    tab.cancelling = true;
                }
                Err(error) => {
                    tab.status = error.to_string();
                    tab.error = true;
                }
            }
        }
        cx.notify();
    }

    fn fetch_next(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab_mut()
            && tab.oracle_results.is_some()
        {
            Self::fetch_routine_page(tab, false);
            cx.notify();
            return;
        }
        let result = self.active_tab().and_then(|tab| tab.result_id);
        if let Some(result_id) = result {
            self.submit_active(
                core::Command::Fetch {
                    result_id,
                    page_rows: self.preferences.page_rows,
                },
                "Fetching next page…",
                cx,
            );
        }
    }

    fn metadata(&mut self, target: MetadataTarget, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            let support = match &target {
                MetadataTarget::Catalogs => tab.capabilities.metadata_catalogs,
                MetadataTarget::Schemas => tab.capabilities.metadata_schemas,
                MetadataTarget::Tables(_) => tab.capabilities.metadata_tables,
                MetadataTarget::Columns(_, _) => tab.capabilities.metadata_columns,
                MetadataTarget::PrimaryKeys(_, _) => tab.capabilities.metadata_primary_keys,
            };
            if support == jdbc::Support::Unsupported {
                self.message(
                    "This JDBC driver reports this metadata operation as unsupported",
                    true,
                    cx,
                );
                return;
            }
        }
        let dialect = self
            .active_tab()
            .and_then(|tab| tab.profile.as_ref())
            .map_or(jdbc::SqlDialect::Generic, core::Profile::dialect);
        let request = match &target {
            MetadataTarget::Catalogs => jdbc::MetadataRequest::Catalogs,
            MetadataTarget::Schemas => jdbc::MetadataRequest::Schemas {
                catalog: self
                    .active_tab()
                    .and_then(|tab| tab.selected_catalog.clone()),
                pattern: None,
            },
            MetadataTarget::Tables(schema) => jdbc::MetadataRequest::Tables {
                catalog: self
                    .active_tab()
                    .and_then(|tab| tab.selected_catalog.clone()),
                schema_pattern: (!schema.is_empty())
                    .then(|| core::metadata_exact_pattern_for_dialect(schema, dialect)),
                table_pattern: None,
                types: vec!["TABLE".into(), "VIEW".into()],
            },
            MetadataTarget::Columns(schema, table) => jdbc::MetadataRequest::Columns {
                catalog: self
                    .active_tab()
                    .and_then(|tab| tab.selected_catalog.clone()),
                schema_pattern: (!schema.is_empty())
                    .then(|| core::metadata_exact_pattern_for_dialect(schema, dialect)),
                table_pattern: Some(core::metadata_exact_pattern_for_dialect(table, dialect)),
                column_pattern: None,
            },
            MetadataTarget::PrimaryKeys(schema, table) => jdbc::MetadataRequest::PrimaryKeys {
                catalog: self
                    .active_tab()
                    .and_then(|tab| tab.selected_catalog.clone()),
                schema: schema.clone(),
                table: table.clone(),
            },
        };
        if self.submit_active(
            core::Command::Metadata {
                request,
                options: self.execute_options(),
            },
            "Loading metadata…",
            cx,
        ) && let Some(tab) = self.active_tab_mut()
        {
            tab.result_id = None;
            tab.metadata_target = Some(target);
            tab.metadata_result_id = None;
            tab.metadata_limited = false;
        }
    }

    fn poll_recovery(&mut self, cx: &mut Context<Self>) {
        if self.recovery_busy
            || self.recovery_session.is_none()
            || self.recovery_retry_at.is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        let deletions = std::mem::take(&mut self.draft_deletions);
        let pending = if self.preferences.recovery_enabled {
            self.tabs
                .iter()
                .find(|tab| {
                    tab.dirty
                        && !tab.editor.read(cx).is_composing()
                        && tab.recovery_revision != tab.attempted_revision
                        && (tab
                            .edited_at
                            .is_some_and(|at| at.elapsed() >= Duration::from_secs(1))
                            || tab
                                .checkpoint_pending_since
                                .is_some_and(|at| at.elapsed() >= Duration::from_secs(5)))
                })
                .map(|tab| {
                    (
                        tab.id,
                        tab.recovery_revision,
                        core::Draft {
                            tab_id: tab.draft_id.clone(),
                            title: tab.title.clone(),
                            sql: tab.editor.read(cx).value().to_string(),
                            profile_id: tab.profile.as_ref().map(|p| p.id.clone()),
                            updated_at_unix: 0,
                        },
                    )
                })
        } else {
            None
        };
        if deletions.is_empty() && pending.is_none() {
            return;
        }
        self.recovery_busy = true;
        cx.spawn(async move |this, cx| {
            let revision = pending.as_ref().map(|(id, revision, _)| (*id, *revision));
            let (result, pending_deletions) = cx.background_spawn(async move {
                let mut completed = 0;
                let result = (|| {
                    let store = Store::open_default()?;
                    for id in &deletions {
                        store.delete_draft(id)?;
                        completed += 1;
                    }
                    if let Some((_, _, draft)) = pending {
                        store.save_draft(&draft)?;
                    }
                    Ok::<_, core::CoreError>(())
                })();
                (result, deletions.into_iter().skip(completed).collect::<Vec<_>>())
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.recovery_busy = false;
                this.draft_deletions.extend(pending_deletions);
                let retry = matches!(result, Err(core::CoreError::Storage(_)));
                this.recovery_retry_at = retry.then(|| Instant::now() + Duration::from_secs(5));
                if let Some((id, revision)) = revision && let Some(tab) = this.tab_mut(id) {
                    if !retry {
                        tab.attempted_revision = revision;
                    }
                    tab.recovery_failed = result.is_err();
                    if result.is_ok() {
                        tab.persisted_revision = revision;
                        tab.checkpoint_pending_since = (tab.recovery_revision != revision).then(Instant::now);
                    }
                }
                if let Err(error) = result {
                    this.quitting = false;
                    let message = if retry {
                        format!("Local recovery update failed. Retrying in five seconds. Existing drafts may remain on disk. {error}")
                    } else {
                        format!("Recovery write failed. Save this SQL to a file. {error}")
                    };
                    this.message(message, true, cx);
                }
                cx.notify();
            });
        }).detach();
    }

    fn poll_workers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll_recovery(cx);
        if self.quitting && self.tabs.is_empty() {
            self.continue_quit(window, cx);
        }
        let active_worksheet = self.active_tab().map(|tab| tab.id);
        let shell_focus = self.focus.clone();
        let mut changed = false;
        let mut verified_passwords = Vec::new();
        let mut authentication_prompts = Vec::new();
        let limits = (
            self.preferences.row_limit as usize,
            self.preferences.result_bytes,
        );
        for tab in &mut self.tabs {
            let mut events = Vec::new();
            if let Some(worker) = &tab.worker {
                while let Some(event) = worker.poll() {
                    if event.epoch == worker.epoch() {
                        events.push(event);
                    }
                }
            }
            for event in events {
                changed = true;
                if matches!(event.kind, core::EventKind::CancelAcknowledged(_)) {
                    tab.status = "Cancellation acknowledged — waiting for query completion…".into();
                    continue;
                }
                if matches!(event.kind, core::EventKind::Failed(_))
                    && event.job_id == 0
                    && tab.worker.as_ref().is_some_and(ConnectionWorker::is_busy)
                {
                    if let core::EventKind::Failed(error) = event.kind {
                        tab.status =
                            format!("Cancel/control failed: {error}. Query is still running.");
                        tab.error = true;
                    }
                    continue;
                }
                tab.state = event.state;
                tab.busy = false;
                tab.cancelling = false;
                if let Some(started) = tab.started.take() {
                    tab.elapsed = started.elapsed();
                }
                match event.kind {
                    core::EventKind::Connected {
                        capabilities,
                        worksheet,
                    } => {
                        if let Some(auth) = tab.connection_auth.take()
                            && let Some(password) = auth.password
                        {
                            verified_passwords.push((auth.profile, password));
                        }
                        tab.oracle_results = None;
                        tab.oracle_form = None;
                        tab.routine_boundary = false;
                        tab.worksheet_capabilities = worksheet;
                        tab.capabilities = capabilities;
                        tab.status = "Connected · independent session".into();
                        tab.error = false;
                    }
                    core::EventKind::Called(result) => {
                        Self::accept_call(tab, result, limits, window, cx);
                        if active_worksheet == Some(tab.id) {
                            let focus = tab
                                .visible_result_grid()
                                .map(|grid| grid.focus_handle(cx))
                                .unwrap_or_else(|| shell_focus.clone());
                            focus.focus(window, cx);
                            window.on_next_frame(move |window, cx| focus.focus(window, cx));
                        }
                    }
                    core::EventKind::CallPage(id, page) => {
                        Self::accept_call_page(tab, id, page, cx)
                    }
                    core::EventKind::CallCursorClosed(id) => {
                        if let Some(results) = &mut tab.oracle_results {
                            results.remove_cursor(id);
                        }
                        tab.status = "Cursor closed".into();
                    }
                    core::EventKind::CallClosed => {
                        tab.routine_boundary = event.state.connection
                            == jdbc::ConnectionState::Ready
                            && event.state.transaction == jdbc::TransactionState::Unknown
                            && tab
                                .oracle_results
                                .as_ref()
                                .is_some_and(|results| !results.failed);
                        tab.oracle_results = None;
                        tab.oracle_form = None;
                        if active_worksheet == Some(tab.id) {
                            let focus = tab.editor.focus_handle(cx);
                            focus.focus(window, cx);
                            window.on_next_frame(move |window, cx| focus.focus(window, cx));
                        }
                        tab.status = if tab.routine_boundary {
                            "Routine may have committed internally. Commit or roll back any remaining work before running SQL."
                        } else { "Routine results closed" }.into();
                    }
                    core::EventKind::TableLoaded { schema, result } => {
                        Self::accept_table_loaded(tab, schema, result, limits, cx)
                    }
                    core::EventKind::TableApplied { outcome, refreshed } => {
                        Self::accept_table_applied(tab, outcome, refreshed, limits, cx)
                    }
                    core::EventKind::Executed(result) => {
                        Self::accept_result(tab, result, limits, cx)
                    }
                    core::EventKind::Metadata(result) => {
                        Self::accept_metadata(tab, result, limits, cx)
                    }
                    core::EventKind::Fetched(page) => {
                        if tab.metadata_result_id.is_some() {
                            Self::append_metadata_page(tab, page);
                            continue;
                        }
                        let more = page.has_more;
                        let outcome = tab.grid.update(cx, |table, cx| {
                            let outcome = table.delegate_mut().buffer.append(page);
                            table.refresh(cx);
                            outcome
                        });
                        match outcome {
                            Ok(outcome) => {
                                tab.status = if outcome.limited {
                                    "Result limit reached · cursor closed".into()
                                } else if more {
                                    "Page loaded · more rows available".into()
                                } else {
                                    "All rows loaded".into()
                                };
                                if outcome.limited {
                                    Self::close_cursor(tab);
                                } else if !more {
                                    tab.result_id = None;
                                }
                            }
                            Err(error) => {
                                tab.status = error.to_string();
                                tab.error = true;
                                Self::close_cursor(tab);
                            }
                        }
                    }
                    core::EventKind::AutoCommitChanged => {
                        tab.routine_boundary = false;
                        if let Some(table) = tab.table_data.as_mut() {
                            table.stale = true;
                            table.applied = false;
                        }
                        tab.metadata_result_id = None;
                        tab.result_id = None;
                        tab.status = "Transaction mode updated".into();
                    }
                    core::EventKind::Committed => {
                        tab.routine_boundary = false;
                        if let Some(table) = tab.table_data.as_mut() {
                            // Unsent drafts retain their original PK/value predicates across
                            // transaction boundaries; conflicts are checked on the next Apply.
                            if table.drafts.is_empty() {
                                table.stale = true;
                            }
                            table.applied = false;
                        }
                        tab.metadata_result_id = None;
                        tab.result_id = None;
                        tab.status = "Committed".into();
                    }
                    core::EventKind::RolledBack => {
                        tab.routine_boundary = false;
                        if let Some(table) = tab.table_data.as_mut() {
                            // Unsent drafts retain their original PK/value predicates across
                            // transaction boundaries; conflicts are checked on the next Apply.
                            if table.drafts.is_empty() {
                                table.stale = true;
                            }
                            table.applied = false;
                        }
                        tab.metadata_result_id = None;
                        tab.result_id = None;
                        tab.status = "Rolled back".into();
                    }
                    core::EventKind::ResultClosed => {
                        tab.metadata_result_id = None;
                        tab.result_id = None;
                    }
                    core::EventKind::Closed => {
                        tab.routine_boundary = false;
                        if let Some(table) = tab.table_data.as_mut() {
                            table.stale = true;
                        }
                        tab.connection_auth = None;
                        tab.close_when_idle = false;
                        tab.metadata_result_id = None;
                        tab.worker = None;
                        tab.result_id = None;
                        tab.status = if event.state.transaction == jdbc::TransactionState::Unknown {
                            "Session terminated · outcome unknown".into()
                        } else {
                            "Disconnected".into()
                        };
                    }
                    core::EventKind::Failed(error) => {
                        tab.routine_boundary = false;
                        if let Some(results) = &mut tab.oracle_results {
                            results.failed = true;
                        }
                        if let Some(auth) = tab.connection_auth.take()
                            && core::authentication_rejected(&auth.profile, &error)
                        {
                            authentication_prompts.push(PasswordRequest { tab_id: tab.id, profile: auth.profile, reason: "Authentication failed. Check the user name and enter the password again.", session_only: auth.session_only });
                        }
                        tab.metadata_result_id = None;
                        tab.status = error.to_string();
                        tab.error = true;
                        tab.result_id = None;
                        tab.close_when_idle = false;
                        tab.close_after_disconnect = false;
                        if matches!(
                            event.state.connection,
                            jdbc::ConnectionState::Broken | jdbc::ConnectionState::Closed
                        ) {
                            tab.worker = None;
                            if let Some(table) = tab.table_data.as_mut() {
                                table.stale = true;
                            }
                        }
                    }
                    core::EventKind::CancelAcknowledged(_) => {}
                }
                if tab.close_when_idle
                    && !tab.busy
                    && tab.worker.is_some()
                    && let Some(worker) = &tab.worker
                {
                    if worker
                        .submit(core::Command::Close {
                            policy: jdbc::ClosePolicy::RejectIfPending,
                        })
                        .is_ok()
                    {
                        tab.close_when_idle = false;
                        tab.busy = true;
                        tab.status = "Disconnecting…".into();
                    } else {
                        tab.close_when_idle = false;
                    }
                }
            }
            if tab.busy
                && tab
                    .started
                    .is_some_and(|started| started.elapsed().as_millis() % 250 < 35)
            {
                changed = true;
            }
        }
        let mut test_events = Vec::new();
        if let Some(worker) = &self.test_worker {
            while let Some(event) = worker.poll() {
                test_events.push(event);
            }
        }
        for event in test_events {
            changed = true;
            match event.kind {
                core::EventKind::Connected { .. } => {
                    self.test_connected = true;
                    if let Some(worker) = &self.test_worker {
                        let _ = worker.submit(core::Command::Close {
                            policy: jdbc::ClosePolicy::RollbackPending,
                        });
                    }
                }
                core::EventKind::Closed => {
                    self.test_worker = None;
                    self.message("Connection test succeeded · test session closed", false, cx);
                }
                core::EventKind::Failed(error) => {
                    self.test_worker = None;
                    self.message(
                        format!("Connection test failed: {error}. The password was not changed."),
                        true,
                        cx,
                    );
                }
                _ => {}
            }
        }
        for (profile, password) in verified_passwords {
            self.remember_connected_password(profile, password, cx);
        }
        self.password_requests.extend(authentication_prompts);
        if !window.has_active_dialog(cx) {
            self.password_prompt = None;
            if !self.password_requests.is_empty() {
                let request = self.password_requests.remove(0);
                self.show_password_request(request, window, cx);
            }
        }
        for tab in &mut self.tabs {
            if tab.close_after_disconnect && tab.close_revision != Some(tab.recovery_revision) {
                tab.close_after_disconnect = false;
                tab.close_revision = None;
                tab.status = "New SQL edits preserved; this tab stays open".into();
                self.quitting = false;
                changed = true;
            }
        }
        let closed: Vec<u64> = self
            .tabs
            .iter()
            .filter(|tab| tab.close_after_disconnect && tab.worker.is_none() && !tab.busy)
            .map(|tab| tab.id)
            .collect();
        let continue_quit = !closed.is_empty() && self.quitting;
        for id in closed {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.id == id)
                && !tab.draft_id.is_empty()
            {
                self.draft_deletions.push(tab.draft_id.clone());
            }
            self.tabs.retain(|tab| tab.id != id);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            changed = true;
        }
        if continue_quit {
            self.continue_quit(window, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn close_cursor(tab: &mut QueryTab) {
        if let Some(result_id) = tab.result_id.take()
            && let Some(worker) = &tab.worker
            && worker
                .submit(core::Command::CloseResult { result_id })
                .is_ok()
        {
            tab.busy = true;
        }
    }

    fn accept_result(
        tab: &mut QueryTab,
        result: jdbc::QueryResult,
        limits: (usize, usize),
        cx: &mut Context<Self>,
    ) {
        tab.has_result = true;
        tab.error = false;
        match result {
            jdbc::QueryResult::Rows {
                result_id,
                columns,
                page,
            } => {
                let more = page.has_more;
                tab.result_id = more.then_some(result_id);
                let outcome = tab.grid.update(cx, |table, cx| {
                    table.delegate_mut().buffer = ResultBuffer::new(columns, limits.0, limits.1);
                    let result = table.delegate_mut().buffer.append(page);
                    table.refresh(cx);
                    result
                });
                match outcome {
                    Ok(outcome) => {
                        tab.status = if outcome.limited {
                            "Result limit reached · remaining rows not loaded".into()
                        } else if more {
                            "Query completed · more rows available".into()
                        } else {
                            "Query completed · all rows loaded".into()
                        };
                        if outcome.limited {
                            Self::close_cursor(tab);
                        }
                    }
                    Err(error) => {
                        tab.status = error.to_string();
                        tab.error = true;
                        Self::close_cursor(tab);
                    }
                }
            }
            jdbc::QueryResult::Update { affected } => {
                tab.result_id = None;
                tab.grid.update(cx, |table, cx| {
                    table.delegate_mut().buffer = ResultBuffer::new(vec![], limits.0, limits.1);
                    table.refresh(cx);
                });
                tab.status = affected
                    .map(|rows| format!("Statement completed · {rows} rows affected"))
                    .unwrap_or_else(|| {
                        "Statement completed · affected row count unavailable".into()
                    });
            }
        }
    }

    fn accept_metadata(
        tab: &mut QueryTab,
        result: jdbc::QueryResult,
        limits: (usize, usize),
        cx: &mut Context<Self>,
    ) {
        match (&tab.metadata_target, result) {
            (
                Some(
                    MetadataTarget::Catalogs | MetadataTarget::Schemas | MetadataTarget::Tables(_),
                ),
                jdbc::QueryResult::Rows {
                    columns,
                    page,
                    result_id,
                },
            ) => {
                match &tab.metadata_target {
                    Some(MetadataTarget::Catalogs) => tab.catalogs.clear(),
                    Some(MetadataTarget::Schemas) => {
                        tab.schemas.clear();
                        tab.tables.clear();
                        tab.selected_schema = None;
                    }
                    Some(MetadataTarget::Tables(schema)) => {
                        tab.tables.clear();
                        tab.selected_schema = Some(schema.clone());
                    }
                    _ => {}
                }
                tab.metadata_columns = columns;
                tab.metadata_result_id = Some(result_id);
                Self::append_metadata_page(tab, page);
            }
            (_, result) => {
                tab.metadata_target = None;
                tab.metadata_result_id = None;
                Self::accept_result(tab, result, limits, cx);
            }
        }
    }
    fn append_metadata_page(tab: &mut QueryTab, page: jdbc::Page) {
        const EXPLORER_BYTES: usize = 8 * 1024 * 1024;
        let mut used = tab
            .catalogs
            .iter()
            .chain(tab.schemas.iter())
            .map(String::len)
            .sum::<usize>()
            + tab
                .tables
                .iter()
                .map(|(name, kind)| name.len() + kind.len())
                .sum::<usize>();
        let string_at = |row: &[jdbc::Value], name: &str| {
            tab.metadata_columns
                .iter()
                .position(|column| {
                    column.label.eq_ignore_ascii_case(name)
                        || column.name.eq_ignore_ascii_case(name)
                })
                .and_then(|index| row.get(index))
                .and_then(|value| {
                    if let jdbc::Value::Text(value) = value {
                        Some(value.clone())
                    } else {
                        None
                    }
                })
        };
        let mut capped = page.limit_reached;
        for row in &page.rows {
            let names = match &tab.metadata_target {
                Some(MetadataTarget::Catalogs) => {
                    string_at(row, "TABLE_CAT").map(|name| (name, String::new()))
                }
                Some(MetadataTarget::Schemas) => {
                    string_at(row, "TABLE_SCHEM").map(|name| (name, String::new()))
                }
                Some(MetadataTarget::Tables(_)) => string_at(row, "TABLE_NAME")
                    .map(|name| (name, string_at(row, "TABLE_TYPE").unwrap_or_default())),
                _ => None,
            };
            if let Some((name, kind)) = names {
                used = used.saturating_add(name.len()).saturating_add(kind.len());
                if used > EXPLORER_BYTES {
                    capped = true;
                    break;
                }
                match &tab.metadata_target {
                    Some(MetadataTarget::Catalogs) => tab.catalogs.push(name),
                    Some(MetadataTarget::Schemas) => tab.schemas.push(name),
                    Some(MetadataTarget::Tables(_)) => tab.tables.push((name, kind)),
                    _ => {}
                }
            }
        }
        tab.metadata_limited = capped;
        if capped && page.has_more {
            if let Some(result_id) = tab.metadata_result_id.take()
                && let Some(worker) = &tab.worker
                && worker
                    .submit(core::Command::CloseResult { result_id })
                    .is_ok()
            {
                tab.busy = true;
            }
        } else if !page.has_more {
            tab.metadata_result_id = None;
        }
        tab.status = if capped {
            "Metadata row/memory limit reached · use a narrower schema scope".into()
        } else if page.has_more {
            "Metadata page loaded · use Load more objects to continue".into()
        } else {
            "Metadata loaded · filter objects in the explorer".into()
        };
    }
    fn fetch_metadata(&mut self, cx: &mut Context<Self>) {
        if let Some(result_id) = self.active_tab().and_then(|tab| tab.metadata_result_id) {
            self.submit_active(
                core::Command::Fetch {
                    result_id,
                    page_rows: self.preferences.page_rows,
                },
                "Loading more objects…",
                cx,
            );
        }
    }

    fn action_allowed(&self, action: &dyn Action, cx: &App) -> bool {
        let tab = self.active_tab();
        let connected = tab.is_some_and(|tab| tab.worker.is_some());
        let ready = tab.is_some_and(|tab| tab.worker.is_some() && !tab.busy);
        if action.as_any().is::<ExecuteQuery>() {
            return ready
                && tab.is_some_and(|tab| {
                    !tab.editor.read(cx).is_composing()
                        && tab.oracle_form.is_none()
                        && tab.oracle_results.is_none()
                        && !matches!(
                            tab.state.transaction,
                            jdbc::TransactionState::Unknown | jdbc::TransactionState::ManualFailed
                        )
                });
        }
        if action.as_any().is::<CancelQuery>() {
            return connected && tab.is_some_and(|tab| tab.busy);
        }
        if action.as_any().is::<Commit>()
            && tab.is_some_and(|tab| tab.state.transaction == jdbc::TransactionState::ManualFailed)
        {
            return false;
        }
        if action.as_any().is::<Commit>() || action.as_any().is::<Rollback>() {
            return ready
                && tab.is_some_and(|tab| {
                    tab.oracle_results.is_none()
                        && tab.oracle_form.is_none()
                        && (tab.routine_boundary
                            || !matches!(
                                tab.state.transaction,
                                jdbc::TransactionState::AutoCommit
                                    | jdbc::TransactionState::Unknown
                            ))
                });
        }
        if action.as_any().is::<FetchNext>() {
            return ready
                && tab.is_some_and(|tab| {
                    tab.routine_has_page()
                        || (tab.oracle_results.is_none()
                            && tab.oracle_form.is_none()
                            && tab.result_id.is_some())
                });
        }
        if action.as_any().is::<Connect>() {
            return !connected
                && tab.is_some_and(|tab| !tab.busy)
                && self.selected_profile.is_some();
        }
        if action.as_any().is::<Disconnect>() {
            return ready;
        }
        if action.as_any().is::<CopyResult>() {
            return tab
                .and_then(QueryTab::visible_result_grid)
                .is_some_and(|grid| !grid.read(cx).delegate().buffer.rows().is_empty());
        }
        if action.as_any().is::<EditConnection>() {
            return self.selected_profile.is_some() && !self.storage_busy;
        }
        if action.as_any().is::<CloseQuery>()
            || action.as_any().is::<SaveQuery>()
            || action.as_any().is::<SaveQueryAs>()
        {
            return tab.is_some();
        }
        true
    }

    fn copy_grid_selection(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else { return };
        let Some(grid) = tab.visible_result_grid() else {
            return;
        };
        let table = grid.read(cx);
        let TableSelection::Cell(row, column) = table.selection() else {
            self.copy_result(cx);
            return;
        };
        match table.delegate().cell_text_to_copy(row, column) {
            Ok(value) => {
                cx.write_to_clipboard(ClipboardItem::new_string(value));
                self.message("Cell value copied", false, cx);
            }
            Err(error) => self.message(error, true, cx),
        }
    }

    fn copy_result(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(grid) = tab.visible_result_grid() else {
            return;
        };
        let table = grid.read(cx);
        let values = match table.delegate().selected_values(table.selection()) {
            Ok(values) => values,
            Err(error) => {
                self.message(error, true, cx);
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_spawn(async move { core::copy_tsv(&values) })
                .await;
            let _ = this.update(cx, |this, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.message("Selection copied as TSV · NULL = \\N", false, cx);
            });
        })
        .detach();
    }

    fn inspect_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let table = tab.grid.read(cx);
        let TableSelection::Cell(row, col) = table.selection() else {
            self.message(
                "Select one result cell to inspect its full delivered value",
                false,
                cx,
            );
            return;
        };
        let Some(value) = table
            .delegate()
            .buffer
            .rows()
            .get(row)
            .and_then(|row| row.get(col))
            .cloned()
        else {
            return;
        };
        let title = table
            .delegate()
            .buffer
            .columns()
            .get(col)
            .map(|col| format!("{} · {}", col.label, col.type_name))
            .unwrap_or_else(|| "Cell value".into());
        cx.spawn_in(window, async move |this, cx| {
            let text = cx.background_spawn(async move { core::value_text(&value) }).await;
            let _ = this.update_in(cx, |_, window, cx| {
                let editor = cx.new(|cx| EditorState::new(window, cx).soft_wrap(false).default_value(text).searchable(true));
                let initial_focus = std::cell::Cell::new(true);
                window.open_dialog(cx, move |dialog, window, cx| {
                    if initial_focus.replace(false) { editor.focus_handle(cx).focus(window, cx); }
                    dialog.title(title.clone()).w(px(760.)).child(div().v_flex().gap_3().child(div().text_sm().child("Read-only delivered value. The worker rejects cells over its configured limit; no hidden server fetch occurs." )).child(Editor::new(&editor).readonly(true).h(px(400.)).aria_label("Read-only full cell value")))
                });
            });
        }).detach();
    }

    fn open_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open SQL file".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read_path = path.clone();
            let result = cx
                .background_spawn(async move { crate::sql_file::load(&read_path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((sql, version)) => {
                    this.new_tab(window, cx);
                    if let Some(tab) = this.active_tab_mut() {
                        tab.editor
                            .update(cx, |editor, cx| editor.set_value(sql, window, cx));
                        tab.path = Some(path.clone());
                        tab.file_version = Some(version);
                        tab.title = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        tab.dirty = false;
                    }
                    this.message(
                        "SQL file opened; database session was not restored",
                        false,
                        cx,
                    );
                }
                Err(error) => this.message(error.to_string(), true, cx),
            });
        })
        .detach();
    }

    fn save_sql(&mut self, close_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_sql_as(close_after, false, window, cx);
    }
    fn save_sql_as(
        &mut self,
        close_after: bool,
        new_file: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.save_pending {
            self.message(
                "This tab is still saving. New edits remain open; save again after completion.",
                false,
                cx,
            );
            return;
        }
        tab.save_pending = true;
        let id = tab.id;
        let text = tab.editor.read(cx).value().to_string();
        let existing = if new_file { None } else { tab.path.clone() };
        let expected = if new_file { None } else { tab.file_version };
        let new_path = existing
            .is_none()
            .then(|| cx.prompt_for_new_path(std::path::Path::new("."), Some("query.sql")));
        cx.spawn_in(window, async move |this, cx| {
            let path = match existing {
                Some(path) => path,
                None => match new_path.unwrap().await {
                    Ok(Ok(Some(path))) => path,
                    _ => { let _ = this.update(cx, |this, cx| { if let Some(tab) = this.tab_mut(id) { tab.save_pending = false; } this.quitting = false; cx.notify(); }); return; },
                },
            };
            let write_path = path.clone();
            let saved_text = text.clone();
            let result = cx.background_spawn(async move { crate::sql_file::save(&write_path, &text, expected) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(tab) = this.tab_mut(id) { tab.save_pending = false; }
                match result {
                    Ok(version) => {
                        let mut unchanged = false;
                        if let Some(tab) = this.tab_mut(id) {
                            unchanged = tab.editor.read(cx).value().as_ref() == saved_text;
                            tab.dirty = !unchanged;
                            if unchanged { tab.attempted_revision = tab.recovery_revision; }
                            tab.path = Some(path.clone()); tab.file_version = Some(version);
                            tab.title = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        }
                        if unchanged && let Some(tab) = this.tabs.iter().find(|tab| tab.id == id) && !tab.draft_id.is_empty() { this.draft_deletions.push(tab.draft_id.clone()); }
                        this.message(if unchanged { "SQL saved" } else { "SQL snapshot saved; newer edits remain unsaved" }, false, cx);
                        if close_after && unchanged { this.close_tab_after_edits(id, window, cx); }
                        else if close_after { this.quitting = false; }
                    }
                    Err(crate::sql_file::Error::Changed) => {
                        this.quitting = false;
                        let weak = cx.entity().downgrade();
                        window.open_dialog(cx, move |dialog, _, _| {
                            let weak = weak.clone();
                            dialog.title("SQL file changed outside this tab").child("The file on disk and your edits were both preserved. Save your edits to a different file, or keep editing. Existing files are not silently overwritten.")
                                .footer(div().flex().justify_end().gap_2().child(Button::new("file-conflict-cancel").label("Keep editing").on_click(|_, window, cx| window.close_dialog(cx)))
                                    .child(Button::new("file-conflict-save-as").primary().label("Save to another file…").on_click(move |_, window, cx| { window.close_dialog(cx); let _ = weak.update(cx, |this, cx| { if let Some(index) = this.tabs.iter().position(|tab| tab.id == id) { this.active = index; this.save_sql_as(close_after, true, window, cx); } }); })))
                        });
                        this.message("External SQL file changes detected; original preserved", true, cx);
                    }
                    Err(error) => { this.quitting = false; this.message(error.to_string(), true, cx); }
                }
            });
        }).detach();
    }

    fn request_close_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_cell_discard_before_close(id, true, window, cx) {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        if tab.save_pending {
            self.quitting = false;
            self.message(
                "SQL save is still in progress. The tab remains open until it finishes.",
                false,
                cx,
            );
            return;
        }
        if !tab.dirty {
            self.close_tab_after_edits(id, window, cx);
            return;
        }
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let weak = weak.clone();
            dialog
                .title("Save changes to this SQL tab?")
                .child("Unsaved SQL is only in memory. Transaction handling is a separate step.")
                .footer({
                    let save = weak.clone();
                    let discard = weak.clone();
                    let cancel = weak.clone();
                    div().flex().justify_end().gap_2().children(vec![
                        Button::new("dirty-cancel").label("Keep editing").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = cancel.update(cx, |this, _| this.quitting = false);
                            },
                        ),
                        Button::new("dirty-discard").label("Discard SQL").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = discard.update(cx, |this, cx| {
                                    if let Some(tab) = this.tab_mut(id) {
                                        tab.dirty = false;
                                    }
                                    this.close_tab_after_edits(id, window, cx);
                                });
                            },
                        ),
                        Button::new("dirty-save")
                            .primary()
                            .label("Save SQL…")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = save.update(cx, |this, cx| {
                                    if let Some(index) =
                                        this.tabs.iter().position(|tab| tab.id == id)
                                    {
                                        this.active = index;
                                        this.save_sql(true, window, cx);
                                    }
                                });
                            }),
                    ])
                })
        });
    }

    fn close_tab_after_edits(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        if tab.worker.is_none() && !tab.busy {
            if !tab.draft_id.is_empty() {
                self.draft_deletions.push(tab.draft_id.clone());
            }
            self.tabs.retain(|tab| tab.id != id);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.focus_query(window, cx);
            self.continue_quit(window, cx);
            cx.notify();
            return;
        }
        if tab.busy {
            self.message("This tab is busy. Cancel or terminate its session before closing it; SQL remains open.", true, cx);
            self.quitting = false;
            return;
        }
        self.disconnect_tab(id, true, window, cx);
    }

    fn disconnect_tab(
        &mut self,
        id: u64,
        close_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm_cell_discard_before_close(id, close_tab, window, cx) {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        if tab.busy {
            self.message(
                "Cancel the running operation before disconnecting.",
                true,
                cx,
            );
            return;
        }
        if tab.oracle_results.is_some() && tab.worker.is_some() {
            self.quitting = false;
            self.message(
                "Close the routine results before disconnecting this worksheet.",
                true,
                cx,
            );
            return;
        }
        let needs_resolution = !matches!(
            tab.state.transaction,
            jdbc::TransactionState::AutoCommit | jdbc::TransactionState::ManualIdle
        );
        if needs_resolution {
            let failed = !tab.routine_boundary
                && matches!(
                    tab.state.transaction,
                    jdbc::TransactionState::ManualFailed | jdbc::TransactionState::Unknown
                );
            let weak = cx.entity().downgrade();
            window.open_dialog(cx, move |dialog, _, _| {
                let weak = weak.clone();
                dialog.title("Resolve the pending transaction").child("This session may contain uncommitted changes. Choose what to do before disconnecting; SQL is never replayed.")
                    .footer({
                        let commit = weak.clone(); let rollback = weak.clone(); let cancel = weak.clone();
                        div().flex().justify_end().gap_2().children(vec![Button::new("tx-cancel").label("Keep session").on_click(move |_, window, cx| { window.close_dialog(cx); let _ = cancel.update(cx, |this, _| this.quitting = false); }),
                        Button::new("tx-rollback").label("Rollback & disconnect").on_click(move |_, window, cx| { window.close_dialog(cx); let _ = rollback.update(cx, |this, cx| this.resolve_and_close(id, false, close_tab, cx)); }),
                        Button::new("tx-commit").primary().label("Commit & disconnect").disabled(failed).on_click(move |_, window, cx| { window.close_dialog(cx); let _ = commit.update(cx, |this, cx| this.resolve_and_close(id, true, close_tab, cx)); })])
                    })
            });
        } else if let Some(tab) = self.tab_mut(id)
            && let Some(worker) = &tab.worker
        {
            match worker.submit(core::Command::Close {
                policy: jdbc::ClosePolicy::RejectIfPending,
            }) {
                Ok(_) => {
                    tab.busy = true;
                    tab.close_after_disconnect = close_tab;
                    tab.close_revision = close_tab.then_some(tab.recovery_revision);
                    tab.status = "Disconnecting…".into();
                }
                Err(error) => {
                    tab.error = true;
                    tab.status = error.to_string();
                }
            }
        }
        cx.notify();
    }

    fn resolve_and_close(
        &mut self,
        id: u64,
        commit: bool,
        close_tab: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tab_mut(id)
            && let Some(worker) = &tab.worker
        {
            if commit && tab.state.transaction == jdbc::TransactionState::ManualFailed {
                tab.status =
                    "Roll back to continue; commit is unavailable after a transaction failure"
                        .into();
                tab.error = true;
                cx.notify();
                return;
            }
            match worker.submit(if commit {
                core::Command::Commit
            } else {
                core::Command::Rollback
            }) {
                Ok(_) => {
                    tab.busy = true;
                    tab.close_when_idle = true;
                    tab.close_after_disconnect = close_tab;
                    tab.close_revision = close_tab.then_some(tab.recovery_revision);
                    tab.status = if commit {
                        "Committing…"
                    } else {
                        "Rolling back…"
                    }
                    .into();
                }
                Err(error) => {
                    tab.error = true;
                    tab.status = error.to_string();
                }
            }
        }
        cx.notify();
    }

    fn toggle_auto_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .active_tab()
            .is_some_and(|tab| tab.capabilities.transactions == jdbc::Support::Unsupported)
        {
            self.message("This driver only supports auto-commit", false, cx);
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.busy {
            return;
        }
        if tab.state.transaction == jdbc::TransactionState::AutoCommit {
            self.submit_active(
                core::Command::SetAutoCommit(false),
                "Switching to manual transactions…",
                cx,
            );
        } else if tab.state.transaction == jdbc::TransactionState::ManualIdle {
            self.submit_active(
                core::Command::SetAutoCommit(true),
                "Enabling auto-commit…",
                cx,
            );
        } else {
            window.open_dialog(cx, |dialog, _, _| dialog.title("Finish the transaction first").child("Commit or roll back this session before enabling auto-commit. An uncertain outcome requires reconnection."));
        }
    }

    fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty()
            && !self.draft_deletions.is_empty()
            && self.recovery_retry_at.is_some()
        {
            let weak = cx.entity().downgrade();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let weak = weak.clone();
                dialog.title("Recovery cleanup is pending")
                    .child("A previously saved SQL draft may remain on disk. Keep the app open to retry cleanup, or quit with the existing draft.")
                    .show_cancel(true).ok_text("Quit with existing draft")
                    .on_ok(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| { this.allow_window_close = true; cx.quit(); });
                        true
                    })
            });
            return;
        }
        self.quitting = true;
        self.continue_quit(window, cx);
    }
    fn continue_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.quitting {
            return;
        }
        if let Some(tab) = self.tabs.first() {
            self.request_close_tab(tab.id, window, cx);
        } else if !self.recovery_busy && self.draft_deletions.is_empty() {
            self.allow_window_close = true;
            cx.quit();
        }
    }

    fn focus_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.editor.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = Some(SettingsForm::new(
            self.preferences.clone(),
            &self.keybindings,
            window,
            cx,
        ));
        self.show_drivers = false;
        self.form = None;
        self.show_commands = false;
        cx.notify();
    }
    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.settings else {
            return;
        };
        let prefs = match form.preferences(cx) {
            Ok(prefs) => prefs,
            Err(error) => {
                self.message(error.to_string(), true, cx);
                return;
            }
        };
        let mut keys = std::collections::BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for (name, input) in &form.keybindings {
            let chord = input.read(cx).value().trim().to_lowercase();
            if !chord.is_empty() {
                let entry = crate::actions::registry()
                    .into_iter()
                    .find(|entry| entry.name == *name)
                    .unwrap();
                if KeyBinding::load(&chord, (entry.action)(), None, false, None, cx).is_err()
                    || !seen.insert(chord.clone())
                {
                    self.message("Shortcut is invalid or assigned twice. Use unique chords such as cmd-enter / ctrl-enter.", true, cx);
                    return;
                }
            }
            keys.insert((*name).to_owned(), chord);
        }
        self.storage_busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let next = prefs.clone();
            let saved_keys = keys.clone();
            let result = cx
                .background_spawn(async move { let mut store = Store::open_default()?; store.save_settings(&prefs, &keys) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.storage_busy = false;
                match result {
                    Ok(()) => {
                        if next.recovery_enabled && !this.preferences.recovery_enabled {
                            for tab in &mut this.tabs { if tab.dirty { tab.recovery_revision += 1; tab.edited_at = Some(Instant::now()); tab.checkpoint_pending_since = Some(Instant::now()); } }
                        }
                        this.preferences = next;
                        this.keybindings = saved_keys;
                        this.apply_theme(window, cx);
                        this.settings = None;
                        this.focus_query(window, cx);
                        this.message(
                            "Settings saved · Restart to apply shortcut changes · Limits apply to the next query",
                            false,
                            cx,
                        );
                    }
                    Err(error) => this.message(error.to_string(), true, cx),
                }
            });
        })
        .detach();
    }
    fn cleanup_secrets(&mut self, cx: &mut Context<Self>) {
        let secrets = self.secret_store.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { Store::open_default()?.cleanup_secrets(secrets.as_ref()) }).await;
            let _ = this.update(cx, |this, cx| match result { Ok(0) => this.message("Stored credential cleanup is complete", false, cx), Ok(_) => this.message("OS credential cleanup is still pending. Unlock the credential store and retry.", true, cx), Err(error) => this.message(error.to_string(), true, cx) });
        }).detach();
    }

    fn change_tab(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        self.active =
            (self.active as isize + direction).rem_euclid(self.tabs.len() as isize) as usize;
        self.show_drivers = false;
        self.form = None;
        self.settings = None;
        self.show_commands = false;
        self.tabs[self.active]
            .editor
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }
    fn focus_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            if tab.editor.focus_handle(cx).contains_focused(window, cx) {
                tab.grid.focus_handle(cx).focus(window, cx);
            } else if tab.grid.focus_handle(cx).contains_focused(window, cx) {
                self.search.focus_handle(cx).focus(window, cx);
            } else {
                tab.editor.focus_handle(cx).focus(window, cx);
            }
        }
    }
    fn apply_theme(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.preferences.theme {
            core::Theme::System => Theme::sync_system_appearance(Some(window), cx),
            core::Theme::Light => Theme::change(ThemeMode::Light, Some(window), cx),
            core::Theme::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        }
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Preferences are stored together. Serialize theme writes with Settings
        // so an old snapshot cannot disable newly enabled SQL recovery.
        if self.storage_busy {
            return;
        }
        self.storage_busy = true;
        cx.notify();
        let mode = if cx.theme().is_dark() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        Theme::change(mode, Some(window), cx);
        self.preferences.theme = if mode == ThemeMode::Dark {
            core::Theme::Dark
        } else {
            core::Theme::Light
        };
        let prefs = self.preferences.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { Store::open_default()?.save_preferences(&prefs) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.storage_busy = false;
                if let Err(error) = result {
                    this.message(error.to_string(), true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let filter = self.search.read(cx).value().to_lowercase();
        let profiles = self
            .profiles
            .iter()
            .filter(|profile| profile.name.to_lowercase().contains(&filter))
            .take(200)
            .map(|profile| {
                (
                    profile.id.clone(),
                    profile.name.clone(),
                    profile.username.clone(),
                    format!("{:?}", profile.dialect()),
                )
            })
            .collect::<Vec<_>>();
        let connected = self.active_tab().is_some_and(|tab| {
            tab.worker.is_some()
                && !tab.busy
                && tab.state.transaction != jdbc::TransactionState::ManualFailed
        });
        let object_filter = self.object_search.read(cx).value().to_lowercase();
        let catalogs = self
            .active_tab()
            .map(|tab| {
                tab.catalogs
                    .iter()
                    .filter(|name| name.to_lowercase().contains(&object_filter))
                    .take(200)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let schemas = self
            .active_tab()
            .map(|tab| {
                tab.schemas
                    .iter()
                    .filter(|name| name.to_lowercase().contains(&object_filter))
                    .take(200)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let tables = self
            .active_tab()
            .map(|tab| {
                tab.tables
                    .iter()
                    .filter(|(name, _)| name.to_lowercase().contains(&object_filter))
                    .take(200)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let metadata_more = self
            .active_tab()
            .is_some_and(|tab| tab.metadata_result_id.is_some());
        let schema = self
            .active_tab()
            .and_then(|tab| tab.selected_schema.clone());
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().muted.opacity(0.35))
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .h_12()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child("Connections"))
                    .child(
                        Button::new("add-connection")
                            .ghost()
                            .small()
                            .label("+")
                            .tooltip("New connection")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_connection_form(false, window, cx)
                            })),
                    ),
            )
            .child(
                Button::new("manage-drivers")
                    .ghost()
                    .small()
                    .label("Drivers…")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_driver_manager(window, cx)),
                    ),
            )
            .child(
                div().px_3().pb_3().child(
                    Input::new(&self.search)
                        .aria_label("Filter connections")
                        .small(),
                ),
            )
            .child(
                div()
                    .id("connection-list")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .px_2()
                    .children(profiles.iter().take(200).map(|(id, name, user, dialect)| {
                        let selected = self.selected_profile.as_ref() == Some(id);
                        let id = id.clone();
                        div()
                            .id(SharedString::from(format!("profile-{id}")))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(selected, |el| el.bg(cx.theme().accent))
                            .hover(|el| el.bg(cx.theme().accent.opacity(0.6)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_profile = Some(id.clone());
                                let selected = this.selected_profile();
                                if let Some(tab) = this.active_tab_mut()
                                    && tab.worker.is_none()
                                    && !tab.busy
                                {
                                    tab.profile = selected;
                                }
                                cx.notify();
                            }))
                            .child(div().text_sm().font_medium().child(name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{dialect} · {user}")),
                            )
                    })),
            )
            .when(profiles.is_empty(), |el| {
                el.child(
                    div()
                        .p_4()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .v_flex()
                        .gap_3()
                        .child(if self.profiles.is_empty() {
                            "Add a connection to get started."
                        } else {
                            "No matching connections"
                        })
                        .when(self.profiles.is_empty(), |el| {
                            el.child(
                                Button::new("first-connection")
                                    .primary()
                                    .label("New connection")
                                    .disabled(self.storage_busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_connection_form(false, window, cx)
                                    })),
                            )
                        }),
                )
            })
            .child(
                div()
                    .p_3()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("edit-connection")
                            .small()
                            .ghost()
                            .label("Edit")
                            .disabled(self.selected_profile.is_none() || self.storage_busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_connection_form(true, window, cx)
                            })),
                    )
                    .child(
                        Button::new("delete-connection")
                            .small()
                            .ghost()
                            .label("Delete")
                            .disabled(self.selected_profile.is_none() || self.storage_busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.delete_connection(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .h_10()
                    .px_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("DATABASE EXPLORER"),
                    )
                    .child(
                        Button::new("refresh-schema")
                            .ghost()
                            .xsmall()
                            .label("↻")
                            .tooltip("Load / refresh schemas for this tab")
                            .disabled(!connected)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.metadata(
                                    if this
                                        .active_tab()
                                        .and_then(|tab| tab.profile.as_ref())
                                        .is_some_and(|p| p.dialect() == jdbc::SqlDialect::SQLite)
                                    {
                                        MetadataTarget::Tables(String::new())
                                    } else {
                                        MetadataTarget::Schemas
                                    },
                                    cx,
                                )
                            })),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .v_flex()
                    .gap_2()
                    .child(
                        Input::new(&self.object_search)
                            .aria_label("Filter loaded objects")
                            .small(),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                Button::new("load-catalogs")
                                    .ghost()
                                    .xsmall()
                                    .label("Catalogs")
                                    .disabled(!connected)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.metadata(MetadataTarget::Catalogs, cx)
                                    })),
                            )
                            .child(
                                Button::new("more-objects")
                                    .ghost()
                                    .xsmall()
                                    .label("Load more objects")
                                    .disabled(!connected || !metadata_more)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.fetch_metadata(cx)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Up to 200 matching objects shown per level"),
                    ),
            )
            .child(
                div()
                    .id("schema-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .py_1()
                    .when(schemas.is_empty(), |el| {
                        el.child(
                            div()
                                .p_3()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(if connected {
                                    "Refresh to load schemas lazily."
                                } else {
                                    "Connect a tab to explore its database."
                                }),
                        )
                    })
                    .children(catalogs.iter().map(|name| {
                        let catalog = name.clone();
                        Button::new(SharedString::from(format!("catalog-{name}")))
                            .ghost()
                            .small()
                            .label(format!("◉ {name}"))
                            .w_full()
                            .justify_start()
                            .disabled(!connected)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tab) = this.active_tab_mut() {
                                    tab.selected_catalog = Some(catalog.clone());
                                }
                                this.metadata(MetadataTarget::Schemas, cx);
                            }))
                    }))
                    .children(schemas.iter().map(|name| {
                        let name = name.clone();
                        let label = format!(
                            "{}  {name}",
                            if schema.as_ref() == Some(&name) {
                                "⌄"
                            } else {
                                "›"
                            }
                        );
                        Button::new(SharedString::from(format!("schema-{name}")))
                            .ghost()
                            .small()
                            .label(label)
                            .w_full()
                            .justify_start()
                            .disabled(!connected)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.metadata(MetadataTarget::Tables(name.clone()), cx)
                            }))
                    }))
                    .children(tables.iter().map(|(name, kind)| {
                        let table = name.clone();
                        let schema = schema.clone().unwrap_or_default();
                        let label = format!("{}  {}", if kind == "VIEW" { "◇" } else { "▦" }, name);
                        let columns_table = table.clone();
                        let columns_schema = schema.clone();
                        let pk_schema = schema.clone();
                        let pk_table = table.clone();
                        let data_table = table.clone();
                        let data_schema = schema.clone();
                        div()
                            .pl_3()
                            .py_1()
                            .child(
                                Button::new(SharedString::from(format!("table-{table}")))
                                    .ghost()
                                    .small()
                                    .label(label)
                                    .w_full()
                                    .justify_start()
                                    .disabled(!connected)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        match core::preview_sql(
                                            this.active_tab()
                                                .and_then(|tab| tab.profile.as_ref())
                                                .map(Profile::dialect)
                                                .unwrap_or(jdbc::SqlDialect::Generic),
                                            (!schema.is_empty()).then_some(schema.as_str()),
                                            &table,
                                            200,
                                        ) {
                                            Ok(sql) => {
                                                let source_profile = this
                                                    .active_tab()
                                                    .and_then(|tab| tab.profile.clone());
                                                this.new_tab(window, cx);
                                                if let Some(tab) = this.active_tab_mut() {
                                                    tab.profile = source_profile;
                                                    tab.editor.update(cx, |editor, cx| {
                                                        editor.set_value(sql, window, cx)
                                                    });
                                                    tab.dirty = true;
                                                    tab.edited_at = Some(Instant::now());
                                                    tab.checkpoint_pending_since =
                                                        Some(Instant::now());
                                                    tab.recovery_revision += 1;
                                                }
                                                this.message(
                                                    "Preview SQL prepared. Review and execute it.",
                                                    false,
                                                    cx,
                                                );
                                            }
                                            Err(error) => this.message(error.to_string(), true, cx),
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .pl_5()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "data-{data_table}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .label("Open data")
                                        .disabled(!connected)
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.open_table_data(
                                                    data_schema.clone(),
                                                    data_table.clone(),
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "columns-{columns_table}"
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .label("Columns")
                                        .disabled(!connected)
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.metadata(
                                                    MetadataTarget::Columns(
                                                        columns_schema.clone(),
                                                        columns_table.clone(),
                                                    ),
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("pk-{pk_table}")))
                                            .ghost()
                                            .xsmall()
                                            .label("PK")
                                            .disabled(!connected)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.metadata(
                                                    MetadataTarget::PrimaryKeys(
                                                        pk_schema.clone(),
                                                        pk_table.clone(),
                                                    ),
                                                    cx,
                                                )
                                            })),
                                    ),
                            )
                    })),
            )
            .into_any_element()
    }

    fn field(label: &str, input: Entity<InputState>, cx: &App) -> AnyElement {
        div()
            .v_flex()
            .gap_1()
            .w_full()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(label.to_owned()),
            )
            .child(Input::new(&input).aria_label(label.to_owned()))
            .into_any_element()
    }
    fn oracle_connection_controls(sid: bool, tcps: bool, cx: &mut Context<Self>) -> Div {
        let identifiers = [(false, "Service name"), (true, "SID")];
        let selector = identifiers
            .into_iter()
            .enumerate()
            .map(|(index, (value, label))| {
                Button::new(("oracle-identifier", index))
                    .small()
                    .label(label)
                    .selected(sid == value)
                    .disabled(value && tcps)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = &mut this.form
                            && let Err(error) = form.use_oracle_sid(value)
                        {
                            this.message(error.to_string(), true, cx);
                        }
                        cx.notify();
                    }))
            });
        let transport_label = match (tcps, sid) {
            (true, _) => "TCPS transport",
            (false, true) => "TCP transport",
            (false, false) => "TCP transport · Click for TCPS",
        };
        div()
            .v_flex()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .children(selector)
                    .child(
                        Button::new("oracle-transport")
                            .small()
                            .label(transport_label)
                            .selected(tcps)
                            .disabled(sid)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(form) = &mut this.form
                                    && let Err(error) = form.use_oracle_tcps(!form.oracle_tcps)
                                {
                                    this.message(error.to_string(), true, cx);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .when(tcps || sid, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(if tcps {
                            "Switch to TCP to use a SID."
                        } else {
                            "Select Service name to use TCPS."
                        }),
                )
            })
    }
    fn render_connection_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.form else {
            return div().into_any_element();
        };
        let name = form.name.clone();
        let url = form.url.clone();
        let user = form.user.clone();
        let password = form.password.clone();
        let jars = form.jars.clone();
        let class = form.class.clone();
        let tls = form.tls.clone();
        let root_cert = form.root_cert.clone();
        let oracle_pem = form.oracle_pem.clone();
        let timeout = form.connect_timeout.clone();
        let query_timeout = form.query_timeout.clone();
        let policy = form.secret_policy;
        let password_label = if policy != SecretPolicy::Never
            && policy == form.base.secret_policy
            && self.profiles.iter().any(|p| p.id == form.base.id)
        {
            "Password (leave blank to reuse)"
        } else {
            "Password"
        };
        let dialect = jdbc::SqlDialect::from_jdbc_url(form.url.read(cx).value().as_ref());
        let postgres = dialect == jdbc::SqlDialect::PostgreSql;
        let oracle = dialect == jdbc::SqlDialect::Oracle;
        let sqlite = dialect == jdbc::SqlDialect::SQLite;
        let advanced = form.advanced;
        let tcps = form.oracle_tcps;
        let sid = form.oracle_sid;
        let managed = form.base.driver_id.is_some();
        let driver_selector = self.render_driver_selector(cx);
        let host = form.host.clone();
        let port = form.port.clone();
        let database = form.database.clone();
        div().id("connection-form-scroll").size_full().overflow_y_scroll().p_8()
            .child(div().max_w(px(800.)).mx_auto().v_flex().gap_5()
                .child(div().flex().items_center().justify_between().child(div().v_flex().gap_1().child(div().text_2xl().font_semibold().child("Connection settings")).child(div().text_sm().text_color(cx.theme().muted_foreground).child("JDBC driver · An isolated session for each SQL tab")))
                    .child(Button::new("close-form").ghost().label("Close").disabled(self.storage_busy).on_click(cx.listener(|this, _, window, cx| { this.form = None; this.focus_query(window, cx); cx.notify(); }))))
                .child(div().flex().gap_2().children([("PostgreSQL", "jdbc:postgresql://localhost:5432/database", "org.postgresql.Driver"), ("SQLite", "jdbc:sqlite:/absolute/path/database.sqlite", "org.sqlite.JDBC"), ("Oracle", "jdbc:oracle:thin:@//host:1521/service", "oracle.jdbc.OracleDriver"), ("Neo4j", "jdbc:neo4j://localhost:7687/?enableSQLTranslation=true", "org.neo4j.jdbc.Neo4jDriver"), ("Cassandra", "jdbc:cassandra://localhost:9042/workbench?localdatacenter=datacenter1", "com.ing.data.cassandra.jdbc.CassandraDriver")].into_iter().enumerate().map(|(index, (label, url, class))| Button::new(("db-preset", index)).small().label(label).on_click(cx.listener(move |this, _, window, cx| { if let Some(form) = &mut this.form { form.apply_example(url, class, window, cx); } this.apply_default_driver(window, cx); cx.notify(); })))))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Driver examples do not imply verified compatibility. Register the matching trusted JAR. SQLite has no network password; Oracle TCPS uses its own JDBC URL."))
                .child(Self::field("Connection name", name, cx))
                .when(postgres || oracle, |el| el.child(div().flex().gap_2().children([(false, "Basic connection"), (true, "Advanced JDBC URL")].into_iter().enumerate().map(|(index, (value, label))| Button::new(("connection-mode", index)).small().label(label).selected(advanced == value).on_click(cx.listener(move |this, _, window, cx| { let result = this.form.as_mut().map(|form| form.use_advanced(value, window, cx)); if let Some(Err(error)) = result { this.message(error.to_string(), true, cx); } cx.notify(); }))))))
                .when(!advanced && (postgres || oracle), |el| {
                    let label = if sid && oracle { "SID" } else if oracle { "Service name" } else { "Database" };
                    el.child(div().v_flex().gap_4()
                        .child(div().flex().gap_4().child(Self::field("Host", host, cx)).child(Self::field("Port", port, cx)))
                        .when(oracle, |row| row.child(Self::oracle_connection_controls(sid, tcps, cx)))
                        .child(Self::field(label, database, cx)))
                })
                .when(advanced || sqlite || (!postgres && !oracle), |el| el.child(Self::field("JDBC URL · credentials must use their own fields", url, cx)))
                .when(sqlite, |el| el.child(Button::new("choose-sqlite").label("Choose SQLite file…").on_click(cx.listener(|this, _, window, cx| this.browse_sqlite(window, cx)))))
                .child(div().flex().gap_4().child(Self::field("User", user, cx)).child(Self::field(password_label, password, cx)))
                .child(div().v_flex().gap_2().child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child("Remember password"))
                    .child(div().flex().gap_2().children([(SecretPolicy::Never, "Never"), (SecretPolicy::UntilExit, "Until app exit"), (SecretPolicy::OsStore, "OS secure store")].into_iter().enumerate().map(|(index, (value, label))| Button::new(("secret-policy", index)).small().label(label).selected(policy == value).on_click(cx.listener(move |this, _, _, cx| { if let Some(form) = &mut this.form { form.secret_policy = value; } cx.notify(); }))))))
                .child(driver_selector)
                .when(!managed, |el| el.child(div().border_t_1().border_color(cx.theme().border).pt_5().v_flex().gap_2()
                    .child(div().flex().justify_between().items_center().child(div().text_sm().font_medium().child("JDBC driver JARs")).child(Button::new("browse-jars").small().label("Choose files…").on_click(cx.listener(|this, _, window, cx| this.browse_jars(window, cx)))))
                    .child(Textarea::new(&jars).aria_label("JDBC driver JAR paths"))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("JARs are executable code. Register trusted files; their SHA-256 is verified before connecting."))))
                .when(!managed, |el| el.child(Self::field("Driver class", class, cx)))
                .when(postgres, |el| el.child(div().flex().gap_4().child(Self::field("TLS mode · verify-full is recommended", tls, cx)).child(Self::field("CA certificate path (optional)", root_cert, cx))))
                .when(oracle, |el| el.child(div().v_flex().gap_2().child(Self::field("Oracle TCPS · local CA PEM file (optional)", oracle_pem, cx)).child(div().text_xs().text_color(cx.theme().muted_foreground).child("Use a local PEM file path for a private CA. Hostname verification stays enabled. Leave empty for the runtime trust store."))))
                .child(div().flex().gap_4().child(Self::field("Connection timeout (seconds)", timeout, cx)).child(Self::field("Query timeout (seconds; 0 disables JDBC timer)", query_timeout, cx)))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Only general settings are saved in SQLite. Passwords use the selected policy; they are never stored in the profile."))
                .child(div().flex().justify_end().gap_2()
                    .child(Button::new("test-connection").label("Test connection").disabled(!self.can_test_connection()).on_click(cx.listener(|this, _, window, cx| this.test_connection(window, cx))))
                    .child(Button::new("save-connection").primary().label("Save connection").disabled(self.storage_busy || self.driver_loading).on_click(cx.listener(|this, _, window, cx| this.save_connection(window, cx))))))
            .into_any_element()
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.settings else {
            return div().into_any_element();
        };
        let page_rows = form.page_rows.clone();
        let row_limit = form.row_limit.clone();
        let max_mib = form.max_mib.clone();
        let max_sessions = form.max_sessions.clone();
        let font_size = form.font_size.clone();
        let theme = form.base.theme;
        let key_fields = form.keybindings.clone();
        div().id("settings-scroll").size_full().overflow_y_scroll().p_8().child(div().max_w(px(800.)).mx_auto().v_flex().gap_5()
            .child(div().text_2xl().font_semibold().child("Workspace settings"))
            .child(div().flex().gap_2().children([(core::Theme::System, "System"), (core::Theme::Light, "Light"), (core::Theme::Dark, "Dark")].into_iter().enumerate().map(|(index, (value, label))| Button::new(("theme-choice", index)).label(label).selected(theme == value).on_click(cx.listener(move |this, _, _, cx| { if let Some(form) = &mut this.settings { form.base.theme = value; } cx.notify(); })))))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child("Bounded results and responsive editing. Changes apply to the next query."))
            .child(div().flex().gap_4().child(Self::field("Rows per page", page_rows, cx)).child(Self::field("Maximum result rows", row_limit, cx)))
            .child(div().flex().gap_4().child(Self::field("Result memory per tab (MiB)", max_mib, cx)).child(Self::field("Editor font size", font_size, cx)))
            .child(Self::field("Maximum active JDBC sessions (1–32)", max_sessions, cx))
            .child(div().border_t_1().border_color(cx.theme().border).pt_4().v_flex().gap_2().child(div().text_sm().font_semibold().child("Privacy & recovery"))
                .child(div().text_sm().text_color(cx.theme().muted_foreground).child("Recovery saves SQL text locally in plaintext after one second idle or five seconds of continued editing, for 7 days. Results and passwords are excluded. Turning it off deletes existing recovery drafts."))
                .child(Button::new("toggle-recovery").label(if form.base.recovery_enabled { "Recovery enabled · Click to disable" } else { "Enable SQL crash recovery" }).selected(form.base.recovery_enabled).on_click(cx.listener(|this, _, _, cx| { if let Some(form) = &mut this.settings { form.base.recovery_enabled = !form.base.recovery_enabled; } cx.notify(); })))
                .child(Button::new("retry-secret-cleanup").label("Retry stored credential cleanup").on_click(cx.listener(|this, _, _, cx| this.cleanup_secrets(cx)))))
            .child(div().border_t_1().border_color(cx.theme().border).pt_4().v_flex().gap_2().child(div().font_semibold().child("Keyboard shortcuts"))
                .child(div().text_sm().child("Restart after saving. Blank disables an action shortcut. Editor find/undo keep their native defaults."))
                .children(key_fields.into_iter().map(|(name, input)| Self::field(name, input, cx))))
            .child(div().flex().justify_end().gap_2().child(Button::new("settings-cancel").label("Cancel").on_click(cx.listener(|this, _, window, cx| { this.settings = None; this.focus_query(window, cx); cx.notify(); }))).child(Button::new("settings-save").primary().label("Save settings").disabled(self.storage_busy).on_click(cx.listener(|this, _, window, cx| this.save_settings(window, cx))))))
            .into_any_element()
    }

    fn render_commands(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let filter = self.command_search.read(cx).value().to_lowercase();
        div().id("commands-scroll").size_full().overflow_y_scroll().p_8().child(div().max_w(px(800.)).mx_auto().v_flex().gap_4()
            .child(div().flex().items_center().justify_between().child(div().text_2xl().font_semibold().child("Find action"))
                .child(Button::new("commands-close").ghost().label("Close").on_click(cx.listener(|this, _, window, cx| { this.show_commands = false; this.focus_query(window, cx); cx.notify(); }))))
            .child(Input::new(&self.command_search).aria_label("Find an action"))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(if cfg!(target_os="macos") { "Editor: Cmd+F Find · Cmd+Z Undo · Option+Shift+Click add/remove cursor · Ctrl+G next occurrence" } else { "Editor: Ctrl+F Find · Ctrl+Z Undo · Alt+Shift+Click add/remove cursor · Alt+J next occurrence" }))
            .children(crate::actions::registry().into_iter().enumerate().filter(|(_, entry)| entry.name.to_lowercase().contains(&filter)).map(|(index, entry)| {
                let action = entry.action;
                let enabled = self.action_allowed(action().as_ref(), cx);
                Button::new(("command", index)).disabled(!enabled).ghost().label(format!("{}     {}", entry.name, self.keybindings.get(entry.name).map(String::as_str).unwrap_or(entry.shortcut()))).w_full().justify_start()
                    .on_click(cx.listener(move |this, _, window, cx| { this.show_commands = false; window.dispatch_action(action(), cx); cx.notify(); }))
            })))
            .into_any_element()
    }

    fn render_query(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let table_controls = self.render_table_controls(cx);
        let Some(tab) = self.active_tab() else {
            return div()
                .size_full()
                .v_flex()
                .items_center()
                .justify_center()
                .gap_4()
                .child(
                    div()
                        .text_2xl()
                        .font_semibold()
                        .child("A clear space for your data"),
                )
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Create a SQL tab and connect to a database."),
                )
                .child(
                    Button::new("empty-new-query")
                        .primary()
                        .label("New SQL tab")
                        .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
                )
                .into_any_element();
        };
        if tab.oracle_form.is_some() || tab.oracle_results.is_some() {
            return self.render_routine(cx);
        }
        let connected = tab.worker.is_some();
        let busy = tab.busy;
        let c = &tab.capabilities;
        let supports_transactions = c.transactions != jdbc::Support::Unsupported;
        let capabilities = format!(
            "Transactions: {:?}\nCancellation: {:?}\nQuery timeout: {:?}\nCatalogs: {:?}\nSchemas: {:?}\nTables: {:?}\nColumns: {:?}\nPrimary keys: {:?}\nStreaming: {:?}\nVerified TLS: {:?}",
            c.transactions,
            c.cancellation,
            c.query_timeout,
            c.metadata_catalogs,
            c.metadata_schemas,
            c.metadata_tables,
            c.metadata_columns,
            c.metadata_primary_keys,
            c.streaming,
            c.tls_verified
        );
        let tab_id = tab.id;
        let editor = tab.editor.clone();
        let grid = tab.grid.clone();
        let profile_label = tab
            .profile
            .as_ref()
            .map(|profile| {
                let transport = match profile.dialect() {
                    jdbc::SqlDialect::PostgreSql => format!("TLS {}", profile.ssl_mode()),
                    jdbc::SqlDialect::SQLite if profile.jdbc_url.contains(":memory:") => {
                        "In-memory".into()
                    }
                    jdbc::SqlDialect::SQLite => "Local file".into(),
                    jdbc::SqlDialect::Oracle
                        if profile.jdbc_url.to_ascii_lowercase().contains("tcps:") =>
                    {
                        "TLS".into()
                    }
                    _ => "Driver connection".into(),
                };
                let user = if profile.username.is_empty() {
                    String::new()
                } else {
                    format!(" / {}", profile.username)
                };
                format!("{}{user} · {transport} · session {}", profile.name, tab.id)
            })
            .unwrap_or_else(|| "No connection selected".into());
        let transaction_label = match tab.state.transaction {
            jdbc::TransactionState::AutoCommit if !supports_transactions => "Auto only",
            jdbc::TransactionState::AutoCommit => "Auto-commit",
            jdbc::TransactionState::ManualIdle => "Manual · idle",
            jdbc::TransactionState::ManualActive => "Manual · pending",
            jdbc::TransactionState::ManualFailed => "Manual · failed",
            jdbc::TransactionState::Unknown if tab.routine_boundary => "Manual · routine boundary",
            jdbc::TransactionState::Unknown => "Transaction unknown",
        };
        let failed_transaction = tab.state.transaction == jdbc::TransactionState::ManualFailed;
        let cannot_execute =
            failed_transaction || tab.state.transaction == jdbc::TransactionState::Unknown;
        let oracle_manual = tab
            .profile
            .as_ref()
            .is_some_and(|p| p.dialect() == jdbc::SqlDialect::Oracle)
            && tab.state.transaction != jdbc::TransactionState::AutoCommit;
        let manual = tab.routine_boundary
            || !matches!(
                tab.state.transaction,
                jdbc::TransactionState::AutoCommit | jdbc::TransactionState::Unknown
            );
        let range = editor.read(cx).selected_range();
        let scope = if range.is_empty() {
            "Document · one statement".into()
        } else {
            format!("Selection · {} bytes", range.len())
        };
        let rows = grid.read(cx).delegate().buffer.rows().len();
        let bytes = grid.read(cx).delegate().buffer.bytes();
        let limited = grid.read(cx).delegate().buffer.limited();
        let can_fetch = tab.result_id.is_some() && !busy;
        let status = tab.status.clone();
        let error = tab.error;
        let elapsed = tab
            .started
            .map(|start| start.elapsed())
            .unwrap_or(tab.elapsed);
        let can_force = tab.cancelling && elapsed >= Duration::from_secs(5);
        let has_result = tab.has_result;
        let parameters_visible = tab.show_parameters;
        let parameter_count = tab.parameters.len();
        let parameter_fields = tab
            .parameters
            .iter()
            .map(|p| (p.kind.clone(), p.value.clone()))
            .collect::<Vec<_>>();
        div().v_flex().size_full()
            .when(failed_transaction, |el| el.child(div().px_4().py_2().bg(cx.theme().danger.opacity(0.12)).text_color(cx.theme().danger).text_sm().child("Roll back to continue · execution, metadata and commit are blocked for this failed transaction")))
            .when(tab.dirty, |el| el.child(div().px_4().py_1().flex().items_center().justify_between().bg(cx.theme().muted).child(div().text_xs().child(if !self.preferences.recovery_enabled { "Unsaved SQL is in memory only · Enable crash recovery in Settings" } else if self.recovery_session.is_none() { "Recovery unavailable · Save SQL files explicitly" } else if tab.recovery_failed { "Recovery write failed · Save this SQL file explicitly" } else if tab.persisted_revision == tab.recovery_revision { "Recovery draft saved locally in plaintext · 7-day retention" } else { "Recovery enabled · Waiting for draft save" })).child(Button::new("recovery-settings").ghost().xsmall().label("Recovery settings").on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))))))
            .child(div().h_11().px_4().flex().items_center().justify_between().border_b_1().border_color(cx.theme().border)
                .child(div().flex_1().min_w_0().flex().items_center().gap_2().child(div().size_2().rounded_full().bg(if connected { cx.theme().primary } else { cx.theme().muted_foreground })).child(div().min_w_0().truncate().text_sm().font_medium().child(profile_label)))
                .child(if connected {
                    Button::new("disconnect-tab").ghost().small().label("Disconnect").disabled(busy).on_click(cx.listener(move |this, _, window, cx| this.disconnect_tab(tab_id, false, window, cx)))
                } else { Button::new("connect-tab").small().primary().label("Connect").disabled(busy || self.selected_profile.is_none()).on_click(cx.listener(|this, _, window, cx| this.connect_current(window, cx))) }))
            .child(div().min_h_12().py_2().px_3().flex().flex_wrap().items_center().gap_2().border_b_1().border_color(cx.theme().border)
                .child(Button::new("execute-query").primary().small().label("▶  Execute").tooltip(if cfg!(target_os="macos") { "Cmd+Enter · Run selected SQL or one statement" } else { "Ctrl+Enter · Run selected SQL or one statement" }).disabled(!connected || busy || cannot_execute || editor.read(cx).is_composing()).on_click(cx.listener(|this, _, _, cx| this.execute(cx))))
                .child(Button::new("cancel-query").small().ghost().label("■  Cancel").disabled(!busy).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))))
                .when(can_force, |el| el.child(Button::new("force-close").small().danger().label("Terminate session").on_click(cx.listener(|this, _, _, cx| this.force_close(cx)))))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(scope))
                .when(tab.profile.as_ref().is_some_and(|p| p.dialect() == jdbc::SqlDialect::Oracle), |el| el.child(
                    Button::new("oracle-call").small().ghost().label("Call routine…")
                        .tooltip("Call an Oracle function or procedure and open its OUT results")
                        .disabled(!connected || busy || tab.worksheet_capabilities.callable_ref_cursors != jdbc::Support::Supported || cannot_execute)
                        .on_click(cx.listener(|this, _, window, cx| this.open_routine(window, cx)))))
                .child(Button::new("parameters-toggle").ghost().small().label(format!("Parameters ({parameter_count})")).on_click(cx.listener(|this, _, _, cx| { if let Some(tab) = this.active_tab_mut() { tab.show_parameters = !tab.show_parameters; } cx.notify(); })))
                .child(div().flex_1())
                .child(Button::new("session-capabilities").small().ghost().label("Capabilities").disabled(!connected).on_click(move |_, window, cx| { let text = capabilities.clone(); window.open_dialog(cx, move |dialog, _, _| dialog.title("Driver capabilities").child(div().text_sm().child("Supported / Unsupported / Unknown are driver reports, not a product compatibility certification.")).child(div().v_flex().gap_2().children(text.lines().map(|line| div().child(line.to_owned()))))); }))
                .child(Button::new("transaction-mode").small().ghost().label(transaction_label).tooltip(if !supports_transactions { "This driver only supports auto-commit." } else if oracle_manual { "Oracle DDL may implicitly commit even in manual mode. Rollback cannot undo an implicit commit." } else { "Choose auto-commit or finish a manual transaction with Commit / Rollback." }).disabled(!connected || busy || failed_transaction || !supports_transactions).on_click(cx.listener(|this, _, window, cx| this.toggle_auto_commit(window, cx))))
                .child(Button::new("commit-query").small().label("Commit").disabled(!connected || busy || !manual || failed_transaction).on_click(cx.listener(|this, _, _, cx| { this.submit_active(core::Command::Commit, "Committing…", cx); })))
                .child(Button::new("rollback-query").small().label("Rollback").disabled(!connected || busy || !manual).on_click(cx.listener(|this, _, _, cx| { this.submit_active(core::Command::Rollback, "Rolling back…", cx); }))))
            .when(parameters_visible, |el| el.child(div().id("parameters-panel").max_h(px(220.)).overflow_y_scroll().p_3().border_b_1().border_color(cx.theme().border).v_flex().gap_2()
                .child(div().flex().items_center().justify_between().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Positional JDBC parameters (?) · typed values · never substituted into SQL"))
                    .child(Button::new("add-parameter").xsmall().label("Add parameter").disabled(parameter_count >= 100 || busy).on_click(cx.listener(|this, _, window, cx| { if let Some(tab) = this.active_tab_mut() { tab.parameters.push(ParameterInput::new(window, cx)); } cx.notify(); }))))
                .children(parameter_fields.into_iter().enumerate().map(|(index, (kind, value))| div().flex().items_center().gap_2()
                    .child(div().w_8().text_xs().child(format!("{}", index + 1)))
                    .child(Select::new(&kind).w(px(175.)).small().accessibility_label("Parameter type"))
                    .child(Input::new(&value).small().flex_1())
                    .child(Button::new(("remove-parameter", index)).ghost().xsmall().label("Remove").disabled(busy).on_click(cx.listener(move |this, _, _, cx| { if let Some(tab) = this.active_tab_mut() && index < tab.parameters.len() { tab.parameters.remove(index); } cx.notify(); })))))))
            .child(table_controls)
            .child(div().flex_1().min_h_0().child(v_resizable(("query-panes", tab_id))
                .child(resizable_panel().size(px(300.)).size_range(px(140.)..px(1200.)).child(Editor::new(&editor).aria_label("SQL editor").size_full().text_size(px(self.preferences.editor_font_size))))
                .child(resizable_panel().size_range(px(180.)..px(1200.)).child(div().v_flex().size_full()
                    .child(div().h_10().px_4().flex().items_center().gap_3().border_b_1().border_color(cx.theme().border).bg(cx.theme().muted.opacity(0.22))
                        .child(div().text_sm().font_semibold().child("Results"))
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(if tab.table_data.is_some() { "TABLE DATA" } else { "READ ONLY" }))
                        .child(div().flex_1())
                        .child(Button::new("inspect-cell").xsmall().ghost().label("Inspect cell").disabled(rows == 0).on_click(cx.listener(|this, _, window, cx| this.inspect_cell(window, cx))))
                        .child(Button::new("copy-result").xsmall().ghost().label("Copy selection").disabled(rows == 0).on_click(cx.listener(|this, _, _, cx| this.copy_result(cx))))
                        .child(Button::new("fetch-next").xsmall().label("Next page").disabled(!can_fetch).on_click(cx.listener(|this, _, _, cx| this.fetch_next(cx)))))
                    .child(div().flex_1().min_h_0()
                        .when(has_result, |el| el.key_context("ResultGrid")
                            .on_action(cx.listener(|this, _: &EditTableCell, window, cx| this.edit_selected_cell(window, cx)))
                            .on_action(cx.listener(|this, _: &CopyGridSelection, _, cx| this.copy_grid_selection(cx)))
                            .child(DataTable::new(&grid)))
                        .when(!has_result, |el| el.child(div().size_full().v_flex().gap_2().items_center().justify_center().text_color(cx.theme().muted_foreground).child(div().text_lg().child("Your query results appear here")))))
                    .child(div().px_4().py_2().border_t_1().border_color(cx.theme().border).flex().items_center().justify_between().text_xs().text_color(cx.theme().muted_foreground)
                        .child(format!("{rows} rows loaded · {:.1} MiB{}", bytes as f64 / (1024. * 1024.), if limited { " · LIMIT REACHED" } else { "" }))
                        .child(format!("{:.2}s", elapsed.as_secs_f64())))))))
            .child(div().px_4().py_2().min_h(px(38.)).border_t_1().border_color(cx.theme().border).text_sm().text_color(if error { cx.theme().danger } else { cx.theme().muted_foreground }).child(status))
            .into_any_element()
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let content = if self.show_drivers {
            self.render_driver_manager(cx)
        } else if self.form.is_some() {
            self.render_connection_form(cx)
        } else if self.settings.is_some() {
            self.render_settings(cx)
        } else if self.show_commands {
            self.render_commands(cx)
        } else {
            self.render_query(cx)
        };
        let tab_items = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                (
                    index,
                    tab.id,
                    format!("{}{}", tab.title, if tab.dirty { " •" } else { "" }),
                    tab.busy,
                )
            })
            .collect::<Vec<_>>();
        div()
            .key_context("Workbench")
            .track_focus(&self.focus)
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &ExecuteQuery, _, cx| this.execute(cx)))
            .on_action(cx.listener(|this, _: &SelectNextOccurrence, window, cx| {
                this.select_next_occurrence(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CancelQuery, _, cx| this.cancel(cx)))
            .on_action(cx.listener(|this, _: &NewQuery, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &CloseQuery, window, cx| {
                if let Some(tab) = this.active_tab() {
                    this.request_close_tab(tab.id, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &SaveQuery, window, cx| this.save_sql(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SaveQueryAs, window, cx| {
                this.save_sql_as(false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenQuery, window, cx| this.open_sql(window, cx)))
            .on_action(cx.listener(|this, _: &NewConnection, window, cx| {
                this.open_connection_form(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &EditConnection, window, cx| {
                this.open_connection_form(true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Connect, window, cx| this.connect_current(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Disconnect, window, cx| {
                if let Some(tab) = this.active_tab() {
                    this.disconnect_tab(tab.id, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowCommands, window, cx| {
                this.show_drivers = false;
                this.show_commands = true;
                this.form = None;
                this.settings = None;
                this.command_search.focus_handle(cx).focus(window, cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ShowDrivers, window, cx| {
                    this.open_driver_manager(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &ShowSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleTheme, window, cx| this.toggle_theme(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &NextQuery, window, cx| this.change_tab(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousQuery, window, cx| this.change_tab(-1, window, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.focus_next(window, cx)))
            .on_action(cx.listener(|this, _: &Commit, _, cx| {
                this.submit_active(core::Command::Commit, "Committing…", cx);
            }))
            .on_action(cx.listener(|this, _: &Rollback, _, cx| {
                this.submit_active(core::Command::Rollback, "Rolling back…", cx);
            }))
            .on_action(cx.listener(|this, _: &FetchNext, _, cx| this.fetch_next(cx)))
            .on_action(cx.listener(|this, _: &CopyResult, _, cx| this.copy_result(cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.request_quit(window, cx)))
            .child(
                TitleBar::new().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .size_full()
                        .px_3()
                        .child(img(self.app_icon.clone()).size_6())
                        .child(div().text_sm().font_semibold().child("DB Workbench"))
                        .child(div().flex_1())
                        .child(
                            Button::new("find-action")
                                .ghost()
                                .small()
                                .label(if cfg!(target_os = "macos") {
                                    "Find action  ⌘⇧A"
                                } else {
                                    "Find action  Ctrl⇧A"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_commands = true;
                                    this.form = None;
                                    this.settings = None;
                                    this.command_search.focus_handle(cx).focus(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("theme-switch")
                                .ghost()
                                .small()
                                .label(if cx.theme().is_dark() {
                                    "Light"
                                } else {
                                    "Dark"
                                })
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.toggle_theme(window, cx)
                                    }),
                                ),
                        )
                        .child(
                            Button::new("settings")
                                .ghost()
                                .small()
                                .label("Settings")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings(window, cx)
                                })),
                        ),
                ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("workspace-panes")
                        .child(
                            resizable_panel()
                                .size(px(250.))
                                .size_range(px(200.)..px(420.))
                                .fixed()
                                .child(sidebar),
                        )
                        .child(
                            resizable_panel().child(
                                div()
                                    .v_flex()
                                    .size_full()
                                    .child(
                                        div()
                                            .id("sql-tabs")
                                            .h_11()
                                            .flex()
                                            .items_center()
                                            .overflow_x_scroll()
                                            .border_b_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().muted.opacity(0.2))
                                            .children(tab_items.into_iter().map(
                                                |(index, id, label, busy)| {
                                                    div()
                                                        .id(("query-tab", id))
                                                        .h_full()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .px_3()
                                                        .border_r_1()
                                                        .border_color(cx.theme().border)
                                                        .when(index == self.active, |el| {
                                                            el.bg(cx.theme().background)
                                                                .border_b_2()
                                                                .border_color(cx.theme().primary)
                                                        })
                                                        .child(
                                                            Button::new(("select-tab", id))
                                                                .ghost()
                                                                .small()
                                                                .label(format!(
                                                                    "{}{}",
                                                                    if busy { "◌ " } else { "" },
                                                                    label
                                                                ))
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.active = index;
                                                                        this.show_drivers = false;
                                                                        this.form = None;
                                                                        this.settings = None;
                                                                        this.show_commands = false;
                                                                        if let Some(tab) =
                                                                            this.active_tab()
                                                                        {
                                                                            tab.editor
                                                                                .focus_handle(cx)
                                                                                .focus(window, cx);
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            Button::new(("close-tab", id))
                                                                .ghost()
                                                                .xsmall()
                                                                .label("×")
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.request_close_tab(
                                                                            id, window, cx,
                                                                        )
                                                                    },
                                                                )),
                                                        )
                                                },
                                            ))
                                            .child(
                                                Button::new("new-query")
                                                    .ghost()
                                                    .small()
                                                    .label("+")
                                                    .tooltip("New SQL tab")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.new_tab(window, cx)
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(div().flex_1().min_h_0().child(content)),
                            ),
                        ),
                ),
            )
            .child(
                div()
                    .h_7()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted.opacity(0.2))
                    .text_xs()
                    .child(
                        div()
                            .truncate()
                            .text_color(if self.status_error {
                                cx.theme().danger
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(self.status.clone()),
                    )
                    .when_some(
                        self.active_tab().and_then(|tab| tab.profile.as_ref()),
                        |el, profile| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .pl_4()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{} · {:?}", profile.name, profile.dialect())),
                            )
                        },
                    ),
            )
    }
}

impl Drop for Workbench {
    fn drop(&mut self) {
        if let Some(session) = self.recovery_session.take() {
            let _ = std::thread::Builder::new()
                .name("recovery-release".into())
                .spawn(move || drop(session));
        }
    }
}
