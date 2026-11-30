//! Errors surfaced by the core. Frontends stringify them; nothing here is
//! allowed to panic on user input.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("pty backend error: {0}")]
    Pty(#[from] anyhow::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("no pty session named `{0}`")]
    NoSuchSession(String),

    #[error("a pty session named `{0}` already exists")]
    SessionExists(String),

    #[error("cannot spawn shell `{shell}`: {source}")]
    ShellSpawn {
        shell: String,
        #[source]
        source: anyhow::Error,
    },

    #[error("settings file is corrupt: {0}")]
    Settings(String),

    #[error("system info backend error: {0}")]
    SysInfo(String),

    #[error("malformed payload from frontend: {0}")]
    BadPayload(String),
}
