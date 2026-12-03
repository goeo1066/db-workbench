use crate::{
    CoreError, CoreResult, Credentials, Profile,
    jdbc::{self, *},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};
static EPOCH: AtomicU64 = AtomicU64::new(1);

pub enum Command {
    CallOracle {
        request: CallRequest,
        options: ExecuteOptions,
    },
    FetchCall {
        result_id: ResultId,
        page_rows: u32,
    },
    CloseCallCursor(ResultId),
    CloseCall(CallId),
    LoadTable {
        identity: crate::TableIdentity,
        options: ExecuteOptions,
    },
    ApplyTable {
        schema: crate::TableSchema,
        updates: Vec<crate::TableUpdate>,
        refresh: crate::TableUpdate,
        options: ExecuteOptions,
    },
    Execute {
        sql: String,
        parameters: Vec<Parameter>,
        options: ExecuteOptions,
    },
    Fetch {
        result_id: ResultId,
        page_rows: u32,
    },
    CloseResult {
        result_id: ResultId,
    },
    Metadata {
        request: MetadataRequest,
        options: ExecuteOptions,
    },
    SetAutoCommit(bool),
    Commit,
    Rollback,
    Close {
        policy: ClosePolicy,
    },
}
pub enum EventKind {
    TableLoaded {
        schema: crate::TableSchema,
        result: QueryResult,
    },
    TableApplied {
        outcome: ApplyOutcome,
        refreshed: CoreResult<QueryResult>,
    },
    Connected {
        capabilities: Capabilities,
        worksheet: WorksheetCapabilities,
    },
    Executed(QueryResult),
    Called(CallResult),
    CallPage(ResultId, Page),
    CallCursorClosed(ResultId),
    CallClosed,
    Fetched(Page),
    Metadata(QueryResult),
    AutoCommitChanged,
    Committed,
    RolledBack,
    ResultClosed,
    CancelAcknowledged(CancelReceipt),
    Closed,
    Failed(CoreError),
}
pub struct WorkerEvent {
    pub epoch: u64,
    pub job_id: u64,
    pub state: SessionState,
    pub kind: EventKind,
}
pub type JobId = u64;
/// Injectable test boundary. Actual JDBC integration is tested separately.
pub trait SessionBackend: Send {
    fn perform(&mut self, command: Command) -> CoreResult<EventKind>;
    fn state(&self) -> SessionState;
    fn capabilities(&self) -> Capabilities;
    fn worksheet_capabilities(&self) -> WorksheetCapabilities {
        WorksheetCapabilities::default()
    }
    fn control(&self) -> Arc<dyn SessionControl>;
}
pub trait SessionControl: Send + Sync {
    fn cancel(&self) -> jdbc::Result<CancelReceipt>;
    fn force_close(&self) -> jdbc::Result<()>;
}
struct JdbcControl(CancelHandle);
impl SessionControl for JdbcControl {
    fn cancel(&self) -> jdbc::Result<CancelReceipt> {
        self.0.cancel()
    }
    fn force_close(&self) -> jdbc::Result<()> {
        self.0.force_close()
    }
}
struct JdbcBackend {
    session: Session,
    dialect: SqlDialect,
    worksheet: WorksheetCapabilities,
    result: Option<ResultId>,
}
impl JdbcBackend {
    fn clear_result(&mut self) -> CoreResult<()> {
        if let Some(id) = self.result.take() {
            self.session.close_result(id)?;
        }
        Ok(())
    }
    fn remember(&mut self, result: &QueryResult) {
        self.result = match result {
            QueryResult::Rows {
                result_id, page, ..
            } if page.has_more => Some(*result_id),
            _ => None,
        };
    }
}
include!("table_backend.rs");

impl SessionBackend for JdbcBackend {
    fn perform(&mut self, command: Command) -> CoreResult<EventKind> {
        Ok(match command {
            Command::CallOracle { request, options } => {
                self.clear_result()?;
                EventKind::Called(self.session.call(&request, options)?)
            }
            Command::FetchCall {
                result_id,
                page_rows,
            } => EventKind::CallPage(result_id, self.session.fetch_call(result_id, page_rows)?),
            Command::CloseCallCursor(id) => {
                self.session.close_call_cursor(id)?;
                EventKind::CallCursorClosed(id)
            }
            Command::CloseCall(id) => {
                self.session.close_call(id)?;
                EventKind::CallClosed
            }
            Command::LoadTable { identity, options } => self.load_table(identity, options)?,
            Command::ApplyTable {
                schema,
                updates,
                refresh,
                options,
            } => self.apply_table(schema, updates, refresh, options)?,
            Command::Execute {
                sql,
                parameters,
                options,
            } => {
                self.clear_result()?;
                let forwarded = crate::worksheet_sql::without_terminator(&sql, self.dialect);
                let result = self.session.execute(&forwarded, &parameters, options)?;
                self.remember(&result);
                EventKind::Executed(result)
            }
            Command::Fetch {
                result_id,
                page_rows,
            } => {
                let page = self.session.fetch(result_id, page_rows)?;
                if !page.has_more {
                    self.result = None;
                }
                EventKind::Fetched(page)
            }
            Command::CloseResult { result_id } => {
                self.session.close_result(result_id)?;
                if self.result == Some(result_id) {
                    self.result = None;
                }
                EventKind::ResultClosed
            }
            Command::Metadata { request, options } => {
                self.clear_result()?;
                let result = self.session.metadata(request, options)?;
                self.remember(&result);
                EventKind::Metadata(result)
            }
            Command::SetAutoCommit(enabled) => {
                self.clear_result()?;
                self.session.set_auto_commit(enabled)?;
                EventKind::AutoCommitChanged
            }
            Command::Commit => {
                self.clear_result()?;
                self.session.commit()?;
                EventKind::Committed
            }
            Command::Rollback => {
                self.clear_result()?;
                self.session.rollback()?;
                EventKind::RolledBack
            }
            Command::Close { policy } => {
                self.session.close(policy)?;
                self.result = None;
                EventKind::Closed
            }
        })
    }
    fn state(&self) -> SessionState {
        self.session.state()
    }
    fn capabilities(&self) -> Capabilities {
        self.session.capabilities().clone()
    }
    fn worksheet_capabilities(&self) -> WorksheetCapabilities {
        self.worksheet.clone()
    }
    fn control(&self) -> Arc<dyn SessionControl> {
        Arc::new(JdbcControl(self.session.cancellation_handle()))
    }
}
struct Job {
    id: JobId,
    command: Command,
}
/// One dedicated execution thread per tab. All submission/poll/control entrypoints are nonblocking.
pub struct ConnectionWorker {
    epoch: u64,
    commands: SyncSender<Job>,
    events: Receiver<WorkerEvent>,
    event_sender: SyncSender<WorkerEvent>,
    busy: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    control_pending: Arc<AtomicBool>,
    state: Arc<Mutex<SessionState>>,
    control: Arc<Mutex<Option<Arc<dyn SessionControl>>>>,
    next_job: AtomicU64,
    shutdown_grace: Duration,
}
impl ConnectionWorker {
    pub fn connect(runtime: RuntimeConfig, profile: Profile, credentials: Credentials) -> Self {
        let grace = runtime.shutdown_timeout;
        Self::spawn(
            move || {
                let (driver, options) = profile.connection_options(credentials.expose())?;
                let mut session = Session::connect_with_mode(
                    runtime,
                    driver,
                    options,
                    TransactionMode::ManualWhenSupported,
                )?;
                let worksheet = session.worksheet_capabilities()?;
                Ok(Box::new(JdbcBackend {
                    dialect: profile.dialect(),
                    worksheet,
                    session,
                    result: None,
                }) as Box<dyn SessionBackend>)
            },
            grace,
        )
    }
    pub fn with_backend(backend: Box<dyn SessionBackend>) -> Self {
        Self::spawn(move || Ok(backend), Duration::from_secs(3))
    }
    fn spawn(
        factory: impl FnOnce() -> CoreResult<Box<dyn SessionBackend>> + Send + 'static,
        grace: Duration,
    ) -> Self {
        let epoch = EPOCH.fetch_add(1, Ordering::Relaxed);
        let (commands, receive) = mpsc::sync_channel::<Job>(1);
        let (sender, events) = mpsc::sync_channel(8);
        let busy = Arc::new(AtomicBool::new(true));
        let closed = Arc::new(AtomicBool::new(false));
        let closing = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(SessionState::default()));
        let control: Arc<Mutex<Option<Arc<dyn SessionControl>>>> = Arc::new(Mutex::new(None));
        let (busy_bg, closed_bg, closing_bg, state_bg, control_bg, events_bg) = (
            busy.clone(),
            closed.clone(),
            closing.clone(),
            state.clone(),
            control.clone(),
            sender.clone(),
        );
        thread::spawn(move || {
            let mut backend = match factory() {
                Ok(backend) => backend,
                Err(error) => {
                    let failed = SessionState {
                        connection: ConnectionState::Broken,
                        transaction: TransactionState::Unknown,
                    };
                    if let Ok(mut state) = state_bg.lock() {
                        *state = failed;
                    }
                    closed_bg.store(true, Ordering::Release);
                    busy_bg.store(false, Ordering::Release);
                    let _ = events_bg.send(WorkerEvent {
                        epoch,
                        job_id: 0,
                        state: failed,
                        kind: EventKind::Failed(error),
                    });
                    return;
                }
            };
            if let Ok(mut control) = control_bg.lock() {
                *control = Some(backend.control());
            }
            if closing_bg.load(Ordering::Acquire) {
                let _ = backend.perform(Command::Close {
                    policy: ClosePolicy::RollbackPending,
                });
                closed_bg.store(true, Ordering::Release);
                busy_bg.store(false, Ordering::Release);
                return;
            }
            if let Ok(mut state) = state_bg.lock() {
                *state = backend.state();
            }
            busy_bg.store(false, Ordering::Release);
            if events_bg
                .send(WorkerEvent {
                    epoch,
                    job_id: 0,
                    state: backend.state(),
                    kind: EventKind::Connected {
                        capabilities: backend.capabilities(),
                        worksheet: backend.worksheet_capabilities(),
                    },
                })
                .is_err()
            {
                let _ = backend.perform(Command::Close {
                    policy: ClosePolicy::RollbackPending,
                });
                closed_bg.store(true, Ordering::Release);
                return;
            }
            while let Ok(job) = receive.recv() {
                let outcome = backend.perform(job.command);
                let snapshot = backend.state();
                let terminal = matches!(
                    snapshot.connection,
                    ConnectionState::Closed | ConnectionState::Broken
                );
                if let Ok(mut state) = state_bg.lock() {
                    *state = snapshot;
                }
                if terminal {
                    closed_bg.store(true, Ordering::Release);
                }
                busy_bg.store(false, Ordering::Release);
                let kind = outcome.unwrap_or_else(EventKind::Failed);
                if events_bg
                    .send(WorkerEvent {
                        epoch,
                        job_id: job.id,
                        state: snapshot,
                        kind,
                    })
                    .is_err()
                    || terminal
                {
                    break;
                }
            }
            if !closed_bg.load(Ordering::Acquire) {
                let _ = backend.perform(Command::Close {
                    policy: ClosePolicy::RollbackPending,
                });
            }
            closed_bg.store(true, Ordering::Release);
            busy_bg.store(false, Ordering::Release);
        });

        Self {
            epoch,
            commands,
            events,
            event_sender: sender,
            busy,
            closed,
            closing,
            control_pending: Arc::new(AtomicBool::new(false)),
            state,
            control,
            next_job: AtomicU64::new(1),
            shutdown_grace: grace,
        }
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
    pub fn state(&self) -> SessionState {
        self.state.lock().map(|state| *state).unwrap_or_default()
    }
    pub fn poll(&self) -> Option<WorkerEvent> {
        self.events.try_recv().ok()
    }
    pub fn submit(&self, command: Command) -> CoreResult<JobId> {
        if self.is_closed() || self.closing.load(Ordering::Acquire) {
            return Err(CoreError::Closed);
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(CoreError::Busy);
        }
        let id = self.next_job.fetch_add(1, Ordering::Relaxed);
        match self.commands.try_send(Job { id, command }) {
            Ok(()) => Ok(id),
            Err(error) => {
                self.busy.store(false, Ordering::Release);
                Err(match error {
                    TrySendError::Full(_) => CoreError::Busy,
                    TrySendError::Disconnected(_) => CoreError::Closed,
                })
            }
        }
    }
    pub fn cancel(&self) -> CoreResult<()> {
        self.control_action(false)
    }
    pub fn force_close(&self) -> CoreResult<()> {
        self.control_action(true)
    }
    fn control_action(&self, force: bool) -> CoreResult<()> {
        if self.is_closed() {
            return Err(CoreError::Closed);
        }
        if self
            .control_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(CoreError::Busy);
        }
        let control = self.control.lock().ok().and_then(|control| control.clone());
        let Some(control) = control else {
            self.control_pending.store(false, Ordering::Release);
            return Err(CoreError::Busy);
        };
        let (sender, state, pending, closed) = (
            self.event_sender.clone(),
            self.state.clone(),
            self.control_pending.clone(),
            self.closed.clone(),
        );
        let epoch = self.epoch;
        thread::spawn(move || {
            let result = if force {
                control.force_close().map(|_| EventKind::Closed)
            } else {
                control.cancel().map(EventKind::CancelAcknowledged)
            };
            let mut snapshot = state.lock().map(|s| *s).unwrap_or_default();
            if force {
                snapshot = SessionState {
                    connection: ConnectionState::Broken,
                    transaction: TransactionState::Unknown,
                };
                closed.store(true, Ordering::Release);
                if let Ok(mut state) = state.lock() {
                    *state = snapshot;
                }
            }
            let _ = sender.send(WorkerEvent {
                epoch,
                job_id: 0,
                state: snapshot,
                kind: result.unwrap_or_else(|error| EventKind::Failed(CoreError::Jdbc(error))),
            });
            pending.store(false, Ordering::Release);
        });
        Ok(())
    }
}
impl Drop for ConnectionWorker {
    fn drop(&mut self) {
        if self.is_closed() {
            return;
        }
        self.closing.store(true, Ordering::Release);
        let _ = self.commands.try_send(Job {
            id: 0,
            command: Command::Close {
                policy: ClosePolicy::RollbackPending,
            },
        });
        let (closed, control, grace) = (
            self.closed.clone(),
            self.control.clone(),
            self.shutdown_grace,
        );
        thread::spawn(move || {
            thread::sleep(grace);
            if !closed.load(Ordering::Acquire)
                && let Some(control) = control.lock().ok().and_then(|value| value.clone())
            {
                let _ = control.force_close();
            }
        });
    }
}
