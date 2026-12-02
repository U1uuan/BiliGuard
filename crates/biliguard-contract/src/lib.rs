//! In-process interface between BiliGuard's native UI and backend.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

mod api;
mod dto;
mod events;

pub use api::{BackendApi, Handle};
pub use async_trait::async_trait;
pub use dto::*;
pub use events::*;

pub type Result<T> = std::result::Result<T, ServiceError>;
pub type Mid = i64;
pub type Aid = i64; // 支持沿用旧动态映射的有符号值
pub type Rpid = i64;
pub type TaskId = i64;
pub type RunId = i64;
pub type RuleVersion = i64;
pub type UnixSeconds = i64;
pub type Count = u64;
pub type Snapshot<T> = tokio::sync::watch::Receiver<Arc<T>>;
pub type Events = tokio::sync::broadcast::Receiver<EventEnvelope>;
pub type Cancel = tokio_util::sync::CancellationToken;

/// Assigns a correlation ID before submitting a batch so the first progress event can be matched.
pub fn next_batch_id() -> BatchId {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}
