//! Hide what looks like a secret before text leaves Kazorbit: to a connected
//! agent, the clipboard or a file. It recognises common shapes; it cannot
//! promise to recognise every secret.

const HIDDEN: &str = "<redacted>";

/// A name containing one of these holds a secret.
const NAMES: &[&str] = &[
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "API-KEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
    "PRIVATEKEY",
    "ACCESSKEY",
    "APPKEY",
    "APP_KEY",
    "CREDENTIAL",
    "AUTHORIZATION",
    "COOKIE",
];

/// Endings that mark an environment-style name (all capitals) as a secret.
const ENDINGS: &[&str] = &["_PASS", "_PWD", "_KEY"];

/// Keys that services hand out, told apart by how they begin.
pub(crate) const PREFIXES: &[&str] = &[
    "sk-",
    "sk_live_",
    "rk_live_",
    "sk_test_",
    "rk_test_",
    "hf_",
    "ASIA",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "AKIA",
    "AIza",
    "eyJ",
];

/// One line without control characters or terminal colour codes, and with
/// secret-looking values replaced.
pub fn redact_line(line: &str) -> String {
    let plain = plain(line);
    let hidden = hide_url_credentials(&plain);
    let hidden = hide_named_values(&hidden);
    let hidden = hide_options(&hidden);
    hide_known_keys(&hidden)
}

/// Lines of output, where a private key printed over several of them is hidden
/// whole.
pub fn redact_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut in_key = false;
    lines
        .into_iter()
        .map(|line| {
            let begins = line.contains("-----BEGIN") && line.contains("PRIVATE KEY");
            let ends = line.contains("-----END");
            let hidden = in_key || begins;
            in_key = hidden && !ends;
            if hidden {
                HIDDEN.to_string()
            } else {
                redact_line(line)
            }
        })
        .collect()
}

/// Every string of a document that leaves Kazorbit: values under a secret name,
/// the word after a secret option, and anything that looks like a secret itself.
pub fn redact_value(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        // Line by line, so a file or a report arrives as it is written.
        Value::String(text) if text.contains('\n') => {
            *text = redact_lines(text.split('\n')).join("\n");
        }
        Value::String(text) => *text = redact_line(text),
        Value::Array(items) => {
            if items.iter().all(Value::is_string) && !items.is_empty() {
                let lines: Vec<String> = redact_lines(items.iter().filter_map(Value::as_str));
                let mut secret = false;
                for (item, line) in items.iter_mut().zip(lines) {
                    let option = item.as_str().is_some_and(|text| {
                        text.starts_with('-') && !text.contains('=') && names_a_secret(text)
                    });
                    *item = Value::String(if secret { HIDDEN.to_string() } else { line });
                    secret = option;
                }
            } else {
                items.iter_mut().for_each(redact_value);
            }
        }
        Value::Object(fields) => {
            for (name, field) in fields {
                match field {
                    Value::String(text) if names_a_secret(name) && !text.is_empty() => {
                        *text = HIDDEN.to_string();
                    }
                    _ => redact_value(field),
                }
            }
        }
        _ => {}
    }
}

/// Drop terminal escape sequences and other control characters.
fn plain(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            if characters.next_if_eq(&'[').is_some() {
                for next in characters.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
        } else if !character.is_control() || character == '\t' {
            output.push(character);
        }
    }
    output
}

/// `scheme://user:password@host` keeps only the host.
fn hide_url_credentials(line: &str) -> String {
    let mut output = String::new();
    let mut rest = line;
    // Where the word being read ends and its last `@` is, counted from the end of
    // the line, so that a long word is searched once and not at every `://`.
    let mut word = (usize::MAX, None);
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        output.push_str(before);
        if word.0 > after.len() {
            let end = after
                .find(|c: char| c == '"' || c == '\'' || c.is_whitespace())
                .unwrap_or(after.len());
            let sign = after[..end].rfind('@');
            word = (after.len() - end, sign.map(|sign| after.len() - sign));
        }
        let token = after.len() - word.0;
        // A password may hold a slash, but `host:8000/path` is not a password.
        let end = match after[..token].find('/') {
            Some(slash)
                if !after[..slash].split_once(':').is_some_and(|(_, rest)| {
                    !rest.contains('@') && rest.parse::<u16>().is_err()
                }) && !after[..slash].contains('@') =>
            {
                slash
            }
            _ => token,
        };
        let sign = if end == token {
            word.1
                .filter(|sign| *sign <= after.len())
                .map(|sign| after.len() - sign)
        } else {
            after[..end].rfind('@')
        };
        match sign {
            // A bare user name, as in `ssh://git@host`, is not a secret.
            Some(sign) if after[..sign].contains(':') => {
                output.push_str(HIDDEN);
                rest = &after[sign..];
            }
            _ => rest = after,
        }
    }
    output.push_str(rest);
    output
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

pub(crate) fn names_a_secret(word: &str) -> bool {
    let capitals = !word.chars().any(|c| c.is_ascii_lowercase());
    if capitals && ENDINGS.iter().any(|end| word.ends_with(end)) {
        return true;
    }
    let word = word.to_ascii_uppercase();
    NAMES.iter().any(|name| word.contains(name))
}

/// Names that are likely enough to matter for a variable handed to a service,
/// beyond those above: its value is hidden from that service's output, where
/// hiding too much costs little.
const VARIABLE_NAMES: &[&str] = &["KEY", "DSN", "DATABASE_URL", "AUTH"];

pub(crate) fn sensitive_variable(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    names_a_secret(&upper) || VARIABLE_NAMES.iter().any(|part| upper.contains(part))
}

/// `NAME=value`, `"name": "value"`, `Authorization: ...` and `--password value`.
fn hide_named_values(line: &str) -> String {
    let mut output = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['=', ':', ' ']) {
        let (before, after) = rest.split_at(at);
        output.push_str(before);
        let separator = &after[..1];
        output.push_str(separator);
        rest = &after[1..];
        // Nothing is trimmed before a space, which keeps a long run of them quick.
        let written = &output[..output.len() - 1];
        let written = if separator == " " {
            written.trim_end_matches(['"', '\''])
        } else {
            written.trim_end_matches(['"', '\'', ' '])
        };
        let start = written.rfind(|c| !is_name(c)).map_or(0, |i| {
            i + written[i..].chars().next().map_or(1, char::len_utf8)
        });
        let word = written[start..].to_string();
        // A space only separates a value from a command-line option.
        if !names_a_secret(&word) || (separator == " " && !word.starts_with("--")) {
            continue;
        }
        // `>` covers the `name => value` of PHP and Ruby dumps.
        let value = match rest.strip_prefix('>') {
            Some(arrow) if separator == "=" => arrow.trim_start_matches([' ', '"', '\'']),
            _ => rest.trim_start_matches([' ', '"', '\'']),
        };
        output.push_str(&rest[..rest.len() - value.len()]);
        let quoted = rest[..rest.len() - value.len()].contains(['"', '\'']);
        let upper = word.to_ascii_uppercase();
        // A quoted value, and a whole header, run to the closing quote.
        let header = upper.contains("AUTHORIZATION") || upper.contains("COOKIE");
        let end = if header || quoted {
            closing_quote(value)
        } else {
            value.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '"' | '\''))
        }
        .unwrap_or(value.len());
        // The scheme is not the secret; what follows it is.
        let end = ["Bearer ", "Basic "]
            .iter()
            .find(|scheme| !header && !quoted && value.starts_with(*scheme))
            .map_or(end, |scheme| {
                let token = &value[scheme.len()..];
                scheme.len() + token.find(char::is_whitespace).unwrap_or(token.len())
            });
        if end > 0 && !value.starts_with(HIDDEN) {
            output.push_str(HIDDEN);
            rest = &value[end..];
        } else {
            rest = value;
        }
    }
    output.push_str(rest);
    output
}

/// The first quote that is not escaped.
fn closing_quote(value: &str) -> Option<usize> {
    let mut escaped = false;
    value.char_indices().find_map(|(at, c)| {
        let closes = !escaped && matches!(c, '"' | '\'');
        escaped = !escaped && c == '\\';
        closes.then_some(at)
    })
}

/// `Bearer abc…` on its own, `?key=…`, `curl -u user:password` and `mysql -p…`.
fn hide_options(line: &str) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Program {
        Other,
        Curl,
        Mysql,
    }
    let mut program = Program::Other;
    let mut previous = "";
    // Set while inside a quoted value that is being hidden.
    let mut quote = None;
    let mut output = String::with_capacity(line.len());
    for piece in line.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end_matches(char::is_whitespace);
        let space = &piece[word.len()..];
        if let Some(open) = quote {
            if let Some(end) = word.find(open) {
                quote = None;
                output.push_str(&word[end + 1..]);
                output.push_str(space);
            }
            continue;
        }
        if word.is_empty() {
            output.push_str(space);
            continue;
        }
        let before = std::mem::replace(&mut previous, word);
        // How much of the word names an option, before its secret value.
        let secret_from = match program {
            Program::Curl if matches!(before, "-u" | "--user") => Some(0),
            Program::Curl if word.starts_with("--user=") => Some("--user=".len()),
            Program::Curl if word.starts_with("-u") && word.contains(':') => Some(2),
            Program::Mysql if word.len() > 2 && word.starts_with("-p") => Some(2),
            _ => None,
        };
        if let Some(from) = secret_from {
            let value = &word[from..];
            let opened = value.chars().next().filter(|c| matches!(c, '"' | '\''));
            // `-u 1000:1000` is a user and group, which is not a secret.
            let ids = value.chars().all(|c| c.is_ascii_digit() || c == ':');
            if !ids && !value.starts_with(HIDDEN) {
                output.push_str(&word[..from]);
                output.push_str(HIDDEN);
                quote = opened.filter(|open| !value[1..].contains(*open));
                // An open quote takes its space from where it closes.
                if quote.is_none() {
                    output.push_str(space);
                }
                continue;
            }
        }
        if matches!(word, "|" | "||" | "&&" | ";") {
            program = Program::Other;
        } else if !before.starts_with('-') {
            // `-name mysql` names something; it does not run it.
            match word.rsplit('/').next() {
                Some("curl") => program = Program::Curl,
                Some("mysql" | "mysqldump" | "mysqladmin" | "mariadb") => program = Program::Mysql,
                _ => {}
            }
        }
        if before.ends_with("Bearer") {
            let token = word.trim_end_matches([',', '.', ';', ':', '"', '\'', '}', ']', ')']);
            let secret = token.len() >= 16
                && token.chars().any(|c| c.is_ascii_digit())
                && token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._~+/=".contains(c));
            if secret {
                output.push_str(HIDDEN);
                output.push_str(&word[token.len()..]);
                output.push_str(space);
                continue;
            }
        }
        output.push_str(&hide_query_keys(word));
        output.push_str(space);
    }
    output
}

/// `?key=…` and `&sig=…` in an address.
fn hide_query_keys(word: &str) -> String {
    let mut output = word.to_string();
    for name in ["key=", "sig=", "signature="] {
        for lead in ['?', '&'] {
            let marker = format!("{lead}{name}");
            let mut from = 0;
            while let Some(at) = output[from..].find(&marker) {
                let start = from + at + marker.len();
                let end = output[start..]
                    .find(['&', '#', '"', '\''])
                    .map_or(output.len(), |end| start + end);
                if end - start >= 8 {
                    output.replace_range(start..end, HIDDEN);
                }
                from = start;
            }
        }
    }
    output
}

fn hide_known_keys(line: &str) -> String {
    let is_key = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let mut output = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        let start = rest.find(is_key).unwrap_or(rest.len());
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !is_key(c)).unwrap_or(rest.len());
        let word = &rest[..end];
        // Words begin like these two as well, as in `sk-learn-experiments`.
        let common = word.starts_with("sk-") || word.starts_with("hf_");
        let key = word.get(3..).unwrap_or_default();
        let has = |test: fn(&char) -> bool| key.chars().any(|c| test(&c));
        let random = !common
            || has(char::is_ascii_digit)
            || (has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase))
            || (key.len() >= 20 && !key.contains(['-', '_', '.']));
        let secret = word.len() >= 16 && random && PREFIXES.iter().any(|p| word.starts_with(p))
            // npm's tokens; its own settings also start with `npm_`.
            || word.strip_prefix("npm_").is_some_and(|rest| {
                rest.len() >= 30 && rest.chars().all(|c| c.is_ascii_alphanumeric())
            });
        output.push_str(if secret { HIDDEN } else { word });
        rest = &rest[end..];
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_hidden_in_the_shapes_they_are_usually_printed() {
        for (line, hidden) in [
            ("API_KEY=abc123 next", "API_KEY=<redacted> next"),
            (
                "db_password: hunter2, retrying",
                "db_password: <redacted>, retrying",
            ),
            (
                r#"{"client_secret": "a b c"}"#,
                r#"{"client_secret": "<redacted>"}"#,
            ),
            ("Authorization: Bearer abc.def", "Authorization: <redacted>"),
            (
                "run --password hunter2 --port 1",
                "run --password <redacted> --port 1",
            ),
            (
                "postgres://app:pw@localhost/db",
                "postgres://<redacted>@localhost/db",
            ),
            ("using ghp_0123456789abcdefghij", "using <redacted>"),
            (
                r#""password" => "hunter2secret""#,
                r#""password" => "<redacted>""#,
            ),
            ("token: Bearer abc.def ok", "token: <redacted> ok"),
            (
                "DB_PASS=abc JWT_KEY=def",
                "DB_PASS=<redacted> JWT_KEY=<redacted>",
            ),
            ("redis://app:pa/ss@cache/0", "redis://<redacted>@cache/0"),
            ("npm_abcdefghijklmnopqrstuvwxyz0123456789", "<redacted>"),
            ("sent Bearer abc123def456ghi789", "sent Bearer <redacted>"),
            ("use hf_AbCdEfGhIjKlMnOpQrStUvWxYz", "use <redacted>"),
            ("use sk-abcdefghijklmnopqrstuvwxyz", "use <redacted>"),
            (
                "GET /v1?key=abc123def456&page=2",
                "GET /v1?key=<redacted>&page=2",
            ),
            (
                "curl -u admin:hunter2 http://x",
                "curl -u <redacted> http://x",
            ),
            (
                "mysql -u root -phunter2 db",
                "mysql -u root -p<redacted> db",
            ),
            (r#"API_KEY="abc\"def" ok"#, r#"API_KEY="<redacted>" ok"#),
            ("curl -u 'admin:my secret pass' x", "curl -u <redacted> x"),
            ("mysql -p'pa ss word' db", "mysql -p<redacted> db"),
            ("curl -uadmin:hunter2", "curl -u<redacted>"),
            ("curl --user=admin:hunter2", "curl --user=<redacted>"),
            (
                "/usr/bin/curl -u  admin:hunter2",
                "/usr/bin/curl -u  <redacted>",
            ),
            (
                r#"{"h":"Bearer abc123def456ghi789"}"#,
                r#"{"h":"Bearer <redacted>"}"#,
            ),
            (
                "sent Bearer\tabc123def456ghi789, retrying",
                "sent Bearer\t<redacted>, retrying",
            ),
        ] {
            assert_eq!(redact_line(line), hidden, "{line}");
        }
    }

    #[test]
    fn ordinary_output_is_left_alone() {
        for line in [
            "password authentication failed for user app",
            "listening on http://localhost:8000/",
            "ssh://git@example.invalid/repo.git",
            "error: port 5173 is already in use",
            "PWD=/home/someone/code",
            "primary_key: id",
            "the Bearer authentication scheme",
            "GET /users?sort_key=created_at",
            "ssh -p2222 host",
            "docker run -p3306:3306 mysql",
            "find . -name mysql -print",
            "ssh -p2222 host mysql",
            "docker run -u 1000:1000 img curl",
            "mysql -u root | grep -plain",
            "http://localhost:8000/users/@me",
            "npm_config_user_agent=npm/11",
            "/home/ada/sk-learn-experiments",
        ] {
            assert_eq!(redact_line(line), line);
        }
    }

    #[test]
    fn keys_over_several_lines_and_documents_are_hidden_too() {
        assert_eq!(
            redact_lines([
                "-----BEGIN RSA PRIVATE KEY-----",
                "MIIEowIBAAKCAQEA",
                "-----END RSA PRIVATE KEY-----",
                "ready"
            ]),
            ["<redacted>", "<redacted>", "<redacted>", "ready"]
        );
        let mut value = serde_json::json!({
            "args": ["run", "--password", "hunter2"],
            "env": {"API_TOKEN": "abc", "PORT": "1"},
            "message": "token=abc"
        });
        redact_value(&mut value);
        assert_eq!(
            value,
            serde_json::json!({
                "args": ["run", "--password", "<redacted>"],
                "env": {"API_TOKEN": "<redacted>", "PORT": "1"},
                "message": "token=<redacted>"
            })
        );
    }

    #[test]
    fn a_document_keeps_its_lines() {
        let mut value = serde_json::json!({"content": "target/\nAPI_KEY=abc\nCookie: a\n.env\n"});
        redact_value(&mut value);
        assert_eq!(
            value["content"],
            "target/\nAPI_KEY=<redacted>\nCookie: <redacted>\n.env\n"
        );
    }

    #[test]
    fn a_line_made_to_be_slow_is_read_quickly() {
        let started = std::time::Instant::now();
        for hostile in ["://", "a://b:c", "://a@", "x:/"] {
            redact_line(&hostile.repeat(200_000));
        }
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
        assert_eq!(
            redact_line("a://u:p@h/b://u:p@h c://u:p@h"),
            "a://<redacted>@h c://<redacted>@h"
        );
    }

    #[test]
    fn colour_codes_are_removed() {
        assert_eq!(
            redact_line("\u{1b}[32mready\u{1b}[0m in 3s\u{7}"),
            "ready in 3s"
        );
    }
}
