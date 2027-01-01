//! The files a project names its versions in.

use super::range::Dialect;
use crate::{read_json, safe_manifest_text};
use std::path::Path;

pub(super) struct Wanted {
    pub(super) tool: &'static str,
    pub(super) range: String,
    pub(super) source: &'static str,
    pub(super) dialect: Dialect,
}

/// Lines that say something, without comments.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| !line.is_empty())
}

fn unquoted(value: &str) -> &str {
    let value = value.trim();
    match value.chars().next() {
        Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
        _ => value.split('#').next().unwrap_or_default().trim(),
    }
}

/// `key = value` in one section of a TOML file.
fn toml_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    text.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            inside = line.split('#').next().unwrap_or_default().trim() == section;
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (inside && name.trim() == key).then(|| unquoted(value))
    })
}

/// The `sdk` and `flutter` lines under `environment:` in a pubspec.
fn pubspec_environment(text: &str) -> Vec<(&'static str, String)> {
    let mut inside = false;
    let mut found = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            inside = line.split('#').next().unwrap_or_default().trim_end() == "environment:";
            continue;
        }
        let Some((key, value)) = line.trim().split_once(':').filter(|_| inside) else {
            continue;
        };
        let tool = match key {
            "sdk" => "Dart",
            "flutter" => "Flutter",
            _ => continue,
        };
        found.push((tool, unquoted(value).to_string()));
    }
    found
}

fn tool_versions_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "nodejs" | "node" => "Node",
        "php" => "PHP",
        "rust" => "Rust",
        "python" => "Python",
        "golang" | "go" => "Go",
        "ruby" => "Ruby",
        "bun" => "Bun",
        "deno" => "Deno",
        "flutter" => "Flutter",
        "dart" => "Dart",
        _ => return None,
    })
}

pub(super) fn requirements(folder: &Path) -> Vec<Wanted> {
    let mut found = Vec::new();
    let mut add = |tool, range: &str, source, dialect| {
        if !range.trim().is_empty() {
            found.push(Wanted {
                tool,
                range: range.trim().to_string(),
                source,
                dialect,
            });
        }
    };
    let read = |name: &str| safe_manifest_text(&folder.join(name));

    for source in [".nvmrc", ".node-version"] {
        if let Some(text) = read(source) {
            if let Some(line) = lines(&text).next() {
                add("Node", line, source, Dialect::Pinned);
            }
        }
    }
    if let Some(range) = read_json(&folder.join("package.json"))
        .as_ref()
        .and_then(|package| package.get("engines")?.get("node")?.as_str())
    {
        add("Node", range, "package.json", Dialect::Npm);
    }
    if let Some(text) = read(".tool-versions") {
        for line in lines(&text) {
            let (name, versions) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if let Some(tool) = tool_versions_name(name) {
                // Flutter's are written `3.19.0-stable`.
                let versions: Vec<&str> = versions
                    .split_whitespace()
                    .map(|version| version.strip_suffix("-stable").unwrap_or(version))
                    .collect();
                add(tool, &versions.join(" "), ".tool-versions", Dialect::Pinned);
            }
        }
    }
    if let Some(range) = read_json(&folder.join("composer.json"))
        .as_ref()
        .and_then(|composer| composer.get("require")?.get("php")?.as_str())
    {
        add("PHP", range, "composer.json", Dialect::Composer);
    }
    if let Some(text) = read("Cargo.toml") {
        let version = toml_value(&text, "[package]", "rust-version")
            .or_else(|| toml_value(&text, "[workspace.package]", "rust-version"));
        if let Some(version) = version {
            add("Rust", version, "Cargo.toml", Dialect::Minimum);
        }
    }
    for source in ["rust-toolchain", "rust-toolchain.toml"] {
        if let Some(text) = read(source) {
            // The older file may hold just the channel's name.
            let channel = toml_value(&text, "[toolchain]", "channel").or_else(|| {
                (source == "rust-toolchain" && !text.contains('['))
                    .then(|| lines(&text).next())
                    .flatten()
            });
            if let Some(channel) = channel {
                add("Rust", channel, source, Dialect::Pinned);
            }
        }
    }
    if let Some(text) = read(".python-version") {
        let versions: Vec<&str> = lines(&text).collect();
        add(
            "Python",
            &versions.join(" "),
            ".python-version",
            Dialect::Pinned,
        );
    }
    if let Some(text) = read("pyproject.toml") {
        if let Some(range) = toml_value(&text, "[project]", "requires-python") {
            add("Python", range, "pyproject.toml", Dialect::Python);
        }
    }
    if let Some(text) = read("go.mod") {
        if let Some(version) = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("go "))
        {
            let version = version.split("//").next().unwrap_or_default();
            add("Go", version, "go.mod", Dialect::Minimum);
        }
    }
    if let Some(text) = read("pubspec.yaml") {
        for (tool, range) in pubspec_environment(&text) {
            add(tool, &range, "pubspec.yaml", Dialect::Pub);
        }
    }
    found
}
