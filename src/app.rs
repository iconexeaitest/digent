//! Shared application state.

use crate::config::Config;
use crate::db::Db;
use std::path::PathBuf;
use std::sync::Arc;

pub struct App {
    pub cfg: Config,
    pub data_dir: PathBuf,
    pub db: Db,
    /// Reads portals; refuses private addresses.
    pub http: crate::fetch::PortalClient,
    /// Calls the owner's own Power Automate and Apps Script addresses.
    pub hooks: reqwest::Client,
    pub throttle: crate::auth::Throttle,
    /// Only one fetch-and-compile run at a time.
    pub run_lock: tokio::sync::Mutex<()>,
    pub tz: chrono_tz::Tz,
}

pub type AppRef = Arc<App>;

impl App {
    pub fn today(&self) -> chrono::NaiveDate {
        chrono::Utc::now().with_timezone(&self.tz).date_naive()
    }
}

/// Error type that carries an HTTP-style status for the web layer.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    TooMany(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Internal(e.into())
    }
}
