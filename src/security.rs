//! A read-only search for secrets that are where they should not be. It reports
//! only shapes it is confident of, and never the value itself.

use crate::git::Repository;
use crate::redact::{redact_line, PREFIXES};
use crate::workshop::{generated_folder, has_manifest};
use crate::{canonical_directory, CatalogError};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_FILES: usize = 20_000;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_FINDINGS: usize = 500;
const MAX_DEPTH: usize = 24;
const MAX_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SecurityKind {
    PrivateKey,
    Token,
    UrlPassword,
    EnvTracked,
    EnvExposed,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SecurityFinding {
    pub kind: SecurityKind,
    /// Relative to the project, with forward slashes.
    pub path: String,
    pub line: Option<usize>,
    pub detail: String,
    pub tracked: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct SecurityScan {
    pub findings: Vec<SecurityFinding>,
    pub scanned: usize,
    /// Text files too large or not permitted to be read.
    pub skipped: usize,
    /// A limit was reached, so part of the project was not looked at.
    pub truncated: bool,
}

/// Whether Git has a file, and whether it ignores it. `None` without Git.
#[derive(Default)]
struct Repositories(HashMap<PathBuf, Option<Repository>>);

impl Repositories {
    fn of(&mut self, file: &Path) -> Option<&Repository> {
        let folder = file.parent()?;
        self.0
            .entry(folder.to_path_buf())
            .or_insert_with(|| Repository::containing(folder).flatten())
            .as_ref()
    }

    fn tracked(&mut self, file: &Path) -> bool {
        self.of(file)
            .is_some_and(|repository| repository.tracks_anything_under(file) == Some(true))
    }
}

/// A `.env` that holds values, as opposed to an example of one. Copies handed to
/// others leave out the same files.
pub(crate) fn is_env_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let example = |rest: &str| {
        rest.split(['.', '-', '_']).any(|part| {
            matches!(
                part,
                "example" | "sample" | "template" | "dist" | "defaults" | "schema"
            )
        }) || [".ts", ".js", ".json", ".md"]
            .iter()
            .any(|end| rest.ends_with(end))
    };
    if let Some(rest) = name.strip_prefix(".env") {
        return rest.is_empty() || rest.starts_with(['.', '-', '_', '~']) && !example(rest);
    }
    // Written without the leading dot, only a known stage counts: `env.d.ts` is code.
    name.strip_prefix("env.").is_some_and(|rest| {
        matches!(
            rest,
            "local" | "production" | "prod" | "development" | "dev" | "staging" | "test"
        )
    })
}

/// The text of a small, ordinary, non-binary file.
fn text_of(path: &Path) -> Option<String> {
    if !crate::is_regular_file(path) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES || bytes.iter().take(8000).any(|byte| *byte == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether a file that was not read could have held text: binaries are no loss.
fn missed(path: &Path) -> bool {
    if !crate::is_regular_file(path) {
        return false;
    }
    let mut start = Vec::new();
    match fs::File::open(path).and_then(|file| file.take(8000).read_to_end(&mut start)) {
        Ok(_) => !start.contains(&0),
        Err(_) => true,
    }
}

/// A run of base64 long enough to be key material rather than a word.
fn holds_base64(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
        .any(|run| run.len() >= 40)
}

/// A key's first line with key material after it, not merely a mention of one.
fn private_key_at(lines: &[&str], index: usize) -> bool {
    let line = lines[index];
    let Some(start) = line.find("-----BEGIN ") else {
        return false;
    };
    let header = &line[start..];
    let Some(end) = ["PRIVATE KEY-----", "PRIVATE KEY BLOCK-----"]
        .iter()
        .find_map(|marker| header.find(marker).map(|at| at + marker.len()))
    else {
        return false;
    };
    // Written on one line, with escaped line breaks.
    if holds_base64(&header[end..]) {
        return true;
    }
    lines[index + 1..]
        .iter()
        .take(8)
        .map(|line| line.trim())
        // Encrypted and PGP keys start with `Name: value` lines.
        .find(|line| !line.is_empty() && !line.contains(": "))
        .is_some_and(holds_base64)
}

/// For copies handed to someone else.
pub(crate) fn holds_private_key(path: &Path, bytes: u64) -> bool {
    if bytes > MAX_FILE_BYTES {
        return false;
    }
    text_of(path).is_some_and(|text| {
        let lines: Vec<&str> = text.lines().collect();
        (0..lines.len()).any(|index| private_key_at(&lines, index))
    })
}

/// Which service a word looks like a key for.
fn token(word: &str) -> Option<&'static str> {
    let mixed = |text: &str| {
        text.chars().any(|c| c.is_ascii_digit()) && text.chars().any(|c| c.is_ascii_alphabetic())
    };
    let lower = word.to_ascii_lowercase();
    if [
        "example",
        "xxxx",
        "your",
        "dummy",
        "placeholder",
        "fake",
        "sample",
    ]
    .iter()
    .any(|sign| lower.contains(sign))
    {
        return None;
    }
    if let Some(rest) = word.strip_prefix("npm_") {
        let key = rest.len() >= 30 && rest.chars().all(|c| c.is_ascii_alphanumeric());
        return (key && mixed(rest)).then_some("npm");
    }
    let prefix = *PREFIXES.iter().find(|prefix| word.starts_with(**prefix))?;
    let rest = &word[prefix.len()..];
    let random = rest.len() >= 20
        && (rest
            .split(['-', '_', '.'])
            .any(|part| part.len() >= 20 && mixed(part))
            || rest.len() >= 40
                && mixed(rest)
                && rest.chars().any(|c| c.is_ascii_uppercase())
                && rest.chars().any(|c| c.is_ascii_lowercase()));
    let fits = match prefix {
        "AKIA" | "ASIA" => {
            word.len() == 20
                && mixed(word)
                && word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        }
        "AIza" => word.len() == 39,
        "eyJ" => {
            let parts: Vec<&str> = word.split('.').collect();
            parts.len() == 3
                && parts[1].starts_with("eyJ")
                && parts[2].len() >= 20
                // The published keys of a local Supabase.
                && !parts[1].starts_with("eyJpc3MiOiJzdXBhYmFzZS1kZW1v")
        }
        _ => random,
    };
    fits.then_some(match prefix {
        "ghp_" | "gho_" | "ghs_" | "github_pat_" => "GitHub",
        "glpat-" => "GitLab",
        "xoxb-" | "xoxp-" => "Slack",
        "AKIA" | "ASIA" => "AWS",
        "AIza" => "Google",
        "hf_" => "Hugging Face",
        "eyJ" => "signed JSON web",
        "sk-" => "AI service",
        _ => "payment service",
    })
}

fn token_in(line: &str) -> Option<&'static str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .filter(|word| word.len() >= 16)
        .find_map(|word| token(word.trim_end_matches('.')))
}

/// `scheme://user:password@host` with a password that is not a stand-in.
fn password_in_url(line: &str) -> bool {
    line.match_indices("://").any(|(at, _)| {
        if !line[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return false;
        }
        let authority = line[at + 3..]
            .split(|c: char| c.is_whitespace() || "\"'`/?#\\".contains(c))
            .next()
            .unwrap_or_default();
        let Some((userinfo, host)) = authority.rsplit_once('@') else {
            return false;
        };
        let Some((user, password)) = userinfo.split_once(':') else {
            return false;
        };
        let host = host.split(':').next().unwrap_or_default();
        let made_up = host.is_empty()
            || host.contains(['$', '{', '<'])
            || matches!(host, "host" | "hostname")
            || [".example", ".invalid", ".test"]
                .iter()
                .any(|end| host.ends_with(end))
            || host.split('.').any(|part| part == "example");
        let lower = password.to_ascii_lowercase();
        let placeholder = password.len() < 3
            || password.contains(['$', '{', '}', '<', '>', '*'])
            || password.contains("...")
            || matches!(password, "%s" | "%v" | "%d")
            || password.eq_ignore_ascii_case(user)
            || password
                .chars()
                .next()
                .is_some_and(|first| password.chars().all(|c| c == first))
            || stand_in(&lower)
            || ["your", "example", "changeme", "placeholder", "xxxx"]
                .iter()
                .any(|sign| lower.contains(sign));
        !made_up && !placeholder
    })
}

/// Passwords written where no real one is meant.
pub(crate) fn stand_in(password: &str) -> bool {
    matches!(
        password,
        "password"
            | "passwd"
            | "pass"
            | "secret"
            | "root"
            | "admin"
            | "postgres"
            | "mysql"
            | "user"
            | "test"
            | "guest"
            | "token"
            | "pwd"
            | "redacted"
    )
}

fn relative(root: &Path, file: &Path) -> String {
    let shown: Vec<String> = file
        .strip_prefix(root)
        .unwrap_or(file)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    // A file can be named after what it holds.
    redact_line(&shown.join("/"))
}

fn in_text(text: &str) -> Vec<(SecurityKind, usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if private_key_at(&lines, index) {
            let detail = "A private key is written here".to_string();
            found.push((SecurityKind::PrivateKey, index + 1, detail));
        }
        if let Some(service) = token_in(line) {
            let detail = format!("Looks like a {service} key");
            found.push((SecurityKind::Token, index + 1, detail));
        }
        if password_in_url(line) {
            let detail = "An address here holds a password".to_string();
            found.push((SecurityKind::UrlPassword, index + 1, detail));
        }
        if found.len() > MAX_FINDINGS {
            break;
        }
    }
    found
}

fn look_at(root: &Path, file: &Path, repositories: &mut Repositories, scan: &mut SecurityScan) {
    let env_file = file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_env_file);
    let mut tracked = None;
    if env_file {
        let has = repositories.tracked(file);
        tracked = Some(has);
        let exposed = !has
            && repositories
                .of(file)
                .is_some_and(|repository| repository.ignores_file(file) == Some(false));
        let found = if has {
            Some((
                SecurityKind::EnvTracked,
                "Git keeps this environment file, so its values are in the history",
            ))
        } else {
            exposed.then_some((
                SecurityKind::EnvExposed,
                "Git does not ignore this environment file, so it can be committed by mistake",
            ))
        };
        if let Some((kind, detail)) = found {
            scan.findings.push(SecurityFinding {
                kind,
                path: relative(root, file),
                line: None,
                detail: detail.to_string(),
                tracked: has,
            });
        }
        // An environment file Git does not have is where keys belong.
        if !has {
            return;
        }
    }
    let Some(text) = text_of(file) else {
        scan.skipped += usize::from(missed(file));
        return;
    };
    scan.scanned += 1;
    let found = in_text(&text);
    if found.is_empty() {
        return;
    }
    let tracked = tracked.unwrap_or_else(|| repositories.tracked(file));
    for (kind, line, detail) in found {
        scan.findings.push(SecurityFinding {
            kind,
            path: relative(root, file),
            line: Some(line),
            detail,
            tracked,
        });
    }
}

pub fn security_scan(root: &Path) -> Result<SecurityScan, CatalogError> {
    let root = canonical_directory(root)?;
    let started = Instant::now();
    let mut scan = SecurityScan::default();
    let mut repositories = Repositories::default();
    let mut waiting = vec![(root.clone(), 0)];
    let mut seen = 0;
    'walk: while let Some((folder, depth)) = waiting.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            // A folder that cannot be read was not checked.
            scan.truncated = true;
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        let in_project = has_manifest(&folder);
        for entry in entries {
            seen += 1;
            if seen > MAX_FILES * 5
                || scan.scanned >= MAX_FILES
                || scan.findings.len() >= MAX_FINDINGS
                || started.elapsed() > MAX_TIME
            {
                scan.truncated = true;
                break 'walk;
            }
            // Does not follow links.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                // Credential folders are left out of copies, but are searched.
                let skipped = !matches!(name.as_ref(), ".aws" | ".ssh" | ".kube" | ".gnupg")
                    && generated_folder(&name, in_project)
                    || crate::is_regular_file(&path.join("pyvenv.cfg"));
                if !skipped && depth < MAX_DEPTH {
                    waiting.push((path, depth + 1));
                } else if !skipped {
                    scan.truncated = true;
                }
            } else if kind.is_file() {
                look_at(&root, &path, &mut repositories, &mut scan);
            }
        }
    }
    scan.truncated |= scan.findings.len() > MAX_FINDINGS;
    scan.findings.truncate(MAX_FINDINGS);
    scan.findings
        .sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Ok(scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_are_not_reported() {
        for line in [
            "postgres://user:password@localhost/db",
            "redis://:${REDIS_PASSWORD}@cache",
            "postgres://app:{password}@db:5432",
            "mysql://root:root@127.0.0.1",
            "https://user:s3cretvalue@example.com",
            "http://localhost:8000/users/@me",
            "ssh://git@github.com/a/b.git",
        ] {
            assert!(!password_in_url(line), "{line}");
        }
        assert!(password_in_url(
            "DSN=postgres://app:Zq8vT2mLx@db.internal/x"
        ));
        assert!(password_in_url("amqp://svc:Zq8vT2mLx@localhost:5672"));
        for line in [
            "class=\"sk-circle-fade-dot1 sk-spinner-three-bounce\"",
            "AKIAIOSFODNN7EXAMPLE",
            "ghp_xxxxxxxxxxxxxxxxxxxxxxxx",
            "sk-your-api-key-goes-here-1234567890",
            "ASIAPACIFICSOUTHEAST",
            "eyJhbGciOiJIUzI1NiJ9",
        ] {
            assert_eq!(token_in(line), None, "{line}");
        }
        assert_eq!(token_in("k = 'AKIAQ7RZ2LMNB8XWC4DT'"), Some("AWS"));
        assert_eq!(
            token_in("ghp_9aZk3LmQ7pXr2TvB8nWc4DyF6hJs1GuE0oIt"),
            Some("GitHub")
        );
    }

    #[test]
    fn mentions_of_keys_are_not_keys() {
        let mention = [
            "let begins = line.contains(\"-----BEGIN RSA PRIVATE KEY-----\");",
            "let hidden = in_key || begins;",
        ];
        assert!(!private_key_at(&mention, 0));
        for name in [".env", ".env.local", ".env.production"] {
            assert!(is_env_file(name), "{name}");
        }
        for name in [".env.example", ".env.local.sample", ".env.d.ts", ".envrc"] {
            assert!(!is_env_file(name), "{name}");
        }
    }
}
