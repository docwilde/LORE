//! Keel: a Stop-hook gate that checks a coding agent's work against objectives,
//! KPIs and specs a human approved before the work started.
//!
//! The library holds all logic; `src/bin/keel.rs` only parses arguments and
//! reads the environment. Nothing in the library reads environment variables,
//! so tests inject the clock, the command runner, the caller classification
//! and the state directory.
pub mod approve;
pub mod checks;
pub mod contract;
pub mod gate;
pub mod hooks;
pub mod plan;
pub mod report;
pub mod review;
pub mod scope;
pub mod state;
pub mod status;
pub mod testing;
pub mod ticket;
pub mod util;

use std::fmt;

/// Keel's own failure. The gate turns any `Error` into an allow.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error(format!("database: {e}"))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(format!("io: {e}"))
    }
}

impl From<String> for Error {
    fn from(e: String) -> Self {
        Error(e)
    }
}

impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
