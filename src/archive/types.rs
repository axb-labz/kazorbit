//! What a backup is made of, on every system.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

/// Permission bits (`0o777` only; set-id bits are never restored) and mtime.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveMetadata {
    pub mode: u32,
    pub mtime: i64,
    pub mtime_nsec: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub metadata: ArchiveMetadata,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveDirectory {
    pub path: String,
    pub metadata: ArchiveMetadata,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveSymlink {
    pub path: String,
    pub target: String,
    pub mtime: i64,
    pub mtime_nsec: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveManifest {
    pub format: String,
    pub version: u32,
    pub project_id: String,
    pub lifecycle: String,
    /// Metadata of the project folder itself.
    pub root: ArchiveMetadata,
    pub files: Vec<ArchiveFile>,
    #[serde(default)]
    pub directories: Vec<ArchiveDirectory>,
    #[serde(default)]
    pub symlinks: Vec<ArchiveSymlink>,
    pub total_bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveReceipt {
    pub destination: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub verified: bool,
}

/// How far an operation has got, in bytes read. `total` is 0 until it is known.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct ArchiveProgress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Default)]
struct Shared {
    cancelled: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

/// Cooperative cancellation, and progress the other way. Cancellation never
/// deletes or overwrites the requested destination; an owned partial stage is
/// left recoverable.
#[derive(Clone, Debug, Default)]
pub struct ArchiveCancellation(Arc<Shared>);
impl ArchiveCancellation {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
    }
    pub fn progress(&self) -> ArchiveProgress {
        ArchiveProgress {
            done: self.0.done.load(Ordering::Relaxed),
            total: self.0.total.load(Ordering::Relaxed),
        }
    }
    /// `bytes` are still to be read.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn expect(&self, bytes: u64) {
        let total = self.0.done.load(Ordering::Relaxed).saturating_add(bytes);
        self.0.total.store(total, Ordering::Relaxed);
    }
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn advance(&self, bytes: u64) {
        self.0.done.fetch_add(bytes, Ordering::Relaxed);
    }
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn check(&self) -> std::io::Result<()> {
        if self.0.cancelled.load(Ordering::Acquire) {
            Err(io_err(
                std::io::ErrorKind::Interrupted,
                "archive operation cancelled",
            ))
        } else {
            Ok(())
        }
    }
}

/// Tracks active archive operations by opaque caller-provided handles.
#[derive(Clone, Default)]
pub struct ArchiveOperationRegistry(Arc<Mutex<BTreeMap<String, ArchiveCancellation>>>);

impl ArchiveOperationRegistry {
    pub fn register(&self, operation_id: &str) -> std::io::Result<ArchiveCancellation> {
        if operation_id.is_empty() {
            return Err(invalid("archive operation handle is required"));
        }
        let mut operations = self.0.lock().map_err(|_| {
            io_err(
                std::io::ErrorKind::Other,
                "archive operation registry unavailable",
            )
        })?;
        if operations.contains_key(operation_id) {
            return Err(io_err(
                std::io::ErrorKind::AlreadyExists,
                "duplicate archive operation handle",
            ));
        }
        let cancel = ArchiveCancellation::new();
        operations.insert(operation_id.to_owned(), cancel.clone());
        Ok(cancel)
    }

    pub fn cancel(&self, operation_id: &str) -> std::io::Result<bool> {
        let operations = self.0.lock().map_err(|_| {
            io_err(
                std::io::ErrorKind::Other,
                "archive operation registry unavailable",
            )
        })?;
        if let Some(cancel) = operations.get(operation_id) {
            cancel.cancel();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// `None` once the operation has ended.
    pub fn progress(&self, operation_id: &str) -> Option<ArchiveProgress> {
        let operations = self.0.lock().ok()?;
        operations
            .get(operation_id)
            .map(ArchiveCancellation::progress)
    }

    pub fn busy(&self) -> bool {
        self.0.lock().is_ok_and(|operations| !operations.is_empty())
    }

    /// As the app closes: cancel, then give each operation time to finish.
    pub fn cancel_all(&self) {
        if let Ok(operations) = self.0.lock() {
            operations.values().for_each(ArchiveCancellation::cancel);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.0.lock().is_ok_and(|operations| !operations.is_empty())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    pub fn unregister(&self, operation_id: &str) {
        if let Ok(mut operations) = self.0.lock() {
            operations.remove(operation_id);
        }
    }
}

pub(super) fn io_err(kind: std::io::ErrorKind, text: &str) -> std::io::Error {
    std::io::Error::new(kind, text)
}
pub(super) fn invalid(text: &str) -> std::io::Error {
    io_err(std::io::ErrorKind::InvalidInput, text)
}
