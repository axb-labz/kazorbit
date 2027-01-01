use super::*;

fn redact(secrets: &[&str], text: &str) -> String {
    let mut redactor = StreamRedactor::new(secrets.iter().map(|s| s.as_bytes().to_vec()).collect());
    let mut output = Vec::new();
    for byte in text.bytes() {
        redactor.push(byte, &mut output);
    }
    redactor.finish(&mut output);
    String::from_utf8(output).unwrap()
}

#[test]
fn redactor_without_secrets_passes_output_through() {
    assert_eq!(redact(&[], "hello\n"), "hello\n");
    assert_eq!(redact(&["abc", "abcdef"], "abcX abcdef ab"), {
        "[REDACTED]X [REDACTED] [REDACTED]".to_string()
    });
}

#[test]
fn ordinary_short_values_are_not_redacted() {
    assert!(!is_sensitive("DEBUG", "1"));
    assert!(!is_sensitive("NODE_ENV", "development"));
    assert!(is_sensitive("API_TOKEN", "abcd"));
    assert!(is_sensitive("SOMETHING", "hunter2-hunter2"));
}

#[test]
fn terminal_colour_codes_are_removed() {
    assert_eq!(
        strip_terminal_codes("\u{1b}[32mready\u{1b}[0m in 12ms"),
        "ready in 12ms"
    );
}
