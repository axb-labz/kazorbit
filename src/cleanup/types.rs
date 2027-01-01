//! What a cleanup plan and its quarantine are made of, on every system.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CleanupItem {
    pub path: String,
    pub relative_path: String,
    pub category: String,
    pub reason: String,
    pub estimated_bytes: u64,
    pub metadata_fingerprint: String,
    pub regeneration_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CleanupPlan {
    pub project_root: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub fingerprint: String,
    pub items: Vec<CleanupItem>,
    pub protected: Vec<CleanupItem>,
    pub uncertain: Vec<CleanupItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CleanupItemReceipt {
    pub path: String,
    pub status: String,
    pub reclaimed_bytes: u64,
    pub quarantined_bytes: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CleanupReceipt {
    pub state: String,
    pub plan_fingerprint: String,
    pub reclaimed_bytes: u64,
    pub quarantined_bytes: u64,
    pub items: Vec<CleanupItemReceipt>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuarantineEntry {
    pub id: String,
    pub relative_path: String,
    pub bytes: u64,
    pub created_at: i64,
    /// Only deleting the rest is possible.
    pub partial: bool,
}
