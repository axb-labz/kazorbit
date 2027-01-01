//! Hand a project to the user's own editor, terminal, file manager or browser.

use crate::env::{find_on_path, is_executable_file};
use crate::{canonical_directory, invalid, invalid_path, platform, CatalogError};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_SAVED_BYTES: usize = 1024 * 1024;
#[cfg(not(windows))]
const EDITORS: &[&str] = &[
    "code",
    "codium",
    "cursor",
    "zed",
    "zeditor",
    "subl",
    "idea",
    "phpstorm",
    "webstorm",
    "rustrover",
    "android-studio",
    "studio",
    "kate",
    #[cfg(target_os = "macos")]
    "Visual Studio Code",
    #[cfg(target_os = "macos")]
    "Cursor",
    #[cfg(target_os = "macos")]
    "Zed",
    #[cfg(target_os = "macos")]
    "Sublime Text",
    #[cfg(target_os = "macos")]
    "PhpStorm",
    #[cfg(target_os = "macos")]
    "WebStorm",
    #[cfg(target_os = "macos")]
    "IntelliJ IDEA",
    #[cfg(target_os = "macos")]
    "Xcode",
];
#[cfg(windows)]
const EDITORS: &[&str] = &[
    "code",
    "codium",
    "cursor",
    "zed",
    "subl",
    "idea64",
    "phpstorm64",
    "webstorm64",
    "rustrover64",
    "studio64",
];
#[cfg(target_os = "linux")]
const TERMINALS: &[&str] = &[
    "ghostty",
    "kitty",
    "alacritty",
    "wezterm",
    "foot",
    "konsole",
    "gnome-terminal",
    "ptyxis",
    "kgx",
    "xfce4-terminal",
    "tilix",
    "xterm",
    "x-terminal-emulator",
];
#[cfg(target_os = "macos")]
const TERMINALS: &[&str] = &[
    "Ghostty",
    "iTerm",
    "Warp",
    "kitty",
    "alacritty",
    "wezterm",
    "Terminal",
];
#[cfg(windows)]
const TERMINALS: &[&str] = &["wt", "pwsh", "powershell", "cmd"];

/// The user's chosen programs. `None` or an empty string means "detect".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default)]
    pub terminal: Option<String>,
    /// Also stop DDEV, Docker and similar projects when Kazorbit closes.
    #[serde(default)]
    pub stop_background_on_exit: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsInfo {
    pub editor: Option<String>,
    pub terminal: Option<String>,
    pub detected_editor: Option<String>,
    pub detected_terminal: Option<String>,
    pub editors: Vec<String>,
    pub terminals: Vec<String>,
    pub stop_background_on_exit: bool,
}

fn chosen(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

/// A bare program name on PATH, or the absolute path of an executable. Never a
/// command line.
fn resolve_program(value: &str) -> Option<PathBuf> {
    let path = Path::new(value);
    if path.is_absolute() {
        return (is_executable_file(path) || is_application(path)).then(|| path.to_path_buf());
    }
    let bare = !value.contains(std::path::is_separator) && !value.starts_with('-');
    bare.then(|| find_on_path(value).or_else(|| application(value)))
        .flatten()
}

/// A macOS application, which is a folder that `open` knows how to start.
fn is_application(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path.extension().is_some_and(|extension| extension == "app")
        && path.is_dir()
}

/// The installed application called `name`, where macOS keeps them.
fn application(name: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let home = platform::home_dir().map(|home| home.join("Applications"));
    [
        "/Applications",
        "/System/Applications",
        "/System/Applications/Utilities",
    ]
    .into_iter()
    .map(PathBuf::from)
    .chain(home)
    .map(|folder| folder.join(format!("{name}.app")))
    .find(|path| is_application(path))
}

impl Settings {
    /// A program chosen earlier may since have been uninstalled; that must not
    /// stop other settings being saved.
    pub(crate) fn validate(&self, saved: &Settings) -> Result<(), CatalogError> {
        for (label, value, before) in [
            ("editor", &self.editor, &saved.editor),
            ("terminal", &self.terminal, &saved.terminal),
        ] {
            if let Some(value) = chosen(value).filter(|_| value != before) {
                if resolve_program(value).is_none() {
                    return Err(invalid(format!(
                        "the {label} must be an installed program name or the full path of an executable, without arguments"
                    )));
                }
            }
        }
        Ok(())
    }
}

fn installed(candidates: &[&str]) -> Vec<String> {
    candidates
        .iter()
        .filter(|name| resolve_program(name).is_some())
        .map(|name| name.to_string())
        .collect()
}

fn installed_terminals() -> Vec<String> {
    let mut terminals = installed(TERMINALS);
    if let Ok(preferred) = std::env::var("TERMINAL") {
        if resolve_program(&preferred).is_some() {
            terminals.retain(|name| *name != preferred);
            terminals.insert(0, preferred);
        }
    }
    terminals
}

pub fn settings_info(settings: &Settings) -> SettingsInfo {
    let editors = installed(EDITORS);
    let terminals = installed_terminals();
    SettingsInfo {
        editor: chosen(&settings.editor).map(str::to_string),
        terminal: chosen(&settings.terminal).map(str::to_string),
        detected_editor: editors.first().cloned(),
        detected_terminal: terminals.first().cloned(),
        editors,
        terminals,
        stop_background_on_exit: settings.stop_background_on_exit,
    }
}

fn terminal_arguments(program: &str, directory: &str) -> Vec<String> {
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let joined = |flag: &str| vec![format!("{flag}={directory}")];
    let separate = |flags: &[&str]| {
        flags
            .iter()
            .map(|flag| flag.to_string())
            .chain([directory.to_string()])
            .collect()
    };
    match name {
        "gnome-terminal" | "ghostty" | "foot" | "xfce4-terminal" | "tilix" | "kgx" => {
            joined("--working-directory")
        }
        "ptyxis" => {
            let mut arguments = vec!["--new-window".to_string()];
            arguments.extend(joined("--working-directory"));
            arguments
        }
        "konsole" => separate(&["--workdir"]),
        "kitty" => separate(&["--directory"]),
        "alacritty" => separate(&["--working-directory"]),
        "wezterm" => separate(&["start", "--cwd"]),
        // Anything else inherits the working directory set on the process.
        _ => Vec::new(),
    }
}

fn spawn_detached(mut command: Command, label: &str) -> Result<(), CatalogError> {
    crate::env::use_own_environment(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Kazorbit closing, or its terminal, must not take the program with it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // CREATE_NEW_PROCESS_GROUP and CREATE_NO_WINDOW: a `.cmd` launcher would
    // otherwise flash a console window.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0200 | 0x0800_0000);
    let mut child = command
        .spawn()
        .map_err(|error| invalid(format!("could not start the {label}: {error}")))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// What to hand a macOS terminal that ignores a folder given to `open`.
fn application_arguments(program: &Path, label: &str, directory: &str) -> Option<Vec<String>> {
    let name = program.file_stem()?.to_str()?.to_lowercase();
    (label == "terminal" && matches!(name.as_str(), "alacritty" | "wezterm"))
        .then(|| terminal_arguments(&name, directory))
}

/// Start `program` on `directory`, the way each system expects.
fn open_in(program: PathBuf, directory: &Path, label: &str) -> Result<(), CatalogError> {
    let text = directory
        .to_str()
        .ok_or_else(|| invalid_path("project path is not valid UTF-8"))?;
    if is_application(&program) {
        let mut command = Command::new("/usr/bin/open");
        match application_arguments(&program, label, text) {
            // These take no folder to open, only arguments for a new instance.
            Some(arguments) => command
                .arg("-n")
                .arg("-a")
                .arg(program)
                .arg("--args")
                .args(arguments),
            None => command.arg("-a").arg(program).arg(directory),
        };
        return spawn_detached(command, label);
    }
    let mut command = Command::new(&program);
    if label == "editor" {
        command.arg(directory);
    } else {
        command.args(terminal_arguments(&program.to_string_lossy(), text));
    }
    command.current_dir(directory);
    #[cfg(windows)]
    if label == "terminal" {
        return open_console(&program, directory, label);
    }
    spawn_detached(command, label)
}

#[cfg(windows)]
fn open_console(program: &Path, directory: &Path, label: &str) -> Result<(), CatalogError> {
    // Only Windows Terminal takes the folder as an argument; a shell starts in
    // the folder it is opened from. A final backslash would escape the quote.
    let parameters = program
        .file_stem()
        .is_some_and(|name| name.eq_ignore_ascii_case("wt"))
        .then(|| {
            // Windows Terminal reads a semicolon as the start of another command.
            let folder = directory.display().to_string().replace(';', "\\;");
            let folder = match folder.strip_suffix('\\') {
                Some(_) => format!("{folder}\\"),
                None => folder,
            };
            format!("-d \"{folder}\"")
        });
    platform::shell_open(program.as_os_str(), parameters.as_deref(), Some(directory))
        .map_err(|error| invalid(format!("could not start the {label}: {error}")))
}

/// Give a folder or address to whatever the system opens it with.
fn open_with_system(target: &std::ffi::OsStr, label: &str) -> Result<(), CatalogError> {
    #[cfg(windows)]
    {
        // Without a final backslash, the shell may run `name.exe` beside a folder
        // called `name` instead of opening the folder.
        let mut target = target.to_os_string();
        if Path::new(&target).is_dir() {
            target.push("\\");
        }
        platform::shell_open(&target, None, None)
            .map_err(|error| invalid(format!("could not open the {label}: {error}")))
    }
    #[cfg(not(windows))]
    {
        let name = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let opener = find_on_path(name)
            .ok_or_else(|| invalid(format!("{name} is not installed, so it cannot be opened")))?;
        let mut command = Command::new(opener);
        command.arg(target);
        spawn_detached(command, label)
    }
}

/// Open a project folder with `editor`, `terminal` or `file-manager`.
pub fn open_external_action(
    action: &str,
    path: &Path,
    settings: &Settings,
) -> Result<(), CatalogError> {
    let directory = canonical_directory(path)?;
    let info = settings_info(settings);
    let program = |choice: Option<String>, detected: Option<String>, label: &str| {
        let value = choice
            .or(detected)
            .ok_or_else(|| invalid(format!("no {label} was found; choose one in Settings")))?;
        resolve_program(&value).ok_or_else(|| {
            invalid(format!(
                "{value} is not installed; choose another {label} in Settings"
            ))
        })
    };
    match action {
        "editor" => {
            let program = program(info.editor, info.detected_editor, "editor")?;
            open_in(program, &directory, "editor")
        }
        "terminal" => {
            let program = program(info.terminal, info.detected_terminal, "terminal")?;
            open_in(program, &directory, "terminal")
        }
        "file-manager" => open_with_system(directory.as_os_str(), "file manager"),
        _ => Err(invalid("unknown open action")),
    }
}

/// Names that container tools point at this computer.
const LOCAL_DOMAINS: &[&str] = &[".localhost", ".test", ".ddev.site", ".lndo.site"];

pub(crate) fn is_local_url(url: &str) -> bool {
    if url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match authority.strip_prefix("[::1]") {
        Some("") => return true,
        Some(port) => ("::1", port.strip_prefix(':')),
        None => match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    if authority.contains(':') && port.and_then(|port| port.parse::<u16>().ok()).is_none() {
        return false;
    }
    let named = |suffix: &&str| {
        host.strip_suffix(suffix).is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        })
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1") || LOCAL_DOMAINS.iter().any(named)
}

/// Open a locally running service in the browser.
pub fn open_url(url: &str) -> Result<(), CatalogError> {
    if !is_local_url(url) {
        return Err(invalid(
            "only http(s) addresses on this computer can be opened",
        ));
    }
    open_with_system(std::ffi::OsStr::new(url), "browser")
}

/// Write a text file at a path the user picked in a save dialog, which has
/// already asked before replacing one. A link or folder there is left alone.
pub fn save_text_file(path: &Path, content: &str) -> Result<(), CatalogError> {
    if !path.is_absolute() {
        return Err(invalid_path("choose a full path to save to"));
    }
    if content.len() > MAX_SAVED_BYTES {
        return Err(invalid("the content is too large to save"));
    }
    let replaced = match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_file() => Some(found.permissions()),
        Ok(_) => return Err(invalid("that is not an ordinary file; choose another name")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    // Written beside it and moved into place, so a failure loses nothing.
    let staged = path.with_file_name(crate::unique_id(".kazorbit-save"));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)
        .and_then(|mut file| {
            file.write_all(content.as_bytes())?;
            if let Some(permissions) = replaced {
                file.set_permissions(permissions)?;
            }
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&staged, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    Ok(written?)
}

#[cfg(test)]
mod tests;
