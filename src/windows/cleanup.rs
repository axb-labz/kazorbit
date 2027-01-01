//! Cleanup deletes folders, and its checks that nothing changed underneath it
//! are only written for Linux and macOS. Rather than delete with weaker checks,
//! Windows says so.

#[path = "../cleanup/types.rs"]
mod types;
pub use types::*;

use crate::{invalid, CatalogError};
use std::path::Path;

fn unavailable() -> CatalogError {
    invalid("Disk cleanup is not available on Windows yet")
}

pub fn preview_cleanup(_path: &Path) -> Result<CleanupPlan, CatalogError> {
    Err(unavailable())
}

pub fn preview_cleanup_passive(_path: &Path) -> Result<CleanupPlan, CatalogError> {
    Err(unavailable())
}

pub(crate) fn reclaimable(_path: &Path) -> Option<(u64, Vec<String>)> {
    None
}

pub fn execute_cleanup_plan(
    _plan: &CleanupPlan,
    _confirmed: bool,
    _active_service: bool,
) -> Result<CleanupReceipt, CatalogError> {
    Err(unavailable())
}

pub fn list_quarantine(_root: &Path) -> Result<Vec<QuarantineEntry>, CatalogError> {
    Ok(Vec::new())
}

pub fn restore_quarantined(_root: &Path, _id: &str) -> Result<(), CatalogError> {
    Err(unavailable())
}

pub fn purge_quarantine(_root: &Path) -> Result<u64, CatalogError> {
    Err(unavailable())
}
