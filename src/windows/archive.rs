//! Backups rely on operations on open folder handles that are only written for
//! Linux and macOS. Rather than copy with weaker guarantees, Windows says so.

#[path = "../archive/types.rs"]
mod types;
pub use types::*;

use std::path::Path;

fn unavailable() -> std::io::Error {
    types::io_err(
        std::io::ErrorKind::Unsupported,
        "Backups are not available on Windows yet",
    )
}

pub fn create_archive(
    _source: &Path,
    _dest: &Path,
    _project_id: &str,
    _lifecycle: &str,
) -> std::io::Result<ArchiveReceipt> {
    Err(unavailable())
}

pub fn create_archive_with_cancel(
    _source: &Path,
    _dest: &Path,
    _project_id: &str,
    _lifecycle: &str,
    _cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveReceipt> {
    Err(unavailable())
}

pub fn verify_archive(_archive: &Path) -> std::io::Result<ArchiveManifest> {
    Err(unavailable())
}

pub fn verify_archive_with_cancel(
    _archive: &Path,
    _cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveManifest> {
    Err(unavailable())
}

pub fn discard_interrupted_archive(_parent: &Path, _name: &str) -> std::io::Result<()> {
    Err(unavailable())
}

pub fn restore_archive(_archive: &Path, _dest: &Path) -> std::io::Result<ArchiveReceipt> {
    Err(unavailable())
}

pub fn restore_archive_with_cancel(
    _archive: &Path,
    _dest: &Path,
    _cancel: &ArchiveCancellation,
) -> std::io::Result<ArchiveReceipt> {
    Err(unavailable())
}

pub fn discover_interrupted_archives(_parent: &Path) -> std::io::Result<Vec<String>> {
    Err(unavailable())
}
