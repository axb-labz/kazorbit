//! Descriptor-relative project archive primitives, for Linux and macOS.
//!
//! Every path component below a resolved parent is opened with `O_NOFOLLOW`,
//! files are copied through already-open descriptors, and promotion uses
//! `renameat2(RENAME_NOREPLACE)`. The source tree and the archive being restored
//! are only ever read. Symlinks are recorded in the manifest, never followed,
//! and recreated after every file and directory of a restore is in place.
//! This deliberately does not provide a best-effort fallback on other systems:
//! weakening the hostile-concurrency contract would be a data-loss bug.

mod types;
use crate::platform;
pub use types::*;
use types::{invalid, io_err};

use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString, OsStr},
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
use std::cell::RefCell;

mod handles;
mod manifest;
mod operations;
mod paths;
mod stage;
mod tree;
use handles::*;
use manifest::*;
pub use operations::{
    create_archive, create_archive_with_cancel, restore_archive, restore_archive_with_cancel,
    verify_archive, verify_archive_with_cancel,
};
use paths::*;
use stage::*;
pub use stage::{discard_interrupted_archive, discover_interrupted_archives};
use tree::*;

const MANIFEST: &str = "kazorbit-archive.json";
const FORMAT: &str = "kazorbit-project-archive";
/// Files, folders and symlinks with their permission bits and modification
/// times. Change this when the manifest changes.
const VERSION: u32 = 2;
const MAX_PATH_BYTES: usize = 16 * 1024;
/// Each level takes a little of the stack and an open folder while it is read.
const MAX_DEPTH: usize = 256;
const MAX_LINK_BYTES: usize = 4096;
const STAGE_PREFIX: &str = ".kazorbit-partial-";
static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);

/// Resource bounds, all checked before anything is written. They exist to bound
/// memory use on a hostile or runaway tree, and sit well above what a project
/// with `node_modules` and `target` needs.
#[derive(Clone, Copy)]
struct Limits {
    /// Files, directories and symlinks together.
    entries: usize,
    bytes: u64,
    manifest: u64,
    /// Leave `.kazorbit-trash` out. Set for a backup only: checking one reads
    /// everything it holds.
    skip_quarantine: bool,
}
const LIMITS: Limits = Limits {
    entries: 1_000_000,
    bytes: 1024 * 1024 * 1024 * 1024,
    manifest: 512 * 1024 * 1024,
    skip_quarantine: false,
};
const QUARANTINE: &[u8] = b".kazorbit-trash";

#[cfg(test)]
type ArchiveTestHook = Box<dyn FnMut(&'static str)>;

#[cfg(test)]
thread_local! {
    static ARCHIVE_TEST_HOOK: RefCell<Option<ArchiveTestHook>> = RefCell::new(None);
}

#[cfg(test)]
fn test_hook(point: &'static str) {
    ARCHIVE_TEST_HOOK.with(|hook| {
        if let Some(callback) = hook.borrow_mut().as_mut() {
            callback(point);
        }
    });
}

#[cfg(not(test))]
#[inline]
fn test_hook(_point: &'static str) {}

#[cfg(test)]
mod tests;
