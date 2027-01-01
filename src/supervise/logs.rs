//! Reading a service's output, with secret values hidden and memory bounded.

use super::*;

pub(super) type Logs = Arc<Mutex<VecDeque<String>>>;

pub(super) struct StreamRedactor {
    pub(super) secrets: Vec<Vec<u8>>,
    pub(super) pending: Vec<u8>,
}

impl StreamRedactor {
    pub(super) fn new(secrets: Vec<Vec<u8>>) -> Self {
        Self {
            secrets: secrets
                .into_iter()
                .filter(|secret| !secret.is_empty())
                .collect(),
            pending: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, byte: u8, output: &mut Vec<u8>) {
        self.pending.push(byte);
        self.drain_ready(output);
    }

    pub(super) fn finish(&mut self, output: &mut Vec<u8>) {
        self.drain_ready(output);
        if self.pending.is_empty() {
            return;
        }
        if self
            .secrets
            .iter()
            .any(|secret| secret.starts_with(&self.pending))
        {
            output.extend_from_slice(b"[REDACTED]");
            self.pending.clear();
        } else {
            output.append(&mut self.pending);
        }
    }

    pub(super) fn drain_ready(&mut self, output: &mut Vec<u8>) {
        while !self.pending.is_empty() {
            let complete = self
                .secrets
                .iter()
                .filter(|secret| self.pending.starts_with(secret))
                .map(Vec::len)
                .max();
            let longer = self.secrets.iter().any(|secret| {
                secret.len() > self.pending.len() && secret.starts_with(&self.pending)
            });
            if let Some(length) = complete {
                if longer {
                    return;
                }
                self.pending.drain(..length);
                output.extend_from_slice(b"[REDACTED]");
            } else if longer {
                return;
            } else {
                output.push(self.pending.remove(0));
            }
        }
    }
}

/// Whether a referenced value should be scrubbed from logs. Very short or
/// ordinary values (`1`, `development`) would only mangle the output.
pub(super) fn is_sensitive(name: &str, value: &str) -> bool {
    if crate::redact::sensitive_variable(name) {
        return value.len() >= 3;
    }
    value.len() >= 6
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "development" | "production" | "localhost" | "127.0.0.1" | "staging" | "testing"
        )
}

pub(super) fn strip_terminal_codes(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            if !character.is_control() || character == '\t' {
                output.push(character);
            }
            continue;
        }
        match characters.next() {
            // CSI: parameters up to a final byte.
            Some('[') => {
                for next in characters.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ST.
            Some(']') => {
                while let Some(next) = characters.next() {
                    if next == '\u{7}' || (next == '\u{1b}' && characters.next().is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    output
}

pub(super) fn push_line(logs: &Logs, raw: &[u8]) {
    let text = strip_terminal_codes(&String::from_utf8_lossy(raw));
    if let Ok(mut logs) = logs.lock() {
        if logs.len() >= MAX_LOG_LINES {
            logs.pop_front();
        }
        logs.push_back(text);
    }
}

pub(super) fn spawn_log_reader<R: Read + Send + 'static>(
    mut reader: R,
    logs: Logs,
    secrets: Arc<Vec<Vec<u8>>>,
) {
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        let mut redactor = StreamRedactor::new(secrets.to_vec());
        let mut redacted = Vec::new();
        let mut line = Vec::new();
        let mut returned = false;
        let mut consume = |redacted: &mut Vec<u8>, line: &mut Vec<u8>| {
            for byte in redacted.drain(..) {
                if byte == b'\n' {
                    push_line(&logs, line);
                    line.clear();
                    returned = false;
                    continue;
                }
                if byte == b'\r' {
                    returned = true;
                    continue;
                }
                // Text after a bare carriage return redraws the line (progress
                // bars), so only the newest drawing is kept.
                if std::mem::take(&mut returned) {
                    line.clear();
                }
                if line.len() < MAX_LOG_LINE_BYTES {
                    line.push(byte);
                }
            }
        };
        loop {
            let count = match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };
            for byte in &chunk[..count] {
                redactor.push(*byte, &mut redacted);
                consume(&mut redacted, &mut line);
            }
        }
        redactor.finish(&mut redacted);
        consume(&mut redacted, &mut line);
        if !line.is_empty() {
            push_line(&logs, &line);
        }
    });
}

pub(super) fn logs_tail(logs: &Logs, limit: usize) -> Vec<String> {
    logs.lock()
        .map(|logs| {
            logs.iter()
                .skip(logs.len().saturating_sub(limit))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}
