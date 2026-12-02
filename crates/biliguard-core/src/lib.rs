//! In-process BiliGuard service and local SQLite compatibility layer.

mod bili;
mod catalog;
mod detection_store;
mod detector;
mod lists;
mod models;
mod relations;
mod scan;
mod service;
mod session;
mod storage;

use service::Core;
pub use service::{Service, StartOptions};

/// Exercises the bundled SQLite C library without touching application data.
pub fn verify_bundled_sqlite() -> rusqlite::Result<String> {
    let connection = rusqlite::Connection::open_in_memory()?;
    connection.query_row("SELECT sqlite_version()", [], |row| row.get(0))
}
