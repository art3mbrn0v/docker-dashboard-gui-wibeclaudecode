//! How much space a folder takes on the disk.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A wrong choice, like a whole disk, must not keep the disk busy for hours.
const MOST_FILES: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub bytes: u64,
    /// Not if a part could not be read, or if there are too many files.
    pub is_complete: bool,
}

pub fn measure(folder: &Path) -> Measured {
    let mut measured = Measured {
        bytes: 0,
        is_complete: true,
    };
    let mut folders: Vec<PathBuf> = vec![folder.to_owned()];
    // One file with several names takes its space once.
    let mut seen = HashSet::new();
    let mut count = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder) else {
            measured.is_complete = false;
            continue;
        };
        for entry in entries {
            count += 1;
            if count > MOST_FILES {
                measured.is_complete = false;
                return measured;
            }
            // Of a link itself, not of what it leads to.
            let Some((entry, about)) = entry.ok().and_then(|e| {
                let about = e.metadata().ok()?;
                Some((e, about))
            }) else {
                measured.is_complete = false;
                continue;
            };
            if about.nlink() > 1 && !about.is_dir() && !seen.insert((about.dev(), about.ino())) {
                continue;
            }
            measured.bytes += about.blocks() * 512;
            if about.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    measured
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::store::tests::empty_dir;

    #[test]
    fn files_are_counted_once_and_links_not_followed() {
        let folder = empty_dir("measure");
        fs::create_dir(folder.join("a")).unwrap();
        fs::write(folder.join("a/file"), vec![1; 100_000]).unwrap();
        let once = measure(&folder);
        assert!(
            once.is_complete && (100_000..150_000).contains(&once.bytes),
            "{once:?}"
        );
        fs::hard_link(folder.join("a/file"), folder.join("same")).unwrap();
        std::os::unix::fs::symlink("/usr", folder.join("elsewhere")).unwrap();
        assert_eq!(measure(&folder), once);
        assert!(!measure(&folder.join("nothing")).is_complete);
    }
}
