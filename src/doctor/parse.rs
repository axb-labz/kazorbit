//! Reading variable names and published ports out of project files.

use super::*;

pub(super) fn collect_required_env_names(root: &Path) -> Vec<String> {
    crate::ENV_TEMPLATES
        .iter()
        .chain(crate::COMPOSE_FILES.iter())
        .filter_map(|name| safe_manifest_text(&root.join(name)))
        .flat_map(|text| extract_env_names(&text))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn extract_env_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        // `KEY=value`, `export KEY=value`, `- KEY=value`, `- KEY`.
        let item = trimmed
            .strip_prefix('-')
            .map(|rest| rest.trim().trim_matches(['\'', '"']));
        let candidate = item.unwrap_or(trimmed);
        let candidate = candidate.strip_prefix("export ").unwrap_or(candidate);
        match candidate.split_once('=') {
            Some((name, _)) if valid_env_name(name.trim()) => {
                names.insert(name.trim().to_string());
            }
            None if item.is_some() && valid_env_name(candidate) => {
                names.insert(candidate.to_string());
            }
            _ => {}
        }
        // `${KEY}` and `${KEY:-default}`.
        for reference in trimmed.split("${").skip(1) {
            let name: String = reference
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if valid_env_name(&name) && reference.contains('}') {
                names.insert(name);
            }
        }
    }
    names
}

pub(crate) fn valid_env_name(value: &str) -> bool {
    let mut characters = value.chars();
    characters
        .next()
        .is_some_and(|character| character == '_' || character.is_ascii_uppercase())
        && characters.all(|character| {
            character == '_' || character.is_ascii_uppercase() || character.is_ascii_digit()
        })
}

pub(super) fn collect_declared_ports(root: &Path, package: Option<&serde_json::Value>) -> Vec<u16> {
    let mut ports = BTreeSet::new();
    if let Some(scripts) = package
        .and_then(|value| value.get("scripts"))
        .and_then(serde_json::Value::as_object)
    {
        for script in scripts.values().filter_map(serde_json::Value::as_str) {
            flag_ports(script, &mut ports);
        }
    }
    for name in crate::COMPOSE_FILES {
        if let Some(text) = safe_manifest_text(&root.join(name)) {
            compose_ports(&text, &mut ports);
        }
    }
    for name in crate::ENV_TEMPLATES {
        if let Some(text) = safe_manifest_text(&root.join(name)) {
            for line in text.lines() {
                let Some((key, value)) = line.trim().split_once('=') else {
                    continue;
                };
                if matches!(
                    key.trim(),
                    "PORT" | "APP_PORT" | "SERVER_PORT" | "VITE_PORT"
                ) {
                    ports.extend(value.trim().trim_matches(['\'', '"']).parse::<u16>().ok());
                }
            }
        }
    }
    ports.remove(&0);
    ports.into_iter().collect()
}

/// `--port 3000`, `--port=3000` and `-p 3000`.
pub(super) fn flag_ports(script: &str, ports: &mut BTreeSet<u16>) {
    let words: Vec<&str> = script.split_whitespace().collect();
    for (index, word) in words.iter().enumerate() {
        let value = match word.split_once('=') {
            Some(("--port", value)) => Some(value),
            _ if matches!(*word, "--port" | "-p") => words.get(index + 1).copied(),
            _ => None,
        };
        ports.extend(value.and_then(|value| value.parse::<u16>().ok()));
    }
}

/// Replace `${VAR:-default}` with its default and drop other references.
pub(super) fn substitute_defaults(value: &str) -> String {
    let mut output = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            return output;
        };
        let body = &after[..end];
        if let Some(index) = body.find('-') {
            output.push_str(&body[index + 1..]);
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// The host port of one short-syntax mapping such as `127.0.0.1:8080:80/tcp`.
pub(super) fn published_port(mapping: &str) -> Option<u16> {
    let mapping = substitute_defaults(mapping.trim().trim_matches(['\'', '"']));
    let mapping = mapping.split('/').next()?;
    let parts: Vec<&str> = mapping.rsplit(':').collect();
    // A lone container port is published on a random host port.
    let host = parts.get(1)?;
    host.split('-').next()?.parse().ok()
}

pub(super) fn compose_ports(text: &str, ports: &mut BTreeSet<u16>) {
    let mut block: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if let Some(rest) = trimmed.strip_prefix("ports:") {
            let inline = rest.trim();
            if let Some(list) = inline.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                ports.extend(list.split(',').filter_map(published_port));
                block = None;
            } else {
                block = Some(indent);
            }
            continue;
        }
        let Some(start) = block else { continue };
        if indent < start || (indent == start && !trimmed.starts_with('-')) {
            block = None;
            continue;
        }
        let item = trimmed.strip_prefix('-').map(str::trim).unwrap_or(trimmed);
        if let Some(value) = item.strip_prefix("published:") {
            ports
                .extend(substitute_defaults(value.trim().trim_matches(['\'', '"'])).parse::<u16>());
        } else if !["target:", "protocol:", "mode:", "host_ip:", "name:"]
            .iter()
            .any(|key| item.starts_with(key))
        {
            // Drop a trailing comment before reading the mapping.
            let item = item.split(" #").next().unwrap_or(item);
            ports.extend(published_port(item));
        }
    }
}
