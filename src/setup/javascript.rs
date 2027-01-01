//! Suggestions from a package.json dev script.

use super::*;

/// The development servers whose default port is known.
fn dev_server<'a>(words: &[&'a str]) -> Option<&'a str> {
    words
        .iter()
        .copied()
        .find(|word| ["vite", "next", "nuxt", "react-scripts", "ng", "astro"].contains(word))
}

/// What those tools also do without serving anything.
const NOT_SERVING: [&str; 12] = [
    "build",
    "check",
    "export",
    "generate",
    "info",
    "lint",
    "optimize",
    "prepare",
    "sync",
    "telemetry",
    "test",
    "typegen",
];

/// The one command of a script that starts a development server, as `tsc && vite`
/// and `node api.js & next dev` are each two. `None` when there is not just one.
fn server_command<'a>(words: &'a [&'a str]) -> Option<&'a [&'a str]> {
    let mut serving = words
        .split(|word| ["&&", "||", "&", ";", "|"].contains(word))
        .filter(|command| {
            dev_server(command).is_some() && !command.iter().any(|word| NOT_SERVING.contains(word))
        });
    serving.next().filter(|_| serving.next().is_none())
}

/// The port a command line states: `Some(None)` when it states one that is only
/// known as it runs. A wrong port is worse than none, because a service that
/// does not answer on its port in time is stopped.
fn stated_port(words: &[&str]) -> Option<Option<u16>> {
    let command = server_command(words).unwrap_or(words);
    let option = command.iter().enumerate().find_map(|(index, word)| {
        let word = word.trim_matches(['"', '\'']);
        let next = command
            .get(index + 1)
            .map(|next| next.trim_matches(['"', '\'']));
        if let Some(value) = word.strip_prefix("--port=") {
            return Some(value.parse().ok());
        }
        if word == "--port" {
            return Some(next.and_then(|value| value.parse().ok()));
        }
        // `-p` means other things to other tools, as in `tsc -p tsconfig.json`.
        let value = word.strip_prefix("-p")?;
        let value = match value.strip_prefix('=').unwrap_or(value) {
            "" => next?,
            value => value,
        };
        if value.starts_with(['$', '%']) {
            return Some(None);
        }
        value.parse().ok().map(Some)
    });
    // An option wins over the environment.
    option.or_else(|| {
        let value = |word: &&str| word.strip_prefix("PORT=").map(str::to_string);
        let exported = words
            .windows(2)
            .filter(|pair| ["export", "set"].contains(&pair[0]))
            .find_map(|pair| value(&pair[1]));
        let value = command.iter().find_map(value).or(exported)?;
        // Only these are known to read it.
        let reads = matches!(dev_server(command), Some("next" | "nuxt" | "react-scripts"));
        Some(value.trim_end_matches(';').parse().ok().filter(|_| reads))
    })
}

/// The port a dev command will listen on: stated on the command line, or the
/// framework's default.
pub(super) fn script_port(script: &str) -> Option<u16> {
    let words: Vec<&str> = script.split_whitespace().collect();
    let port = stated_port(&words).unwrap_or_else(|| default_port(&words));
    port.filter(|port| *port != 0)
}

fn default_port(words: &[&str]) -> Option<u16> {
    let words = server_command(words)?;
    match dev_server(words)? {
        "vite" if words.contains(&"preview") => Some(4173),
        "vite" => Some(5173),
        "ng" => Some(4200),
        "astro" => Some(4321),
        _ => Some(3000),
    }
}

/// The package.json script that starts development, as (name, body).
pub(super) fn dev_script(directory: &Path) -> Option<(String, String)> {
    let declared = package_scripts(directory);
    ["dev", "start", "serve"].into_iter().find_map(|wanted| {
        declared
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(name, body)| (name.clone(), body.clone()))
    })
}

/// The first of these files that is there.
fn first_text(directory: &Path, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| text(directory, name))
}

/// A JavaScript config without its comments, and without what its strings say.
/// `None` when it does not add up, as a pattern such as `/['"]/` is not followed.
fn code_only(config: &str) -> Option<String> {
    let mut code = String::new();
    let mut rest = config;
    while let Some(c) = rest.chars().next() {
        let skipped = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/")? + 2
        } else if matches!(c, '"' | '\'' | '`') {
            let mut escaped = false;
            let end = rest[1..].find(|next| {
                let ends = next == c && !escaped;
                escaped = next == '\\' && !escaped;
                ends
            });
            let end = end? + 2;
            if c != '`' && rest[..end].contains('\n') {
                return None;
            }
            // A quoted key is still a key.
            if rest[end..].trim_start().starts_with(':') {
                code.push_str(rest[1..end].trim_end_matches(c));
            } else {
                code.push_str("\"\"");
            }
            end
        } else {
            code.push(c);
            c.len_utf8()
        };
        rest = &rest[skipped..];
    }
    let mut open = Vec::new();
    for c in code.chars() {
        match c {
            '{' => open.push('}'),
            '[' => open.push(']'),
            '(' => open.push(')'),
            '}' | ']' | ')' if open.pop() != Some(c) => return None,
            _ => {}
        }
    }
    open.is_empty().then_some(code)
}

/// Each place where `key` is a key or a shorthand for one: how deep it is, and
/// what follows its colon.
fn keys<'a>(code: &'a str, key: &str) -> Vec<(usize, Option<&'a str>)> {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
    let (mut depth, mut read, mut found) = (0_usize, 0, Vec::new());
    for (at, _) in code.match_indices(key) {
        for c in code[read..at].chars() {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        read = at;
        let after = &code[at + key.len()..];
        if code[..at].ends_with(part) || after.starts_with(part) {
            continue;
        }
        let after = after.trim_start();
        match after.strip_prefix(':') {
            Some(value) => found.push((depth, Some(value.trim_start()))),
            None if after.is_empty() || after.starts_with([',', '}']) => found.push((depth, None)),
            None => {}
        }
    }
    found
}

/// What is between the brace `text` begins with and the one that closes it.
fn braced(text: &str) -> Option<&str> {
    let text = text.strip_prefix('{')?;
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        match c {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' if depth == 0 => return Some(&text[..at]),
            '}' | ']' | ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The port a config file gives the server it describes under `section`. `None`
/// when it gives none, and `Some(None)` when what it gives cannot be told from
/// reading it. Another `port` in the file belongs to something else.
fn configured_port(config: &str, section: &str) -> Option<Option<u16>> {
    let Some(code) = code_only(config) else {
        return config.contains("port").then_some(None);
    };
    // The outermost is the framework's own: Nuxt and Astro also hold Vite's.
    let Some((_, value)) = keys(&code, section)
        .into_iter()
        .min_by_key(|(depth, _)| *depth)
    else {
        return (!keys(&code, "port").is_empty()).then_some(None);
    };
    let Some(body) = value.and_then(braced) else {
        return Some(None);
    };
    let port = keys(body, "port")
        .into_iter()
        .find(|(depth, _)| *depth == 0);
    match port {
        Some((_, value)) => Some(value.and_then(|value| {
            let end = value
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(value.len());
            let whole =
                value[end..].trim_start().starts_with([',', '}']) || value[end..].trim().is_empty();
            value[..end].parse().ok().filter(|_| whole)
        })),
        None => body.contains("...").then_some(None),
    }
}

/// What `angular.json` says, or the default. `None` unless it is the only answer.
fn angular_port(directory: &Path) -> Option<u16> {
    let Some(config) = text(directory, "angular.json") else {
        return Some(4200);
    };
    if !config.contains("\"port\"") {
        return Some(4200);
    }
    let config: serde_json::Value = serde_json::from_str(&config).ok()?;
    let mut projects = config["projects"].as_object()?.values();
    let (project, None) = (projects.next()?, projects.next()) else {
        return None;
    };
    project["architect"]["serve"]["options"]["port"]
        .as_u64()?
        .try_into()
        .ok()
}

/// The port for a dev script run in `directory`: as the command states it, as the
/// framework's config writes it, or the default when neither names one.
pub(super) fn dev_port(directory: &Path, script: &str) -> Option<u16> {
    let words: Vec<&str> = script.split_whitespace().collect();
    if let Some(stated) = stated_port(&words) {
        return stated.filter(|port| *port != 0);
    }
    let command = server_command(&words)?;
    let server = dev_server(command)?;
    // Another folder or another config file is not looked for.
    let after = command.iter().skip_while(|word| **word != server).nth(1);
    let elsewhere = words.contains(&"cd")
        || command
            .iter()
            .any(|word| *word == "-c" || word.starts_with("--config"))
        || (server == "vite"
            && after.is_some_and(|word| {
                !word.starts_with('-') && !["dev", "serve", "preview"].contains(word)
            }));
    // These two also read a port from here. What it is stays unread.
    let named = ["nuxt", "react-scripts"].contains(&server)
        && [
            ".env",
            ".env.local",
            ".env.development",
            ".env.development.local",
        ]
        .iter()
        .filter_map(|name| text(directory, name))
        .any(|env| {
            env.lines()
                .any(|line| line.trim_start().starts_with("PORT"))
        });
    if elsewhere || named {
        return None;
    }
    let (files, section): (&[&str], &str) = match server {
        "vite" => (
            &[
                "vite.config.ts",
                "vite.config.js",
                "vite.config.mts",
                "vite.config.mjs",
                "vite.config.cts",
                "vite.config.cjs",
            ],
            if command.contains(&"preview") {
                "preview"
            } else {
                "server"
            },
        ),
        "astro" => (
            &["astro.config.mjs", "astro.config.ts", "astro.config.js"],
            "server",
        ),
        "nuxt" => (
            &["nuxt.config.ts", "nuxt.config.js", "nuxt.config.mjs"],
            "devServer",
        ),
        "ng" => return angular_port(directory),
        _ => (&[], ""),
    };
    first_text(directory, files)
        .and_then(|config| configured_port(&config, section))
        .unwrap_or_else(|| default_port(&words))
        .filter(|port| *port != 0)
}

pub(super) fn javascript_service(directory: &Path, id: &str) -> Option<ServiceSpec> {
    let (name, body) = dev_script(directory)?;
    let vite = body.split_whitespace().any(|word| word == "vite");
    let id = if vite && id == "web" { "vite" } else { id };
    Some(process(
        id,
        directory,
        &package_manager(directory),
        &["run", &name],
        dev_port(directory, &body),
    ))
}
