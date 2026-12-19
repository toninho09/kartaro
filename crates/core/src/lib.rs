//! kartaro-core: the data model, the SQLite store and the business rules.
//! The GUI, the MCP server and the CLI use only this crate to read and write.

pub mod config;
pub mod connect;
pub mod db;
pub mod filter;
pub mod model;
pub mod repo;
mod service;

pub use model::*;
pub use service::{LEASE_SECS, Service};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Invalid(String),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}
