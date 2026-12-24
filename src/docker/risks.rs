//! What gives a container power over the whole machine. Used for containers that exist, for
//! compose files before they are started, and for commands while they are typed.

/// A right for `cap_add` that is as good as all of them.
pub fn is_strong_right(right: &str) -> bool {
    let right = right.to_uppercase();
    matches!(right.trim_start_matches("CAP_"), "ALL" | "SYS_ADMIN")
}

/// A folder or socket of this machine with which everything can be changed. The socket of
/// Docker is in /run.
pub fn gives_control(source: &str) -> bool {
    let folder = source.trim_end_matches('/');
    let is_root = folder.is_empty() && !source.is_empty();
    is_root || matches!(folder, "/run" | "/var/run") || source.ends_with("/docker.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_over_the_machine_is_recognised() {
        assert!(is_strong_right("CAP_SYS_ADMIN") && is_strong_right("all"));
        assert!(!is_strong_right("NET_BIND_SERVICE"));
        for source in ["/", "/run/docker.sock", "/var/run/"] {
            assert!(gives_control(source), "{source}");
        }
        for source in ["", "/srv/data", "data", "/run/app"] {
            assert!(!gives_control(source), "{source}");
        }
    }
}
