//! The read-only MCP server coding agents talk to over stdio. It opens the
//! catalog read-only, answers only about shared projects, and runs nothing.

use crate::{
    redact_lines, AgentAccess, Catalog, CatalogError, CleanupPlan, GitStatus, Project,
    ProjectDetail, ProjectDoctorReport, ReleaseReadinessReport, SortOrder, SupervisionStatus,
};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

mod inspect;
mod protocol;
mod server;
mod tools;
use inspect::*;
use protocol::*;
use tools::*;

const PROTOCOL_VERSION: &str = "2024-11-05";
const SCHEMA_VERSION: &str = "kazorbit.mcp.v1";
const MAX_LOG_LINES: usize = 100;
const MAX_LOG_LINE_CHARS: usize = 4096;

struct Server {
    catalog: Catalog,
    catalog_path: PathBuf,
    /// Narrows this connection to one of the shared projects.
    only: Option<String>,
    /// The name the client gave for itself, for the person's record.
    client: String,
    initialized: bool,
}

/// Also reached as `kazorbit mcp`, which is the only form that works from an AppImage.
pub fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    let options = Options::parse(args)?;
    if options.help {
        println!("{}", Options::help());
        return Ok(());
    }
    let catalog_path = crate::canonicalize(&options.catalog)
        .map_err(|error| format!("cannot resolve catalog path: {error}"))?;
    let catalog = Catalog::open_read_only(&catalog_path).map_err(|error| error.to_string())?;
    if options.list_projects {
        return list_catalog_projects(&catalog);
    }
    let server = Server {
        catalog,
        catalog_path,
        only: options.project_id,
        client: "An unnamed agent".into(),
        initialized: false,
    };
    server.serve()
}

/// Prints `id<TAB>name<TAB>folder` for every shared project, for the person
/// setting up a client. This is a command-line action and is not available over
/// MCP.
fn list_catalog_projects(catalog: &Catalog) -> Result<(), String> {
    let text = |error: CatalogError| error.to_string();
    let shared: HashSet<String> = if catalog.agent_access().map_err(text)?.enabled {
        catalog
            .agent_projects()
            .map_err(text)?
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    if shared.is_empty() {
        eprintln!("kazorbit-mcp: nothing is shared with agents; choose projects on the Agents page in Kazorbit");
    }
    let clean = |value: &str| value.replace(|c: char| c.is_control(), " ");
    let mut stdout = io::stdout().lock();
    for project in catalog
        .list_projects(None, None, SortOrder::Name)
        .map_err(text)?
    {
        if shared.contains(&project.id) {
            writeln!(
                stdout,
                "{}\t{}\t{}",
                project.id,
                clean(&project.name),
                clean(&project.root)
            )
            .map_err(|error| format!("stdout write failed: {error}"))?;
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Options {
    catalog: PathBuf,
    project_id: Option<String>,
    list_projects: bool,
    help: bool,
}

impl Options {
    fn parse<I>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = String>,
    {
        let mut catalog = None;
        let mut project_id = None;
        let mut help = false;
        let mut list_projects = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--catalog" => {
                    catalog = Some(
                        args.next()
                            .ok_or_else(|| "--catalog requires a path".to_string())?,
                    );
                }
                "--project-id" => {
                    project_id = Some(
                        args.next()
                            .ok_or_else(|| "--project-id requires an id".to_string())?,
                    );
                }
                "--list-projects" => list_projects = true,
                "--help" | "-h" => help = true,
                other => return Err(format!("unknown argument '{other}'\n\n{}", Self::help())),
            }
        }
        if help {
            return Ok(Self {
                catalog: PathBuf::new(),
                project_id: None,
                list_projects,
                help,
            });
        }
        Ok(Self {
            catalog: catalog
                .ok_or_else(|| "--catalog is required".to_string())?
                .into(),
            project_id,
            list_projects,
            help,
        })
    }

    fn help() -> String {
        let data = if cfg!(windows) {
            "%APPDATA%\\"
        } else if cfg!(target_os = "macos") {
            "~/Library/Application Support/"
        } else {
            "~/.local/share/"
        };
        format!("Usage: kazorbit-mcp --catalog PATH [--project-id PROJECT_ID]\n       kazorbit-mcp --catalog PATH --list-projects\n\nStarts a local, read-only MCP server over stdio. It answers only about the projects shared on the Agents page in Kazorbit, and --project-id narrows it to one of them. It never opens a network listener or installs a client.\n\n--list-projects prints each shared project's id, name and folder, then exits. The catalog is normally {data}com.abubunamay.kazorbit{}catalog.sqlite.", std::path::MAIN_SEPARATOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_redaction_removes_assignment_values_and_bounds_lines() {
        let lines = vec![
            "ordinary output".to_string(),
            "TOKEN=do-not-return next".to_string(),
            "x".repeat(10_000),
        ];
        let output = redact_and_bound_logs(&lines, 2);
        assert_eq!(output.len(), 2);
        // The newest lines are kept, so the first one is dropped.
        assert!(!output[0].contains("do-not-return"));
        assert!(output[0].contains("<redacted>"));
        assert!(output
            .iter()
            .all(|line| line.chars().count() <= MAX_LOG_LINE_CHARS));
    }
}
