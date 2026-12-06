use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};

const MAX_SESSIONS: usize = 16;
const MAX_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct Logs {
    order: VecDeque<String>,
    text: HashMap<String, String>,
}

#[derive(Default)]
pub struct BootLog {
    logs: Mutex<Logs>,
}

impl BootLog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn line(&self, session_id: &str, text: &str, secrets: &[&str]) {
        let cleaned = secrets
            .iter()
            .filter(|secret| !secret.is_empty())
            .fold(text.to_owned(), |text, secret| text.replace(secret, "***"));
        let mut logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
        if !logs.text.contains_key(session_id) {
            logs.order.push_back(session_id.to_owned());
            if logs.order.len() > MAX_SESSIONS
                && let Some(oldest) = logs.order.pop_front()
            {
                logs.text.remove(&oldest);
            }
        }
        let entry = logs.text.entry(session_id.to_owned()).or_default();
        entry.push_str(cleaned.trim_end_matches('\n'));
        entry.push('\n');
        if entry.len() > MAX_BYTES {
            let mut cut = entry.len() - MAX_BYTES;
            while !entry.is_char_boundary(cut) {
                cut += 1;
            }
            entry.drain(..cut);
        }
    }

    #[must_use]
    pub fn read(&self, session_id: &str) -> String {
        let logs = self.logs.lock().unwrap_or_else(PoisonError::into_inner);
        logs.text.get(session_id).cloned().unwrap_or_default()
    }

    #[must_use]
    pub fn for_terminal(&self, session_id: &str) -> Vec<u8> {
        self.read(session_id).replace('\n', "\r\n").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_without_lines_has_an_empty_log() {
        assert_eq!(BootLog::new().read("s1"), "");
    }

    #[test]
    fn lines_come_back_in_order_one_per_line() {
        let log = BootLog::new();
        log.line("s1", "Boot: start", &[]);
        log.line("s1", "Boot: done\n", &[]);
        log.line("s2", "other", &[]);
        assert_eq!(log.read("s1"), "Boot: start\nBoot: done\n");
        assert_eq!(log.read("s2"), "other\n");
    }

    #[test]
    fn the_terminal_gets_carriage_returns() {
        let log = BootLog::new();
        log.line("s1", "a", &[]);
        log.line("s1", "b", &[]);
        assert_eq!(log.for_terminal("s1"), b"a\r\nb\r\n");
    }

    #[test]
    fn a_secret_never_reaches_the_log() {
        let log = BootLog::new();
        log.line("s1", "clone with gho_secret done", &["gho_secret", ""]);
        assert_eq!(log.read("s1"), "clone with *** done\n");
    }

    #[test]
    fn the_log_of_a_session_keeps_its_last_64_kib_on_a_line_of_characters() {
        let log = BootLog::new();
        for n in 0..3000 {
            log.line("s1", &format!("line {n} é{}", "x".repeat(40)), &[]);
        }
        let text = log.read("s1");
        assert!(text.len() <= MAX_BYTES);
        assert!(text.ends_with(&format!("line 2999 é{}\n", "x".repeat(40))));
        assert!(!text.contains("line 0 "));
    }

    #[test]
    fn only_the_last_sixteen_sessions_are_kept() {
        let log = BootLog::new();
        for n in 0..=MAX_SESSIONS {
            log.line(&format!("s{n}"), "x", &[]);
        }
        assert_eq!(log.read("s0"), "");
        assert_eq!(log.read("s1"), "x\n");
        assert_eq!(log.read(&format!("s{MAX_SESSIONS}")), "x\n");
    }
}
