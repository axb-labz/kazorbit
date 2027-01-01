use super::*;

#[test]
fn only_addresses_on_this_computer_are_opened() {
    for url in [
        "http://localhost:3000",
        "https://127.0.0.1/path?q=1",
        "http://[::1]:8080/#top",
        "https://shop.ddev.site",
        "https://shop.ddev.site:8443/admin",
        "https://site.lndo.site",
        "http://app.test",
    ] {
        assert!(is_local_url(url), "{url}");
    }
    for url in [
        "http://example.com",
        "http://localhost.example.com",
        "http://localhost@example.com",
        "http://localhost:3000@example.com",
        "http://localhost\\@example.com",
        "file:///etc/passwd",
        "http://localhost:99999",
        "http://local host",
        "https://ddev.site",
        "https://.ddev.site",
        "https://shop.ddev.site.example.com",
        "https://evil.com/.ddev.site",
        "http://localhost:",
        "http://[::1]8080",
    ] {
        assert!(!is_local_url(url), "{url}");
    }
}

#[cfg(unix)]
#[test]
fn a_setting_is_a_program_and_never_a_command_line() {
    let with = |editor: &str| Settings {
        editor: Some(editor.into()),
        ..Settings::default()
    };
    assert!(with("").validate(&Settings::default()).is_ok());
    assert!(with("sh").validate(&Settings::default()).is_ok());
    assert!(with("/bin/sh").validate(&Settings::default()).is_ok());
    for bad in [
        "sh -c true",
        "../sh",
        "-x",
        "/etc/hostname",
        "no-such-program",
    ] {
        assert!(with(bad).validate(&Settings::default()).is_err(), "{bad}");
    }
}

#[test]
fn terminals_receive_the_project_directory() {
    assert_eq!(
        terminal_arguments("/usr/bin/konsole", "/p"),
        ["--workdir", "/p"]
    );
    assert_eq!(
        terminal_arguments("wezterm", "/p"),
        ["start", "--cwd", "/p"]
    );
    assert_eq!(terminal_arguments("foot", "/p"), ["--working-directory=/p"]);
    assert!(terminal_arguments("xterm", "/p").is_empty());
}

#[test]
fn saving_replaces_only_an_ordinary_file() {
    let folder = std::env::temp_dir().join(crate::unique_id("save"));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("report.txt");
    save_text_file(&path, "first").unwrap();
    // The dialog asked before this path was returned.
    save_text_file(&path, "second").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
    assert!(save_text_file(&folder, "x").is_err());
    assert!(save_text_file(Path::new("relative.txt"), "x").is_err());
    #[cfg(unix)]
    {
        let link = folder.join("link.txt");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(save_text_file(&link, "third").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        std::fs::remove_file(link).unwrap();
    }
    // Nothing is left behind.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_dir_all(folder).unwrap();
}
