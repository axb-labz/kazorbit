//! The process environment Kazorbit hands to tools and services.

use crate::platform;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Directories, relative to the home folder, where developer toolchains install
/// executables. A desktop launcher usually does not inherit the shell's PATH.
#[cfg(not(windows))]
const HOME_TOOL_DIRS: &[&str] = &[
    ".local/bin",
    ".cargo/bin",
    ".local/share/pnpm",
    ".npm-global/bin",
    ".bun/bin",
    ".deno/bin",
    ".volta/bin",
    ".local/share/fnm/aliases/default/bin",
    ".local/share/mise/shims",
    ".asdf/shims",
    ".composer/vendor/bin",
    ".config/composer/vendor/bin",
    ".config/herd-lite/bin",
    "go/bin",
    ".pub-cache/bin",
    "flutter/bin",
    "development/flutter/bin",
];

#[cfg(target_os = "linux")]
const SYSTEM_TOOL_DIRS: &[&str] = &[
    "/opt/flutter/bin",
    "/usr/local/go/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/snap/bin",
];

/// A program started from Finder or the Dock sees little of the shell's PATH.
#[cfg(target_os = "macos")]
const SYSTEM_TOOL_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/opt/flutter/bin",
    "/usr/local/go/bin",
    "/usr/local/bin",
    "/Applications/Docker.app/Contents/Resources/bin",
    "/usr/bin",
    "/bin",
];

#[cfg(windows)]
const HOME_TOOL_DIRS: &[&str] = &[
    ".cargo/bin",
    ".bun/bin",
    ".deno/bin",
    "AppData/Roaming/npm",
    "AppData/Roaming/Composer/vendor/bin",
    "AppData/Local/pnpm",
    "AppData/Local/Volta/bin",
    "AppData/Local/Microsoft/WinGet/Links",
    "go/bin",
    "scoop/shims",
    "flutter/bin",
];

/// Installers already put these on the PATH that Windows gives every program.
#[cfg(windows)]
const SYSTEM_TOOL_DIRS: &[&str] = &[];

/// Variables a normal program needs to behave as it would in the user's session.
const PASSTHROUGH: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "LANG",
    "LANGUAGE",
    "TMPDIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "JAVA_HOME",
    "ANDROID_HOME",
    "ANDROID_SDK_ROOT",
    "GOPATH",
    "GOROOT",
    "NVM_DIR",
    "PNPM_HOME",
    "BUN_INSTALL",
    "VOLTA_HOME",
    "FLUTTER_ROOT",
    "PUB_CACHE",
    "COMPOSER_HOME",
    "PHP_INI_SCAN_DIR",
    "DOCKER_HOST",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Set by the AppImage launcher for Kazorbit itself, without naming its folder.
const APPIMAGE_ONLY: &[&str] = &[
    "APPDIR",
    "APPIMAGE",
    "ARGV0",
    "OWD",
    "GTK_THEME",
    "PYTHONDONTWRITEBYTECODE",
];

/// A variable as it was before the AppImage launcher, or `None` to leave it out.
/// The launcher points libraries, Python and GTK into the app's own bundle,
/// which breaks other programs.
fn outside_bundle(name: &str, value: OsString, bundle: &str) -> Option<OsString> {
    if APPIMAGE_ONLY.contains(&name) {
        return None;
    }
    let Some(text) = value.to_str().filter(|text| text.contains(bundle)) else {
        return Some(value);
    };
    let kept: Vec<&str> = text
        .split(':')
        .filter(|entry| !entry.is_empty() && !entry.starts_with(bundle))
        .collect();
    (!kept.is_empty()).then(|| kept.join(":").into())
}

fn bundle() -> Option<String> {
    std::env::var("APPDIR")
        .ok()
        .map(|dir| dir.trim_end_matches('/').to_string())
        .filter(|dir| !dir.is_empty())
}

/// Our own environment, as another program should see it.
pub(crate) fn inherited() -> Vec<(OsString, OsString)> {
    let Some(bundle) = bundle() else {
        return std::env::vars_os().collect();
    };
    std::env::vars_os()
        .filter_map(|(name, value)| {
            let value = match name.to_str() {
                Some(name) => outside_bundle(name, value, &bundle)?,
                None => value,
            };
            Some((name, value))
        })
        .collect()
}

/// Give a program the user's environment rather than the one the app runs in.
pub fn use_own_environment(command: &mut std::process::Command) {
    command
        .env_clear()
        .envs(inherited())
        .env("PATH", tool_path());
}

const PASSTHROUGH_PREFIXES: &[&str] = &["LC_", "XDG_", "MISE_"];

/// Without these, many Windows programs cannot even start.
pub(crate) const SYSTEM_VARIABLES: &[&str] = if cfg!(windows) {
    &[
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "USERNAME",
        "SystemRoot",
        "SystemDrive",
        "windir",
        "ComSpec",
        "PATHEXT",
        "TEMP",
        "TMP",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
    ]
} else {
    &[]
};

/// `cmd.exe`, which runs `npm` and other scripts, looks in the current folder
/// first. A check that only reads must not run a `node` the project supplies.
/// Set for those checks alone: it also stops a project's own scripts from calling
/// the `.cmd` files beside them.
pub(crate) const NO_CURRENT_DIRECTORY: &str = "NoDefaultCurrentDirectoryInExePath";

/// Windows variable names are not case sensitive.
fn named(name: &str, wanted: &str) -> bool {
    if cfg!(windows) {
        name.eq_ignore_ascii_case(wanted)
    } else {
        name == wanted
    }
}

/// The inherited PATH with well-known toolchain directories. Those come before
/// the system's own, so a version manager's choice is not shadowed when the app
/// is started from a desktop icon. Relative entries are dropped so a repository
/// can never supply its own `git` or `node`.
pub(crate) fn tool_path_entries() -> Vec<PathBuf> {
    let inherited: Vec<PathBuf> = inherited()
        .into_iter()
        .find(|(name, _)| name.to_str().is_some_and(|name| named(name, "PATH")))
        .map(|(_, path)| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let (system, mut entries): (Vec<PathBuf>, Vec<PathBuf>) = inherited
        .into_iter()
        .partition(|entry| SYSTEM_TOOL_DIRS.iter().any(|dir| entry == Path::new(dir)));
    if let Some(home) = platform::home_dir() {
        entries.extend(HOME_TOOL_DIRS.iter().map(|directory| home.join(directory)));
        entries.extend(nvm_bin(&home));
    }
    if cfg!(target_os = "macos") && !knows_homebrew(&system) {
        entries.extend(SYSTEM_TOOL_DIRS.iter().map(PathBuf::from));
    }
    entries.extend(system);
    entries.extend(SYSTEM_TOOL_DIRS.iter().map(PathBuf::from));
    let mut seen = std::collections::HashSet::new();
    entries.retain(|entry| entry.is_absolute() && entry.is_dir() && seen.insert(entry.clone()));
    entries
}

/// An app opened from the Dock is given `/usr/bin` and `/bin` alone, whose `git`
/// and `python3` are old or mere stubs. Then the usual order applies, Homebrew
/// first. A PATH that names Homebrew came from a shell and is left as it is.
fn knows_homebrew(system: &[PathBuf]) -> bool {
    system
        .iter()
        .any(|entry| entry.starts_with("/opt/homebrew") || entry == Path::new("/usr/local/bin"))
}

fn version(name: &str) -> Vec<u32> {
    name.trim_start_matches('v')
        .split('.')
        .map_while(|part| part.parse().ok())
        .collect()
}

/// nvm's default version when it names one, otherwise the newest installed.
fn nvm_bin(home: &Path) -> Option<PathBuf> {
    let wanted = std::fs::read_to_string(home.join(".nvm/alias/default"))
        .map(|alias| version(alias.trim()))
        .unwrap_or_default();
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(home.join(".nvm/versions/node"))
        .ok()?
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (version(&name), entry.path().join("bin"))
        })
        .collect();
    found.sort();
    let chosen = found
        .iter()
        .rposition(|(have, _)| !wanted.is_empty() && have.starts_with(&wanted));
    let index = chosen.or_else(|| found.len().checked_sub(1))?;
    Some(found.swap_remove(index).1)
}

pub(crate) fn tool_path() -> OsString {
    std::env::join_paths(tool_path_entries()).unwrap_or_default()
}

#[cfg(unix)]
pub(crate) fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// The extensions Windows runs, in the order it tries them.
#[cfg(windows)]
const RUNNABLE: [&str; 4] = ["exe", "cmd", "bat", "com"];

#[cfg(windows)]
pub(crate) fn is_executable_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|found| RUNNABLE.iter().any(|one| found.eq_ignore_ascii_case(one)))
        && std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// What Python is called: Windows installs `python`, and its `python3` is often
/// only a link to the Microsoft Store.
pub(crate) const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

pub(crate) fn find_on_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(std::path::is_separator) {
        return None;
    }
    tool_path_entries()
        .into_iter()
        .find_map(|directory| executable_in(&directory, name))
}

fn executable_in(directory: &Path, name: &str) -> Option<PathBuf> {
    runnable(&directory.join(name))
}

#[cfg(unix)]
pub(crate) fn runnable(path: &Path) -> Option<PathBuf> {
    is_executable_file(path).then(|| path.to_path_buf())
}

/// `npm` is really `npm.cmd`, and `./gradlew` is `gradlew.bat`.
#[cfg(windows)]
pub(crate) fn runnable(path: &Path) -> Option<PathBuf> {
    if is_executable_file(path) {
        return Some(path.to_path_buf());
    }
    RUNNABLE
        .iter()
        .map(|extension| {
            let mut name = path.as_os_str().to_os_string();
            name.push(".");
            name.push(extension);
            PathBuf::from(name)
        })
        .find(|candidate| is_executable_file(candidate))
}

/// The baseline environment for a launched service. Everything else, including
/// tokens in the app's own environment, is withheld unless a profile names it.
pub(crate) fn service_environment() -> Vec<(OsString, OsString)> {
    let mut environment: Vec<(OsString, OsString)> = inherited()
        .into_iter()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|name| {
                PASSTHROUGH
                    .iter()
                    .chain(SYSTEM_VARIABLES)
                    .any(|wanted| named(name, wanted))
                    || PASSTHROUGH_PREFIXES
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
            })
        })
        .collect();
    environment.push(("PATH".into(), tool_path()));
    // Logs are shown as plain text.
    environment.push(("NO_COLOR".into(), "1".into()));
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_bundle_is_taken_out_of_what_other_programs_see() {
        let seen = |name: &str, value: &str| {
            outside_bundle(name, value.into(), "/tmp/.mount_K")
                .map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(seen("PYTHONHOME", "/tmp/.mount_K/usr/"), None);
        assert_eq!(seen("GTK_THEME", "Adwaita:dark"), None);
        assert_eq!(
            seen("PATH", "/tmp/.mount_K/usr/bin/:/usr/bin").as_deref(),
            Some("/usr/bin")
        );
        assert_eq!(
            seen("XDG_DATA_DIRS", "/tmp/.mount_K/usr/share:/usr/share:").as_deref(),
            Some("/usr/share")
        );
        assert_eq!(seen("HOME", "/home/me").as_deref(), Some("/home/me"));
    }
}
