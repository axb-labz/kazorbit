//! Commands the user starts from the toolkit: installing, auditing, syncing and
//! creating. Unlike everything else in Kazorbit these do run project tooling and
//! use the network, so each one is a fixed command built here, shown to the user
//! before it starts, and never assembled by the window.

use crate::detect;
use crate::env;
use crate::git::Repository;
use crate::overlaps;
use crate::plural;
use crate::redact::redact_line;
use crate::scripts::package_manager;
use crate::{
    canonical_directory, invalid, is_regular_file, now_seconds, platform, safe_manifest_text,
    CatalogError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

mod generators;
mod plan;
mod reports;
mod run;
mod types;
pub(crate) use generators::new_project_target;
use generators::*;
pub use generators::{generators, Generator};
pub use plan::plan_task;
use plan::*;
use reports::*;
pub use types::{Package, Step, Task, TaskKind, TaskState};

const TIMEOUT: Duration = Duration::from_secs(15 * 60);
const KEPT_LINES: usize = 300;
/// How much of one line is shown.
const KEPT_LINE: usize = 4096;
/// How many finished tasks keep their full output.
const KEPT_TASKS: usize = 60;
/// What an older one keeps: enough to say why it failed.
const KEPT_TAIL: usize = 5;
const MAX_REPORT: usize = 8 * 1024 * 1024;
const DRAIN: Duration = Duration::from_secs(2);

struct Entry {
    task: Task,
    cancel: Arc<AtomicBool>,
}

/// Every task of this session, the newest last.
#[derive(Clone, Default)]
pub struct TaskManager {
    entries: Arc<Mutex<(u64, Vec<Entry>)>>,
    /// Folders something else is changing, such as a cleanup.
    held: Arc<Mutex<Vec<PathBuf>>>,
}

/// Keeps tasks out of a folder until dropped.
pub struct Hold {
    held: Arc<Mutex<Vec<PathBuf>>>,
    root: PathBuf,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(index) = held.iter().position(|root| root == &self.root) {
            held.remove(index);
        }
    }
}

/// Keep memory bounded without forgetting a result: only a task that a newer
/// one of the same kind replaces is dropped, and older output is shortened. A
/// project whose audit was forgotten would look as if it had nothing to report.
fn trim(entries: &mut Vec<Entry>) {
    let mut index = 0;
    while entries.len() > KEPT_TASKS && index < entries.len() {
        let task = &entries[index].task;
        let replaced = task.state != TaskState::Running
            && (task.project_id.is_none()
                || entries[index + 1..].iter().any(|later| {
                    later.task.project_id == task.project_id && later.task.kind == task.kind
                }));
        if replaced {
            entries.remove(index);
        } else {
            index += 1;
        }
    }
    let older = entries.len().saturating_sub(KEPT_TASKS);
    for entry in &mut entries[..older] {
        if entry.task.state != TaskState::Running {
            let extra = entry.task.lines.len().saturating_sub(KEPT_TAIL);
            entry.task.lines.drain(..extra);
        }
    }
}

impl TaskManager {
    fn lock(&self) -> MutexGuard<'_, (u64, Vec<Entry>)> {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn list(&self) -> Vec<Task> {
        self.lock().1.iter().map(|e| e.task.clone()).collect()
    }

    /// Whether something is working in this folder, so it must not be cleaned.
    pub fn busy(&self, root: &Path) -> bool {
        self.lock()
            .1
            .iter()
            .any(|e| e.task.state == TaskState::Running && overlaps(Path::new(&e.task.root), root))
    }

    /// Claim a folder for something that moves its files. Refused while a task
    /// works there, and tasks are refused until the claim is dropped.
    pub fn hold(&self, root: &Path) -> Result<Hold, CatalogError> {
        let root = canonical_directory(root)?;
        // Taken before looking, as `spawn` does, so neither can slip past.
        let entries = self.lock();
        if entries
            .1
            .iter()
            .any(|e| e.task.state == TaskState::Running && overlaps(Path::new(&e.task.root), &root))
        {
            return Err(invalid(
                "something is running for this project; wait for it or stop it",
            ));
        }
        self.held
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(root.clone());
        Ok(Hold {
            held: Arc::clone(&self.held),
            root,
        })
    }

    pub fn cancel(&self, id: u64) -> bool {
        match self.lock().1.iter().find(|e| e.task.id == id) {
            Some(entry) => {
                entry.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// Stop everything and wait a moment for it, as the app closes.
    pub fn shutdown(&self) {
        for entry in &self.lock().1 {
            entry.cancel.store(true, Ordering::SeqCst);
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline
            && self
                .lock()
                .1
                .iter()
                .any(|e| e.task.state == TaskState::Running)
        {
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn start(
        &self,
        project_id: &str,
        project_name: &str,
        root: &Path,
        kind: TaskKind,
    ) -> Result<Task, CatalogError> {
        let root = canonical_directory(root)?;
        let (steps, skipped) = plan(&root, kind);
        if steps.is_empty() {
            let why = if skipped.is_empty() {
                String::new()
            } else {
                format!(": {}", skipped.join(", "))
            };
            return Err(invalid(format!(
                "nothing in {project_name} to {} with a supported tool{why}",
                match kind {
                    TaskKind::Install => "install",
                    TaskKind::Audit => "audit",
                    TaskKind::Tidy => "tidy",
                    _ => "check",
                }
            )));
        }
        self.spawn(
            kind,
            Some(project_id.to_string()),
            format!("{} · {project_name}", kind.verb()),
            root,
            steps,
            skipped,
        )
    }

    /// Run an official generator inside `parent`. The folder must not exist yet.
    pub fn create(&self, generator: &str, parent: &Path, name: &str) -> Result<Task, CatalogError> {
        let chosen = GENERATORS
            .iter()
            .find(|g| g.id == generator)
            .ok_or_else(|| invalid("unknown generator"))?;
        let name = if chosen.underscores {
            name.replace('-', "_")
        } else {
            name.to_string()
        };
        let target = new_project_target(parent, &name)?;
        let parent = canonical_directory(parent)?;
        let args: Vec<String> = chosen
            .args
            .iter()
            .map(|arg| arg.replace("{name}", &name))
            .collect();
        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut first = step(&parent, &parent, chosen.program, &borrowed);
        first.folder.clear();
        self.spawn(
            TaskKind::Create,
            None,
            format!("New {} project · {name}", chosen.title),
            target,
            vec![first],
            Vec::new(),
        )
    }

    fn spawn(
        &self,
        kind: TaskKind,
        project_id: Option<String>,
        title: String,
        root: PathBuf,
        steps: Vec<Step>,
        skipped: Vec<String>,
    ) -> Result<Task, CatalogError> {
        for step in &steps {
            if env::find_on_path(&step.program).is_none() {
                return Err(invalid(format!("{} is not installed", step.program)));
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let task = {
            let mut entries = self.lock();
            if entries.1.iter().any(|e| {
                e.task.state == TaskState::Running && overlaps(Path::new(&e.task.root), &root)
            }) {
                return Err(invalid("something is already running for this project"));
            }
            let held = self
                .held
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if held.iter().any(|held| overlaps(held, &root)) {
                return Err(invalid("cleanup is running for this project"));
            }
            drop(held);
            entries.0 += 1;
            let task = Task {
                id: entries.0,
                kind,
                project_id,
                title,
                state: TaskState::Running,
                step: 0,
                steps: steps.len(),
                command: steps[0].command.clone(),
                summary: String::new(),
                packages: Vec::new(),
                skipped,
                lines: VecDeque::new(),
                root: root.display().to_string(),
                started_at: now_seconds(),
                finished_at: None,
            };
            entries.1.push(Entry {
                task: task.clone(),
                cancel: Arc::clone(&cancel),
            });
            trim(&mut entries.1);
            task
        };
        let manager = self.clone();
        let id = task.id;
        std::thread::spawn(move || manager.work(id, kind, steps, &cancel));
        Ok(task)
    }

    fn change(&self, id: u64, change: impl FnOnce(&mut Task)) {
        if let Some(entry) = self.lock().1.iter_mut().find(|e| e.task.id == id) {
            change(&mut entry.task);
        }
    }

    fn line(&self, id: u64, line: &str) {
        let line: String = redact_line(line).chars().take(KEPT_LINE).collect();
        self.change(id, |task| {
            if task.lines.len() >= KEPT_LINES {
                task.lines.pop_front();
            }
            task.lines.push_back(line);
        });
    }
}

#[cfg(test)]
mod tests;
