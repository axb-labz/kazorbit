//! Git inspection that never executes anything a repository asks for.
//!
//! Git runs external commands named by repository configuration
//! (`core.fsmonitor`, `filter.*`, hooks, `gpg.program`, `core.sshCommand`...).
//! Every invocation here overrides those settings through the environment,
//! which takes precedence over all configuration files, never descends into
//! submodules, and never allows a network transport.

use crate::redact::redact_line;
use crate::{env, invalid, platform, CatalogError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GIT_TIMEOUT: Duration = Duration::from_secs(5);
const CONFIG_LIMIT: usize = 4 * 1024 * 1024;
/// A hooks folder that can hold nothing.
const NO_HOOKS: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LastCommit {
    pub subject: String,
    /// Committer time in unix seconds.
    pub time: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inspection {
    NotRepository,
    Unknown,
    Known,
}

#[derive(Debug, Clone)]
pub(crate) struct Summary {
    pub state: Inspection,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
    pub last_commit: Option<LastCommit>,
}

/// Settings that are always forced, whatever the repository says.
const FORCED: &[(&str, &str)] = &[
    ("core.fsmonitor", "false"),
    ("core.hooksPath", NO_HOOKS),
    ("core.untrackedCache", "false"),
    ("core.pager", "cat"),
    ("core.sshCommand", "false"),
    ("core.askPass", "false"),
    ("log.showSignature", "false"),
    ("gpg.program", "false"),
    ("gpg.ssh.program", "false"),
    ("gpg.x509.program", "false"),
    ("status.submoduleSummary", "false"),
    ("diff.ignoreSubmodules", "all"),
    ("submodule.recurse", "false"),
    ("protocol.allow", "never"),
];

pub(crate) struct Repository {
    work_tree: PathBuf,
    overrides: Vec<(String, String)>,
}

struct Output {
    success: bool,
    bytes: Vec<u8>,
    truncated: bool,
}

impl Repository {
    /// Open the repository whose `.git` sits directly in `work_tree`.
    pub(crate) fn open(work_tree: &Path) -> Option<Self> {
        let metadata = std::fs::symlink_metadata(work_tree.join(".git")).ok()?;
        if metadata.file_type().is_symlink() {
            return None;
        }
        let mut repository = Self {
            work_tree: work_tree.to_path_buf(),
            overrides: FORCED
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        };
        repository.neutralize_filters()?;
        Some(repository)
    }

    /// The closest repository containing `directory`, without walking above the
    /// user's home directory (a dotfiles repository is not a project). The
    /// outer `None` means there is none; the inner one that it cannot be read.
    pub(crate) fn containing(directory: &Path) -> Option<Option<Self>> {
        let home = platform::home_dir();
        for ancestor in directory.ancestors() {
            if ancestor != directory && home.as_deref() == Some(ancestor) {
                break;
            }
            if std::fs::symlink_metadata(ancestor.join(".git")).is_ok() {
                return Some(Self::open(ancestor));
            }
        }
        None
    }

    /// Every setting with the scope it came from: system, global, local,
    /// worktree or command.
    fn config(&self) -> Option<Vec<(String, String, String)>> {
        let output = self.run(
            &["config", "--list", "--show-scope", "--includes", "-z"],
            CONFIG_LIMIT,
        )?;
        if !output.success || output.truncated {
            return None;
        }
        let mut found = Vec::new();
        let mut fields = output.bytes.split(|byte| *byte == 0);
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            // The value may be any bytes; a key that could not be read would
            // slip past the check below, so it stops everything.
            let split = entry.iter().position(|byte| *byte == b'\n');
            let (key, value) = entry.split_at(split.unwrap_or(entry.len()));
            found.push((
                String::from_utf8_lossy(scope).into_owned(),
                std::str::from_utf8(key).ok()?.to_string(),
                String::from_utf8_lossy(value.get(1..).unwrap_or_default()).into_owned(),
            ));
        }
        Some(found)
    }

    /// The settings to run a fetch, pull or push in `from` with, or why it will
    /// not be run.
    ///
    /// These talk to the network, so they cannot use the closed set above.
    /// Instead the repository's own configuration may only hold settings known
    /// to run nothing, or ones replaced here. Anything else refuses the task: a
    /// list of what to block would miss whatever Git can be told to run next.
    pub(crate) fn network_guard(
        &self,
        from: &Path,
        push: bool,
    ) -> Result<Vec<(String, String)>, String> {
        let unreadable = || "this repository could not be read safely".to_string();
        let git_dir = self.git_dir().ok_or_else(unreadable)?;
        // Plain `git` finds the repository for itself. A folder laid out as a
        // bare one, say, would have it read settings nothing here looked at.
        let mut discovery = self.isolated(from);
        discovery.args(GIT_DIR);
        let discovered = Self::finish(discovery, 4096)
            .filter(|output| output.success)
            .and_then(|output| folder(&output.bytes))
            .ok_or_else(unreadable)?;
        if discovered != git_dir {
            return Err("git would use another repository here than the one shown".to_string());
        }
        let common = self
            .run(
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                4096,
            )
            .filter(|output| output.success)
            .and_then(|output| folder(&output.bytes))
            .ok_or_else(unreadable)?;
        for directory in [&git_dir, &common] {
            if let Some(link) = leads_outside(directory) {
                return Err(format!(
                    "{} is a link that leads out of the repository",
                    link.display()
                ));
            }
        }

        let config = self.config().ok_or_else(unreadable)?;
        let theirs = |scope: &str| matches!(scope, "local" | "worktree");
        let mine = |key: &str| {
            config
                .iter()
                .rev()
                .find(|(scope, name, _)| {
                    matches!(scope.as_str(), "global" | "system") && name == key
                })
                .map(|(_, _, value)| value.clone())
        };
        let refused = |key: &str| {
            format!(
                "this repository sets {key} in its own Git configuration, which Kazorbit \
                 does not run git with. Use a terminal, or remove the setting"
            )
        };
        for (_, key, value) in config.iter().filter(|(scope, _, _)| theirs(scope)) {
            // A submodule names its own folder here. Any other one would have a
            // pull write the project's files somewhere else.
            let elsewhere = key == "core.worktree"
                && git_dir.join(value).canonicalize().ok() != self.work_tree.canonicalize().ok();
            if elsewhere || !harmless(key, value, push) {
                return Err(refused(key));
            }
        }

        if !push {
            // Filters only the repository defines are switched off, so a pull
            // would write files in their stored form.
            for (_, key, value) in config.iter().filter(|(scope, _, _)| theirs(scope)) {
                let driver = key.strip_prefix("filter.").and_then(|driver| {
                    let smudge = driver.strip_suffix(".smudge");
                    smudge.or(driver.strip_suffix(".process"))
                });
                let Some(driver) = driver.filter(|_| !value.is_empty()) else {
                    continue;
                };
                let known = ["smudge", "process"]
                    .iter()
                    .any(|step| mine(&format!("filter.{driver}.{step}")).is_some());
                if !known {
                    return Err(refused(key));
                }
            }
        }

        let mut forced: Vec<(&str, &str)> = vec![
            ("core.fsmonitor", "false"),
            ("submodule.recurse", "false"),
            ("fetch.recurseSubmodules", "false"),
            ("merge.verifySignatures", "false"),
            ("protocol.ext.allow", "never"),
            ("gc.auto", "0"),
            ("maintenance.auto", "false"),
        ];
        if !push {
            forced.push(("core.hooksPath", NO_HOOKS));
        }
        let mut overrides: Vec<(String, String)> = forced
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        // The filters were already replaced when the repository was opened.
        overrides.extend(self.overrides.iter().skip(FORCED.len()).cloned());

        let local: BTreeSet<&str> = config
            .iter()
            .filter(|(scope, _, _)| theirs(scope))
            .map(|(_, key, _)| key.as_str())
            .collect();
        for (key, default) in [("core.sshcommand", "ssh"), ("core.askpass", "")] {
            if local.contains(key) {
                let value = mine(key).unwrap_or_else(|| default.to_string());
                overrides.push((key.to_string(), value));
            }
        }
        // An empty helper clears the list, after which only the user's own are added.
        let helpers = |key: &str| key.starts_with("credential.") && key.ends_with(".helper");
        let added: BTreeSet<&str> = local.iter().copied().filter(|key| helpers(key)).collect();
        for key in added {
            overrides.push((key.to_string(), String::new()));
            overrides.extend(
                config
                    .iter()
                    .filter(|(scope, name, _)| {
                        matches!(scope.as_str(), "global" | "system") && name == key
                    })
                    .map(|(_, name, value)| (name.clone(), value.clone())),
            );
        }
        Ok(overrides)
    }

    /// A repository's own `gc.*expire*` settings may keep history longer than
    /// usual or throw it away sooner. Tidying expires nothing they speak of.
    pub(crate) fn keep_expiry(&self) -> Result<Vec<(String, String)>, String> {
        let config = self
            .config()
            .ok_or_else(|| "this repository could not be read safely".to_string())?;
        let keys: BTreeSet<&str> = config
            .iter()
            .filter(|(scope, key, _)| {
                matches!(scope.as_str(), "local" | "worktree")
                    && key.starts_with("gc.")
                    && key.contains("expire")
            })
            .map(|(_, key, _)| key.as_str())
            .collect();
        // Further back than any history. Not "never", which some builds of Git
        // refuse as a prune date.
        Ok(keys
            .into_iter()
            .map(|key| (key.to_string(), "40.years.ago".to_string()))
            .collect())
    }

    fn git_dir(&self) -> Option<PathBuf> {
        let output = self.run(GIT_DIR, 4096).filter(|output| output.success)?;
        folder(&output.bytes)
    }

    /// Replace every filter driver the repository defines with the user's own
    /// global definition, or with nothing.
    fn neutralize_filters(&mut self) -> Option<()> {
        let output = self.run(
            &["config", "--list", "--show-scope", "--includes", "-z"],
            CONFIG_LIMIT,
        )?;
        if !output.success || output.truncated {
            return None;
        }
        let mut trusted: BTreeMap<String, String> = BTreeMap::new();
        let mut local: BTreeSet<String> = BTreeSet::new();
        let mut overrides_honoured = false;
        let mut fields = output.bytes.split(|byte| *byte == 0);
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            let Ok(entry) = std::str::from_utf8(entry) else {
                // A filter name that is not UTF-8 cannot be overridden exactly,
                // so nothing may run for this repository.
                if entry.starts_with(b"filter.") || entry.starts_with(b"lfs.") {
                    return None;
                }
                continue;
            };
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            // git-lfs runs programs named by these, even for a filter the user trusts.
            if matches!(scope, b"local" | b"worktree") && key.starts_with("lfs.extension.") {
                return None;
            }
            overrides_honoured |= scope == b"command" && key == "core.fsmonitor";
            let runs_commands = key.starts_with("filter.")
                && [".clean", ".smudge", ".process", ".required"]
                    .iter()
                    .any(|suffix| key.ends_with(suffix));
            if !runs_commands {
                continue;
            }
            match scope {
                b"global" | b"system" => {
                    trusted.insert(key.to_string(), value.to_string());
                }
                // Our own forced values.
                b"command" => {}
                _ => {
                    local.insert(key.to_string());
                }
            }
        }
        // Git older than 2.31 ignores the override variables. Without them
        // nothing further may run.
        if !overrides_honoured {
            return None;
        }
        // Only what the repository defines is replaced: Git treats an empty
        // `process` as overriding `clean`, so nothing is set without need.
        for key in local {
            let fallback = if key.ends_with(".required") {
                "false"
            } else {
                ""
            };
            let value = trusted
                .get(&key)
                .cloned()
                .unwrap_or_else(|| fallback.to_string());
            self.overrides.push((key, value));
        }
        Some(())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.isolated(&self.work_tree);
        command
            .arg("--git-dir")
            .arg(self.work_tree.join(".git"))
            .arg("--work-tree")
            .arg(&self.work_tree)
            .args(args);
        command
    }

    /// Git in `directory` with a closed environment and the forced settings.
    fn isolated(&self, directory: &Path) -> Command {
        let fallback = if cfg!(windows) {
            "git.exe"
        } else {
            "/usr/bin/git"
        };
        let mut command =
            Command::new(env::find_on_path("git").unwrap_or_else(|| PathBuf::from(fallback)));
        command
            .current_dir(directory)
            .env_clear()
            .env("PATH", env::tool_path())
            .env("LC_ALL", "C")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_PAGER", "cat")
            .env("GIT_SSH_COMMAND", "false")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in ["HOME", "XDG_CONFIG_HOME", "GIT_CONFIG_GLOBAL"]
            .into_iter()
            .chain(env::SYSTEM_VARIABLES.iter().copied())
        {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.env("GIT_CONFIG_COUNT", self.overrides.len().to_string());
        for (index, (key, value)) in self.overrides.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{index}"), key);
            command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
        command
    }

    /// Run with a deadline, keeping at most `limit` bytes but always draining
    /// the pipe so large output does not make git fail.
    fn run(&self, args: &[&str], limit: usize) -> Option<Output> {
        Self::finish(self.command(args), limit)
    }

    fn finish(mut command: Command, limit: usize) -> Option<Output> {
        let mut child = platform::spawn(&mut command, true).ok()?;
        let mut stdout = child.stdout.take()?;
        let (done, read) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut truncated = false;
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let room = limit.saturating_sub(bytes.len());
                        bytes.extend_from_slice(&chunk[..count.min(room)]);
                        truncated |= count > room;
                    }
                }
            }
            let _ = done.send((bytes, truncated));
        });
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < GIT_TIMEOUT => {
                    std::thread::sleep(Duration::from_millis(3));
                }
                _ => {
                    platform::signal_group(child.id(), &[], true);
                    let _ = child.wait();
                    return None;
                }
            }
        };
        // Something that left the group may hold the pipe open for good.
        let (bytes, truncated) = read.recv_timeout(Duration::from_secs(1)).ok()?;
        Some(Output {
            success: status.success(),
            bytes,
            truncated,
        })
    }

    fn line(&self, args: &[&str]) -> Option<String> {
        let output = self.run(args, 4096).filter(|output| output.success)?;
        let text = String::from_utf8(output.bytes).ok()?.trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    /// `path` below the work tree, written the way Git writes paths.
    fn relative(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.work_tree).ok()?.to_str()?;
        Some(if cfg!(windows) {
            relative.replace('\\', "/")
        } else {
            relative.to_string()
        })
    }

    /// Uncommitted changes at or below `path`, so that a folder in a larger
    /// repository only answers for itself.
    fn dirty(&self, path: &Path) -> Option<bool> {
        let relative = self.relative(path)?;
        let output = self.run(
            &[
                "--literal-pathspecs",
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
                "--ignore-submodules=all",
                "--",
                if relative.is_empty() { "." } else { &relative },
            ],
            1,
        )?;
        output.success.then_some(!output.bytes.is_empty())
    }

    /// Read the raw commit object. `git log` is avoided because it can be told
    /// to run signature verification programs.
    fn last_commit(&self) -> Option<LastCommit> {
        let output = self
            .run(&["cat-file", "commit", "HEAD"], 64 * 1024)
            .filter(|output| output.success)?;
        parse_commit(&String::from_utf8_lossy(&output.bytes))
    }

    /// Whether `git push` alone knows where to send the current branch.
    fn plain_push_works(&self) -> bool {
        let setting = |key| self.line(&["config", "--get", key]);
        self.line(&["symbolic-ref", "--quiet", "HEAD"]).is_some()
            && (self
                .line(&["rev-parse", "--symbolic-full-name", "@{upstream}"])
                .is_some()
                || setting("push.default").as_deref() == Some("current")
                || setting("push.autoSetupRemote").as_deref() == Some("true"))
    }

    /// Whether the index holds anything at or below `relative`.
    pub(crate) fn tracks_anything_under(&self, path: &Path) -> Option<bool> {
        let relative = self.relative(path)?;
        let output = self.run(&["ls-files", "-z", "--", &pathspec(&relative)], 1)?;
        output.success.then_some(!output.bytes.is_empty())
    }

    /// Whether anything at or below `path` is neither tracked nor ignored. Such
    /// files are the user's own, even inside a folder that `check-ignore` reports
    /// as ignored (`build/*` with `!build/keep-me`).
    #[cfg_attr(windows, allow(dead_code))] // used by disk cleanup
    pub(crate) fn has_unignored_under(&self, path: &Path) -> Option<bool> {
        let relative = self.relative(path)?;
        let output = self.run(
            &[
                "ls-files",
                "-z",
                "--others",
                "--exclude-standard",
                "--",
                &pathspec(&relative),
            ],
            1,
        )?;
        output.success.then_some(!output.bytes.is_empty())
    }

    /// Every repository around `directory`, nearest first, stopping below the
    /// user's home directory. `None` stands for one that cannot be read.
    #[cfg_attr(windows, allow(dead_code))] // used by disk cleanup
    pub(crate) fn enclosing(directory: &Path) -> Vec<Option<Self>> {
        let home = platform::home_dir();
        directory
            .ancestors()
            .take_while(|ancestor| *ancestor == directory || home.as_deref() != Some(*ancestor))
            .filter(|ancestor| std::fs::symlink_metadata(ancestor.join(".git")).is_ok())
            .map(Self::open)
            .collect()
    }

    pub(crate) fn ignores_file(&self, path: &Path) -> Option<bool> {
        let relative = self.relative(path)?;
        let output = self.run(&["check-ignore", "-q", "--", &relative], 1)?;
        Some(output.success)
    }

    pub(crate) fn ignores_directory(&self, path: &Path) -> Option<bool> {
        let relative = self.relative(path)?;
        let directory = format!("{relative}/");
        let output = self.run(&["check-ignore", "-q", "--", &directory], 1)?;
        Some(output.success)
    }
}

fn parse_commit(text: &str) -> Option<LastCommit> {
    let (headers, message) = text.split_once("\n\n").unwrap_or((text, ""));
    let committer = headers
        .lines()
        .find_map(|line| line.strip_prefix("committer "))?;
    let after_email = committer.rsplit_once('>')?.1;
    let time = after_email.split_whitespace().next()?.parse().ok()?;
    let subject = message
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(200)
        .collect();
    Some(LastCommit { subject, time })
}

/// Where `origin` points, without any sign-in details in the address.
pub(crate) fn remote_url(path: &Path) -> Option<String> {
    let repository = Repository::containing(path)??;
    let url = repository.line(&["config", "--get", "remote.origin.url"])?;
    Some(match url.split_once("://") {
        Some((scheme, rest)) if scheme.starts_with("http") => {
            let host_end = rest.find('/').unwrap_or(rest.len());
            let start = rest[..host_end].rfind('@').map_or(0, |at| at + 1);
            format!("{scheme}://{}", &rest[start..])
        }
        _ => redact_line(&url),
    })
}

const GIT_DIR: &[&str] = &["rev-parse", "--path-format=absolute", "--git-dir"];

/// A folder Git printed, resolved so two spellings of it compare equal.
fn folder(output: &[u8]) -> Option<PathBuf> {
    let text = std::str::from_utf8(output).ok()?;
    std::fs::canonicalize(text.trim_end_matches(['\n', '\r'])).ok()
}

/// A link in the git folder that leads out of it, which would have a fetch or
/// pull write wherever it points. Hooks and configuration are only read.
fn leads_outside(git_dir: &Path) -> Option<PathBuf> {
    let mut waiting = vec![(git_dir.to_path_buf(), usize::MAX)];
    while let Some((directory, levels)) = waiting.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            let top = levels == usize::MAX;
            if top && matches!(entry.file_name().to_str(), Some("hooks" | "config")) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                let inside = path
                    .canonicalize()
                    .is_ok_and(|target| target.starts_with(git_dir));
                if !inside {
                    return Some(path);
                }
            } else if kind.is_dir() {
                // Refs and their logs nest by name; object folders do not.
                let deeper = match (top, entry.file_name().to_str()) {
                    (true, Some("refs" | "logs")) => Some(64),
                    (true, Some("objects" | "info" | "lfs")) => Some(0),
                    (true, _) => None,
                    (false, _) => levels.checked_sub(1),
                };
                if let Some(levels) = deeper {
                    waiting.push((path, levels));
                }
            }
        }
    }
    None
}

/// Whether a repository's own setting can stay in place for a fetch, pull or
/// push: it names no program that runs then and writes nowhere new, or it is one
/// that is replaced. Anything not listed here is refused.
fn harmless(key: &str, value: &str, push: bool) -> bool {
    let Some((section, rest)) = key.split_once('.') else {
        return false;
    };
    let (subsection, name) = match rest.rsplit_once('.') {
        Some((subsection, name)) => (Some(subsection), name),
        None => (None, rest),
    };
    let among = |names: &str| names.split_whitespace().any(|allowed| allowed == name);
    match (section, subsection.is_some()) {
        // Nothing in these is run by a fetch, pull or push.
        (
            "advice" | "alias" | "apply" | "blame" | "color" | "column" | "feature" | "format"
            | "gitbutler" | "gitflow" | "github" | "gitlab" | "gk" | "gui" | "help" | "i18n"
            | "index" | "init" | "log" | "notes" | "pack" | "rerere" | "status" | "versionsort",
            _,
        ) => true,
        // One runs a command; the others write a pack wherever they name.
        ("gc", _) => !matches!(
            name,
            "recentobjectshook" | "repackfilter" | "repackfilterto"
        ),
        ("maintenance", _) => among("auto enabled strategy"),
        // `fsmonitor`, `sshcommand`, `askpass` and, but for a push, `hookspath`
        // are replaced; `worktree` is checked against the repository's folder.
        ("core", false) => among(
            "repositoryformatversion filemode bare logallrefupdates ignorecase precomposeunicode \
             symlinks autocrlf eol safecrlf protecthfs protectntfs quotepath excludesfile \
             attributesfile longpaths fscache untrackedcache splitindex sparsecheckout \
             sparsecheckoutcone preloadindex compression loosecompression bigfilethreshold \
             commitgraph multipackindex whitespace abbrev trustctime checkstat sharedrepository \
             commentchar worktree fsmonitor sshcommand askpass hookspath",
        ),
        ("extensions", false) => among(
            "worktreeconfig partialclone objectformat compatobjectformat refstorage \
             preciousobjects noop relativeworktrees",
        ),
        ("remote", false) => among("pushdefault"),
        ("remote", true) => among(
            "url fetch pushurl push prune prunetags tagopt skipdefaultupdate skipfetchall mirror \
             promisor partialclonefilter gh-resolved lfsurl lfspushurl followremotehead",
        ),
        ("branch", false) => among("autosetupmerge autosetuprebase sort"),
        // Editors keep their own notes on a branch.
        ("branch", true) => {
            among("remote merge rebase pushremote description")
                || ["vscode-", "github-", "gh-"]
                    .iter()
                    .any(|tool| name.starts_with(tool))
        }
        ("user" | "author" | "committer", false) => among("name email signingkey useconfigonly"),
        ("commit" | "tag", false) => {
            among("gpgsign template sort forcesignannotated cleanup verbose status")
        }
        ("gpg", false) => among("format"),
        ("pull", false) => among("rebase ff"),
        ("push", false) => among("default autosetupremote followtags useforceifincludes"),
        ("fetch", false) => among("prune prunetags recursesubmodules writecommitgraph parallel"),
        ("merge", false) => among(
            "ff conflictstyle autostash verifysignatures renamelimit renames log stat tool guitool",
        ),
        ("rebase", false) => among("autostash autosquash updaterefs stat"),
        ("diff", false) => {
            among("algorithm renames noprefix mnemonicprefix renamelimit colormoved context")
        }
        ("transfer" | "receive", false) => among("fsckobjects"),
        ("worktree", false) => among("guessremote userelativepaths"),
        ("submodule", false) => among("active recurse fetchjobs"),
        // An update setting starting with `!` is a command.
        ("submodule", true) => {
            among("url active branch ignore fetchrecursesubmodules shallow")
                || (name == "update" && !value.starts_with('!'))
        }
        // Replaced by the user's own definition, or by nothing.
        ("filter", true) => among("clean smudge process required"),
        ("credential", _) => among("helper username usehttppath"),
        // What an include brings in is listed, and checked like the rest.
        ("include", false) | ("includeif", true) => among("path"),
        ("http", false) => among("postbuffer version"),
        ("lfs", false) => among(
            "repositoryformatversion url pushurl fetchinclude fetchexclude concurrenttransfers \
             locksverify",
        ),
        ("lfs", true) => among("access locksverify"),
        // A push runs the project's hooks, however they are declared.
        ("hook", true) => push,
        _ => false,
    }
}

/// The path as git should match it: no wildcards, and without regard to case
/// where the file system has none.
fn pathspec(relative: &str) -> String {
    let magic = if cfg!(any(windows, target_os = "macos")) {
        "literal,icase"
    } else {
        "literal"
    };
    format!(":({magic}){relative}")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unpushed {
    NoRemote,
    Commits(u64),
    /// Commits on a branch that a plain `git push` would refuse to send.
    Unpublished(u64),
}

/// How much of the history exists nowhere else, as far as the last fetch knows.
pub(crate) fn unpushed(path: &Path) -> Option<Unpushed> {
    let repository = Repository::containing(path)??;
    repository.line(&["rev-parse", "--verify", "HEAD"])?;
    if repository.line(&["remote"]).is_none() {
        return Some(Unpushed::NoRemote);
    }
    let count = repository.line(&["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
    let count = count.parse().ok()?;
    Some(if repository.plain_push_works() {
        Unpushed::Commits(count)
    } else {
        Unpushed::Unpublished(count)
    })
}

/// Where a project stands against its remote, as far as the last fetch knows.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct SyncState {
    pub repository: bool,
    pub branch: Option<String>,
    /// Files with uncommitted changes.
    pub changed: usize,
    pub remote: bool,
    /// The branch follows one on the remote.
    pub upstream: bool,
    pub ahead: u64,
    pub behind: u64,
    /// The repository has a filter of its own, which is not run, so files may
    /// be counted as changed that are not.
    pub filtered: bool,
}

/// A repository that cannot be read is an error, never a clean one.
pub fn sync_state(path: &Path) -> Result<SyncState, CatalogError> {
    let unreadable = || invalid("this project's Git status could not be read");
    let mut state = SyncState::default();
    let Some(repository) = Repository::containing(path) else {
        return Ok(state);
    };
    let repository = repository.ok_or_else(unreadable)?;
    state.repository = true;
    state.filtered = repository.overrides.iter().any(|(key, value)| {
        key.starts_with("filter.")
            && (key.ends_with(".clean") || key.ends_with(".process"))
            && value.is_empty()
    });
    state.branch = repository.line(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
    state.changed = repository
        .relative(path)
        .and_then(|relative| {
            repository.run(
                &[
                    "--literal-pathspecs",
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=normal",
                    "--ignore-submodules=all",
                    "--",
                    if relative.is_empty() { "." } else { &relative },
                ],
                1024 * 1024,
            )
        })
        .filter(|output| output.success)
        .map(|output| output.bytes.iter().filter(|byte| **byte == b'\n').count())
        .ok_or_else(unreadable)?;
    state.remote = repository.line(&["remote"]).is_some();
    if let Some(counts) =
        repository.line(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])
    {
        let mut counts = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
        state.upstream = true;
        state.behind = counts.next().unwrap_or(0);
        state.ahead = counts.next().unwrap_or(0);
    }
    Ok(state)
}

pub(crate) fn inspect(path: &Path) -> Summary {
    let unknown = |state| Summary {
        state,
        branch: None,
        dirty: None,
        last_commit: None,
    };
    // The project may be a folder inside its repository, such as `web` in `shop/web`.
    let repository = match Repository::containing(path) {
        None => return unknown(Inspection::NotRepository),
        Some(None) => return unknown(Inspection::Unknown),
        Some(Some(repository)) => repository,
    };
    // One the surrounding repository ignores, and tracks nothing of, is not part of it.
    if repository.work_tree != path
        && repository.ignores_directory(path) == Some(true)
        && repository.tracks_anything_under(path) == Some(false)
    {
        return unknown(Inspection::NotRepository);
    }
    let branch = repository.line(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
    let has_head = repository
        .line(&["rev-parse", "--verify", "HEAD"])
        .is_some();
    let dirty = repository.dirty(path);
    let state = if (branch.is_some() || has_head) && dirty.is_some() {
        Inspection::Known
    } else {
        Inspection::Unknown
    };
    Summary {
        state,
        branch,
        dirty,
        last_commit: has_head.then(|| repository.last_commit()).flatten(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_parsing_skips_multiline_signature_headers() {
        let commit = "tree abc\nauthor A <a@example.invalid> 10 +0000\ncommitter B <b@example.invalid> 1700000000 -0500\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\nFix the thing\n\nBody\n";
        assert_eq!(
            parse_commit(commit),
            Some(LastCommit {
                subject: "Fix the thing".into(),
                time: 1_700_000_000
            })
        );
    }
}
