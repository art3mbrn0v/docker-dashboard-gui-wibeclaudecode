//! The program in the terminal, as the system sees it.

use std::fs;
use std::path::PathBuf;

/// The shell to start: the one of the user, which the session names.
pub fn program() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| shell.starts_with('/'))
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// Whether the shell waits for a command. Otherwise something runs in front of it.
pub fn is_waiting(pid: i32) -> bool {
    let state = fs::read_to_string(format!("/proc/{pid}/stat"));
    state.is_ok_and(|state| is_in_front(&state) == Some(true))
}

pub fn folder(pid: i32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// A terminal belongs to one group of processes at a time. Fields after the name, which may
/// contain anything: state, parent, group, session, terminal, group in front.
fn is_in_front(state: &str) -> Option<bool> {
    let fields: Vec<&str> = state.rsplit_once(')')?.1.split_whitespace().collect();
    Some(fields.get(2)? == fields.get(5)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_in_front_is_compared() {
        let line = |front| format!("70 (a) b (c)) S 1 70 70 34816 {front} 4194304 1 2");
        assert_eq!(is_in_front(&line(70)), Some(true));
        assert_eq!(is_in_front(&line(99)), Some(false));
        assert_eq!(is_in_front("nonsense"), None);
    }
}
