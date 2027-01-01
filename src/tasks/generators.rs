//! The official generators a new project can be made with.

use super::*;

pub(super) struct Template {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    pub(super) note: &'static str,
    pub(super) program: &'static str,
    /// `{name}` stands for the project's folder name.
    pub(super) args: &'static [&'static str],
    pub(super) underscores: bool,
}

pub(super) const GENERATORS: &[Template] = &[
    Template {
        id: "react",
        title: "React",
        note: "Vite with TypeScript",
        program: "npm",
        args: &[
            "create",
            "--yes",
            "vite@latest",
            "{name}",
            "--",
            "--template",
            "react-ts",
            "--no-interactive",
        ],
        underscores: false,
    },
    Template {
        id: "vue",
        title: "Vue",
        note: "Vite with TypeScript",
        program: "npm",
        args: &[
            "create",
            "--yes",
            "vite@latest",
            "{name}",
            "--",
            "--template",
            "vue-ts",
            "--no-interactive",
        ],
        underscores: false,
    },
    Template {
        id: "next",
        title: "Next.js",
        note: "App Router, TypeScript and Tailwind",
        program: "npm",
        args: &[
            "create",
            "--yes",
            "next-app@latest",
            "{name}",
            "--",
            "--yes",
        ],
        underscores: false,
    },
    Template {
        id: "laravel",
        title: "Laravel",
        note: "A new application with Composer",
        program: "composer",
        args: &[
            "create-project",
            "laravel/laravel",
            "{name}",
            "--no-interaction",
        ],
        underscores: false,
    },
    Template {
        id: "rust",
        title: "Rust",
        note: "A binary crate with Cargo",
        program: "cargo",
        args: &["new", "{name}"],
        underscores: false,
    },
    Template {
        id: "flutter",
        title: "Flutter",
        note: "A new app for phones and desktop",
        program: "flutter",
        args: &["create", "{name}"],
        underscores: true,
    },
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Generator {
    pub id: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    /// The command with `name` standing where the folder name goes.
    pub command: String,
    pub tool: &'static str,
    pub available: bool,
    /// The tool takes no hyphens, so they become underscores.
    pub underscores: bool,
}

pub fn generators() -> Vec<Generator> {
    GENERATORS
        .iter()
        .map(|g| Generator {
            id: g.id,
            title: g.title,
            note: g.note,
            command: std::iter::once(g.program)
                .chain(g.args.iter().copied())
                .collect::<Vec<_>>()
                .join(" ")
                .replace("{name}", "name"),
            tool: g.program,
            available: env::find_on_path(g.program).is_some(),
            underscores: g.underscores,
        })
        .collect()
}

/// A folder name every ecosystem accepts.
pub(crate) fn new_project_target(parent: &Path, name: &str) -> Result<PathBuf, CatalogError> {
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if name.len() > 60
        || !name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        || !name.chars().all(fine)
    {
        return Err(invalid(
            "use a short name of lower case letters, digits, hyphens and underscores",
        ));
    }
    let target = canonical_directory(parent)?.join(name);
    if target.symlink_metadata().is_ok() {
        return Err(invalid(format!("'{name}' already exists in that folder")));
    }
    Ok(target)
}
