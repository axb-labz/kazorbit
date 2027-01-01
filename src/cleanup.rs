//! Find regenerable build output and dependencies, and move it out of the way.
//!
//! A directory is eligible only when its name is recognised, the manifest that
//! would regenerate it sits beside it, and Git confirms nothing inside is
//! tracked. Eligible directories are moved into `.kazorbit-trash`, from which
//! they can be restored or permanently purged.

mod types;
pub use types::*;
#[cfg(any(target_os = "macos", test))]
mod held;

use crate::git::Repository;
use crate::{
    canonical_directory, hex_bytes, invalid, invalid_path, is_regular_file, now_seconds, platform,
    CatalogError,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const PLAN_TTL_SECONDS: i64 = 10 * 60;
/// A guard against runaway trees; size in bytes is deliberately unlimited.
const MAX_ENTRIES: usize = 3_000_000;
const MAX_DEPTH: usize = 3;
const TRASH: &str = ".kazorbit-trash";
const TRASH_MANIFEST: &str = "manifest.json";
const MANIFEST_LIMIT: u64 = 16 * 1024 * 1024;

#[cfg(target_os = "macos")]
use held as inside;

mod execute;
mod handles;
mod inspect;
mod plan;
mod quarantine;
mod rules;
pub use execute::execute_cleanup_plan;
use execute::*;
use handles::*;
use inspect::*;
pub(crate) use plan::reclaimable;
use plan::*;
pub use plan::{preview_cleanup, preview_cleanup_passive};
// Only the Linux helpers reach back into this one.
use quarantine::*;
pub use quarantine::{list_quarantine, purge_quarantine, restore_quarantined};
use rules::*;

#[cfg(test)]
mod tests;
