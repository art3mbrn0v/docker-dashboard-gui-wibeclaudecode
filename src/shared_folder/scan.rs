//! Looking for harmful files in the shared folder with ClamAV, if the machine has it.
//! Files are only read; what to do with a found one is up to the user.

use std::path::Path;

use adw::gtk::glib;

use crate::ui::job::{Job, Meaning};

const PROGRAM: &str = "clamscan";

/// Whether the button can be used, and what stands under its title.
pub struct Readiness {
    pub is_ready: bool,
    pub note: &'static str,
}

pub fn readiness(has_folder: bool) -> Readiness {
    describe(glib::find_program_in_path(PROGRAM).is_some(), has_folder)
}

fn describe(is_installed: bool, has_folder: bool) -> Readiness {
    let (is_ready, note) = match (is_installed, has_folder) {
        (false, _) => (
            false,
            "ClamAV is not installed on this system. Install it to scan the folder, on Debian \
             and Ubuntu with: sudo apt install clamav",
        ),
        (true, false) => (false, "Choose the folder first"),
        (true, true) => (
            true,
            "ClamAV looks for malware that is known already. Finding nothing is no proof that \
             the files are safe",
        ),
    };
    Readiness { is_ready, note }
}

pub fn job(folder: &Path) -> Job {
    let folder = folder.to_string_lossy();
    // The version also tells how old the knowledge about malware is.
    Job::new(
        "Scanning the Shared Folder".to_owned(),
        &[PROGRAM, "--version"],
    )
    .then(&[
        PROGRAM,
        "--recursive",
        "--infected",
        // Without these a large or deeply nested file would silently count as clean.
        "--max-filesize=2000M",
        "--max-scansize=2000M",
        "--max-dir-recursion=100",
        "--alert-exceeds-max=yes",
        "--",
        &folder,
    ])
    .explained(meaning)
}

/// What the exit codes of the scanner mean.
fn meaning(code: i32) -> Option<Meaning> {
    match code {
        0 => Some(("Nothing harmful was found", "success")),
        1 => Some((
            "Something was found: see the lines with FOUND. Limits.Exceeded means that a file \
             is too large to be checked completely",
            "error",
        )),
        2 => Some((
            "Not everything could be checked. Total errors above is the number of files; usually \
             they are open only to another user",
            "warning",
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_needs_the_scanner_and_a_folder() {
        assert!(describe(true, true).is_ready);
        assert!(!describe(true, false).is_ready);
        for has_folder in [false, true] {
            let without = describe(false, has_folder);
            assert!(!without.is_ready && without.note.contains("Install it"));
        }
    }

    #[test]
    fn only_a_complete_scan_without_a_find_is_good() {
        let class = |code| meaning(code).map(|(_, class)| class);
        assert_eq!(class(0), Some("success"));
        assert_eq!((class(1), class(2)), (Some("error"), Some("warning")));
        assert_eq!(class(130), None);
    }
}
