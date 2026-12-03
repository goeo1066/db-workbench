//! UI-independent application services. JDBC calls execute on dedicated session threads.
pub use jdbc_for_rust as jdbc;
mod auth;
pub use auth::*;
mod drivers;
pub use drivers::*;
mod endpoint;
pub use endpoint::*;
mod profile;
mod results;
mod runtime;
mod secrets;
mod store;
mod worker;
mod worksheet_sql;
pub use profile::*;
pub use results::*;
pub use runtime::*;
pub use secrets::*;
pub use store::*;
pub use worker::*;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{0}")]
    Validation(String),
    #[error("Local storage operation failed: {0}")]
    Storage(String),
    #[error("Secure storage unavailable; use a session-only credential")]
    SecretStore,
    #[error("A command is already running in this session")]
    Busy,
    #[error("Session is closed")]
    Closed,
    #[error("{0}")]
    Jdbc(#[from] jdbc::Error),
}
pub type CoreResult<T> = Result<T, CoreError>;

mod table_data;
pub use table_data::*;
