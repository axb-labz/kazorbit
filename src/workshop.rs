//! Small repairs and starting points: environment files, missing release files,
//! and the user's own project templates. Nothing here overwrites a file, and no
//! environment value is ever read out of this module.

use crate::detect;
use crate::git::Repository;
use crate::tasks::new_project_target;
use crate::{
    canonical_directory, inspect_release_readiness, invalid, is_regular_file, now_seconds,
    safe_manifest_text, unique_id, CatalogError,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

// --- Environment files ------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EnvFolder {
    /// Relative to the project; empty for the root.
    pub folder: String,
    pub example: Option<String>,
    pub has_env: bool,
    /// Named in the example and absent from `.env`.
    pub missing: Vec<String>,
    /// Set in `.env` and absent from the example.
    pub undocumented: Vec<String>,
    /// `.env` exists in a repository that does not ignore it.
    pub exposed: bool,
    /// Git already has `.env`, so ignoring it would change nothing.
    pub tracked: bool,
    /// Files that exist and could not be read, so nothing is compared with them.
    pub unreadable: Vec<String>,
}

/// Whether `text` holds the closing `quote`, not escaped.
fn closes(text: &str, quote: char) -> bool {
    let mut escaped = false;
    text.chars().any(|c| {
        let found = c == quote && !escaped;
        escaped = c == '\\' && !escaped && quote != '\'';
        found
    })
}

/// Variable names only. Values are dropped as each line is read, and so are the
/// further lines of a value that spans several, which may look like names.
fn assigned(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    let mut quoted: Option<char> = None;
    let mut block = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        if let Some(quote) = quoted {
            if closes(line, quote) {
                quoted = None;
            }
            continue;
        }
        // A key pasted without quotes: skip to its last line.
        if block {
            block = !line.contains("-----END");
            continue;
        }
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim_start();
        if let Some(quote) = value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))
        {
            if !closes(&value[1..], quote) {
                quoted = Some(quote);
            }
        }
        block = value.starts_with("-----BEGIN") && !value.contains("-----END");
        let name = name.trim();
        let valid = !name.starts_with(|c: char| c.is_ascii_digit())
            && !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if valid && seen.insert(name.to_string()) {
            found.push(name.to_string());
        }
    }
    found
}

/// The names in a file, or `None` when it cannot be read as text.
fn names(path: &Path) -> Option<Vec<String>> {
    safe_manifest_text(path).map(|text| assigned(&text))
}

/// Whether Git ignores the file, and whether it has it already.
fn git_state(env_file: &Path) -> (bool, bool) {
    let Some(Some(repository)) = env_file.parent().and_then(Repository::containing) else {
        return (false, false);
    };
    let tracked = repository.tracks_anything_under(env_file) == Some(true);
    let exposed = tracked || repository.ignores_file(env_file) == Some(false);
    (exposed, tracked)
}

fn folder_report(root: &Path, dir: &Path) -> Option<EnvFolder> {
    let example = crate::ENV_TEMPLATES
        .iter()
        .find(|name| is_regular_file(&dir.join(name)));
    let env_file = dir.join(".env");
    let has_env = env_file.symlink_metadata().is_ok();
    if example.is_none() && !has_env {
        return None;
    }
    let mut unreadable = Vec::new();
    let wanted = example.and_then(|name| {
        let found = names(&dir.join(name));
        if found.is_none() {
            unreadable.push(name.to_string());
        }
        found
    });
    let set = has_env.then(|| names(&env_file)).flatten();
    if has_env && set.is_none() {
        unreadable.push(".env".to_string());
    }
    // A file that could not be read has unknown names, not none.
    let missing = match (&wanted, &set) {
        (Some(wanted), Some(set)) => wanted
            .iter()
            .filter(|n| !set.contains(n))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let undocumented = match (&set, &wanted, example) {
        (Some(set), Some(wanted), _) => set
            .iter()
            .filter(|n| !wanted.contains(n))
            .cloned()
            .collect(),
        (Some(set), None, None) => set.clone(),
        _ => Vec::new(),
    };
    let (exposed, tracked) = if has_env {
        git_state(&env_file)
    } else {
        (false, false)
    };
    Some(EnvFolder {
        folder: dir
            .strip_prefix(root)
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        example: example.map(|name| name.to_string()),
        has_env,
        missing,
        undocumented,
        exposed,
        tracked,
        unreadable,
    })
}

/// The folders of a project that use environment files.
pub fn env_report(root: &Path) -> Result<Vec<EnvFolder>, CatalogError> {
    let root = canonical_directory(root)?;
    let mut dirs = vec![root.clone()];
    dirs.extend(detect::nested_projects(&root));
    Ok(dirs
        .iter()
        .filter_map(|dir| folder_report(&root, dir))
        .collect())
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EnvFix {
    /// Make `.env` from the example, when there is none.
    Create,
    /// Add the names the example has to `.env`, without values.
    AddMissing,
    /// Add the names `.env` has to the example, without values.
    Document,
    /// Tell Git to ignore `.env`.
    Ignore,
}

/// A folder of the project, refusing anything that would lead outside it.
fn inside(root: &Path, folder: &str) -> Result<PathBuf, CatalogError> {
    let relative = Path::new(folder);
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(invalid("that folder is not part of the project"));
    }
    let dir = canonical_directory(&root.join(relative))?;
    if !dir.starts_with(root) {
        return Err(invalid("that folder is not part of the project"));
    }
    Ok(dir)
}

/// Copies of projects are readable by their owner only. Windows already keeps
/// each user's application data to that user.
fn owner_only(folder: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// A copied file keeps its permissions, but its owner can always change it.
fn keep_writable(original: &fs::Metadata, copy: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = original.permissions().mode() & 0o777;
        fs::set_permissions(copy, fs::Permissions::from_mode(mode | 0o600))
    }
    #[cfg(not(unix))]
    {
        let mut permissions = original.permissions();
        // Only clears the read-only attribute; Windows has no world bits.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(copy, permissions)
    }
}

/// Write a file that does not exist yet. `mode` is the Unix permissions.
fn create(path: &Path, content: &[u8], mode: u32) -> Result<(), CatalogError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    #[cfg(not(unix))]
    let _ = mode;
    options.open(path)?.write_all(content)?;
    Ok(())
}

/// Add lines to the end of a regular file, or start it.
fn append(path: &Path, lines: &[String], mode: u32) -> Result<(), CatalogError> {
    if path.symlink_metadata().is_err() {
        return create(path, format!("{}\n", lines.join("\n")).as_bytes(), mode);
    }
    if !is_regular_file(path) {
        return Err(invalid("that file is a link or not a file"));
    }
    let existing = fs::read(path)?;
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    if existing.last().is_some_and(|byte| *byte != b'\n') {
        file.write_all(b"\n")?;
    }
    file.write_all(format!("{}\n", lines.join("\n")).as_bytes())?;
    Ok(())
}

pub fn env_fix(root: &Path, folder: &str, fix: EnvFix) -> Result<(), CatalogError> {
    let root = canonical_directory(root)?;
    let dir = inside(&root, folder)?;
    let report = folder_report(&root, &dir).ok_or_else(|| invalid("no environment files there"))?;
    let env_file = dir.join(".env");
    let blank =
        |names: &[String]| -> Vec<String> { names.iter().map(|n| format!("{n}=")).collect() };
    match fix {
        EnvFix::Create => {
            let example = report
                .example
                .ok_or_else(|| invalid("there is no example to copy"))?;
            let content = safe_manifest_text(&dir.join(example))
                .ok_or_else(|| invalid("the example could not be read"))?;
            create(&env_file, content.as_bytes(), 0o600)
        }
        EnvFix::AddMissing if !report.missing.is_empty() => {
            append(&env_file, &blank(&report.missing), 0o600)
        }
        EnvFix::Document if !report.undocumented.is_empty() => {
            let example = dir.join(report.example.as_deref().unwrap_or(crate::ENV_TEMPLATES[0]));
            append(&example, &blank(&report.undocumented), 0o644)
        }
        EnvFix::Ignore if report.tracked => Err(invalid(
            "Git already has .env, so ignoring it changes nothing. Run 'git rm --cached .env', commit, and change any secrets it held",
        )),
        EnvFix::Ignore if report.exposed => {
            append(&dir.join(".gitignore"), &[".env".to_string()], 0o644)
        }
        _ => Err(invalid("there is nothing to change")),
    }
}

// --- Release files ----------------------------------------------------------

/// Write one of the starting files the release check offers, if it is missing.
pub fn add_release_file(root: &Path, path: &str) -> Result<(), CatalogError> {
    let root = canonical_directory(root)?;
    let template = inspect_release_readiness(&root)?
        .templates
        .into_iter()
        .find(|t| t.path == path)
        .ok_or_else(|| invalid("there is no starting file for that"))?;
    let mut dir = root.clone();
    let relative = Path::new(&template.path);
    // The template paths are fixed; a link among the folders must not redirect one.
    if let Some(parent) = relative.parent() {
        for part in parent.components() {
            dir.push(part);
            match dir.symlink_metadata() {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(invalid("a folder on the way is a link or a file")),
                Err(_) => fs::create_dir(&dir)?,
            }
        }
    }
    let target = root.join(relative);
    if !crate::release::can_start(&target) {
        return Err(invalid(format!("{path} already exists")));
    }
    if target.symlink_metadata().is_ok() {
        fs::remove_file(&target)?;
    }
    create(&target, template.content.as_bytes(), 0o644)
}

// --- Own templates ----------------------------------------------------------

/// Never part of a copy: history, dependencies, caches and credential stores.
const LEFT_OUT_FOLDERS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".parcel-cache",
    ".dart_tool",
    ".gradle",
    ".venv",
    "__pycache__",
    ".kazorbit-trash",
    ".aws",
    ".ssh",
    ".terraform",
    ".kube",
    ".gnupg",
];
/// Files that hold credentials.
const LEFT_OUT_FILES: &[&str] = &[
    "auth.json",
    ".npmrc",
    ".netrc",
    ".envrc",
    ".dev.vars",
    ".yarnrc.yml",
    ".git-credentials",
    ".htpasswd",
    ".pgpass",
    "secrets.yml",
    "secrets.yaml",
    "secrets.json",
    "master.key",
    "key.properties",
    "local.properties",
    ".pypirc",
    "wp-config.php",
    "credentials.toml",
    ".vault-token",
    ".mcp.json",
    "settings.local.json",
];
/// Left out only beside a manifest, where they are build output or downloads;
/// elsewhere a folder with one of these names may be the user's own source.
const GENERATED: &[&str] = &["vendor", "target", "dist", "build", "coverage", "venv"];
const MANIFESTS: &[&str] = &[
    "package.json",
    "composer.json",
    "Cargo.toml",
    "pubspec.yaml",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "Gemfile",
    "build.gradle",
    "build.gradle.kts",
    "pom.xml",
    "CMakeLists.txt",
];
const SECRET_ENDINGS: &[&str] = &[
    ".env",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".keystore",
    ".jks",
    ".ppk",
    ".tfvars",
    ".kdbx",
    ".log",
    ".dump",
    ".bak",
    ".sql.gz",
];
const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 200 * 1_000_000;

/// A folder whose contents are downloaded, built or otherwise not the user's own.
pub(crate) fn generated_folder(name: &str, in_project: bool) -> bool {
    LEFT_OUT_FOLDERS.contains(&name) || (in_project && GENERATED.contains(&name))
}

/// Whether a folder holds a manifest, which makes `build` or `vendor` beside it
/// generated.
pub(crate) fn has_manifest(folder: &Path) -> bool {
    MANIFESTS
        .iter()
        .any(|name| is_regular_file(&folder.join(name)))
}

/// Whether a lowercase file name is a database, or one of the files SQLite keeps
/// beside it, which hold its newest rows.
pub(crate) fn database_file(name: &str) -> bool {
    let name = ["-wal", "-shm", "-journal"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name);
    [".sqlite", ".sqlite3", ".db", ".db3"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn left_out(name: &str, in_project: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    if crate::ENV_TEMPLATES.contains(&lower.as_str()) {
        return false;
    }
    let credentials = (lower.starts_with("credentials")
        || lower.starts_with("service-account")
        || lower.starts_with("client_secret"))
        && lower.ends_with(".json");
    // A numbered copy, as in `app.sqlite.1`, holds what the original does.
    let original = lower
        .rsplit_once('.')
        .filter(|(_, number)| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
        .map_or(lower.as_str(), |(original, _)| original);
    generated_folder(name, in_project)
        || LEFT_OUT_FILES.contains(&lower.as_str())
        || database_file(original)
        || lower.starts_with(".env.")
        || crate::security::is_env_file(name)
        || lower.contains(".tfstate")
        || credentials
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.starts_with("id_ecdsa")
        || lower.starts_with("id_dsa")
        || SECRET_ENDINGS.iter().any(|end| original.ends_with(end))
}

/// How much one copy may hold, and what else it must not.
pub(crate) struct Rules {
    pub(crate) max_files: usize,
    pub(crate) max_bytes: u64,
    pub(crate) max_depth: usize,
    /// Said when a limit is passed.
    pub(crate) too_large: &'static str,
    /// A further reason to leave a file behind, judged from its contents.
    pub(crate) withhold: Option<fn(&Path, u64) -> bool>,
}

const TEMPLATE: Rules = Rules {
    max_files: MAX_FILES,
    max_bytes: MAX_BYTES,
    max_depth: 24,
    too_large: "too large for a template (over 20,000 files or 200 MB without dependencies)",
    withhold: None,
};

#[derive(Default)]
pub(crate) struct Copied {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    /// Links and other things that are not ordinary files.
    pub(crate) left_behind: usize,
    /// Everything that was not copied, links included.
    pub(crate) left_out: Vec<PathBuf>,
    /// Set when only counting; a real copy fails instead.
    pub(crate) too_large: bool,
}

/// Copy the ordinary files of a tree into `to`, which must be a new, empty
/// folder. Links are not followed or copied. Without `to` nothing is written,
/// and the same walk says what a copy would do.
pub(crate) fn copy_tree(
    from: &Path,
    to: Option<&Path>,
    rules: &Rules,
    done: &mut Copied,
    depth: usize,
) -> Result<(), CatalogError> {
    if depth > rules.max_depth {
        return Err(invalid("that folder is nested too deeply to copy"));
    }
    let in_project = has_manifest(from);
    let failed = |path: &Path, error: std::io::Error| {
        invalid(format!("could not copy '{}': {error}", path.display()))
    };
    for entry in fs::read_dir(from).map_err(|error| failed(from, error))? {
        // Counting stops here too: nothing this large is going anywhere.
        if done.files > rules.max_files.saturating_mul(10) {
            break;
        }
        let entry = entry.map_err(|error| failed(from, error))?;
        let name = entry.file_name();
        let path = entry.path();
        if left_out(&name.to_string_lossy(), in_project) {
            done.left_out.push(path);
            continue;
        }
        let kind = entry.file_type().map_err(|error| failed(&path, error))?;
        let target = to.map(|to| to.join(&name));
        if kind.is_dir() {
            if let Some(target) = &target {
                fs::create_dir(target).map_err(|error| failed(&path, error))?;
            }
            copy_tree(&path, target.as_deref(), rules, done, depth + 1)?;
        } else if kind.is_file() {
            let metadata = entry.metadata().map_err(|error| failed(&path, error))?;
            if rules
                .withhold
                .is_some_and(|withhold| withhold(&path, metadata.len()))
            {
                done.left_out.push(path);
                continue;
            }
            done.files += 1;
            done.bytes = done.bytes.saturating_add(metadata.len());
            if done.files > rules.max_files || done.bytes > rules.max_bytes {
                if target.is_some() {
                    return Err(invalid(rules.too_large));
                }
                done.too_large = true;
            }
            match target {
                Some(target) => {
                    fs::copy(&path, &target).map_err(|error| failed(&path, error))?;
                    keep_writable(&metadata, &target).map_err(|error| failed(&path, error))?;
                }
                // A file that cannot be opened would fail the copy.
                None => drop(fs::File::open(&path).map_err(|error| failed(&path, error))?),
            }
        } else {
            done.left_behind += 1;
            done.left_out.push(path);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OwnTemplate {
    pub id: String,
    pub name: String,
    /// The project it was taken from.
    pub source: String,
    pub files: usize,
    pub bytes: u64,
    pub created_at: i64,
    /// Links in the project that the template does not hold.
    #[serde(default)]
    pub left_behind: usize,
}

fn template_dir(store: &Path, id: &str) -> Result<PathBuf, CatalogError> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(invalid("unknown template"));
    }
    Ok(store.join(id))
}

pub fn list_templates(store: &Path) -> Vec<OwnTemplate> {
    let mut found: Vec<OwnTemplate> = fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let text = safe_manifest_text(&entry.path().join("template.json"))?;
            serde_json::from_str(&text).ok()
        })
        .collect();
    found.sort_by_key(|t| t.name.to_lowercase());
    found
}

/// Keep a copy of a project's own files, to start other projects from.
pub fn save_template(store: &Path, root: &Path, name: &str) -> Result<OwnTemplate, CatalogError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(invalid("give the template a short name"));
    }
    if list_templates(store)
        .iter()
        .any(|t| t.name.eq_ignore_ascii_case(name))
    {
        return Err(invalid("a template with that name already exists"));
    }
    let root = canonical_directory(root)?;
    let id = unique_id(name);
    let dir = template_dir(store, &id)?;
    fs::create_dir_all(store)?;
    owner_only(store)?;
    fs::create_dir_all(&dir)?;
    let mut done = Copied::default();
    let files = dir.join("files");
    fs::create_dir(&files)?;
    let template = copy_tree(&root, Some(&files), &TEMPLATE, &mut done, 0).and_then(|()| {
        let template = OwnTemplate {
            id,
            name: name.to_string(),
            source: root.display().to_string(),
            files: done.files,
            bytes: done.bytes,
            created_at: now_seconds(),
            left_behind: done.left_behind,
        };
        fs::write(dir.join("template.json"), crate::to_json(&template)?)?;
        Ok(template)
    });
    if template.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    template
}

pub fn delete_template(store: &Path, id: &str) -> Result<(), CatalogError> {
    Ok(fs::remove_dir_all(template_dir(store, id)?)?)
}

/// A new folder `name` in `parent`, filled from a template.
pub fn create_from_template(
    store: &Path,
    id: &str,
    parent: &Path,
    name: &str,
) -> Result<PathBuf, CatalogError> {
    let files = template_dir(store, id)?.join("files");
    if !files.is_dir() {
        return Err(invalid("unknown template"));
    }
    let target = new_project_target(parent, name)?;
    // Only a folder made here is ever removed again.
    fs::create_dir(&target)?;
    let mut done = Copied::default();
    if let Err(error) = copy_tree(&files, Some(&target), &TEMPLATE, &mut done, 0) {
        let _ = fs::remove_dir_all(&target);
        return Err(error);
    }
    Ok(target)
}

#[cfg(test)]
mod tests;
