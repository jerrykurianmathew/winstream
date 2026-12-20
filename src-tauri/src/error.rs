use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error, Clone, Serialize)]
#[serde(tag = "code", content = "details")]
pub enum AppError {
    #[error("mpv executable not found")]
    MpvNotFound {
        #[serde(rename = "installCommand")]
        install_command: String,
        #[serde(rename = "searchedPath")]
        searched_path: Option<String>,
    },

    #[error("Invalid stream URL: {reason}")]
    InvalidStreamUrl { reason: String },

    #[error("Failed to launch mpv: {message}")]
    MpvSpawnFailed { message: String },

    #[error("Failed to fetch repository {url}: {message}")]
    RepoFetchFailed { url: String, message: String },

    #[error("Repository validation failed: {message}")]
    RepoValidationFailed { message: String },

    #[error("Repository '{repo_id}' is already installed")]
    RepoConflict {
        #[serde(rename = "repoId")]
        repo_id: String,
    },

    #[error("Storage error: {message}")]
    StorageError { message: String },

    #[error("Tracker authentication failed ({provider}): {message}")]
    TrackerAuthFailed { provider: String, message: String },

    #[error("Tracker network error ({provider}): {message}")]
    TrackerNetworkError {
        provider: String,
        message: String,
        queued: bool,
    },
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        Self::StorageError {
            message: err.to_string(),
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::RepoValidationFailed {
            message: format!("JSON error: {err}"),
        }
    }
}
