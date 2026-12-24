//! Which containers are protected. Docker cannot change labels of an existing
//! container, so the list is kept in a file of this program.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::store::Store;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// Names, not ids: Compose gives a container a new id when it recreates it.
    containers: BTreeSet<String>,
}

pub struct Protection {
    store: Store<Saved>,
}

impl Protection {
    pub fn load(config_dir: &Path) -> Self {
        Self {
            store: Store::load(config_dir, "protected.json"),
        }
    }

    /// Why the list could not be read. Everything counts as protected then.
    pub fn problem(&self) -> Option<String> {
        let problem = self.store.problem.as_ref()?;
        Some(format!("Every container counts as protected. {problem}"))
    }

    pub fn is_protected(&self, name: &str) -> bool {
        self.store.problem.is_some() || self.store.get().containers.contains(name)
    }

    pub fn set(&self, name: &str, protected: bool) -> Result<(), String> {
        self.store.update(|saved| {
            if protected {
                saved.containers.insert(name.to_owned());
            } else {
                saved.containers.remove(name);
            }
        })
    }

    /// The container has another name now; its protection stays.
    pub fn rename(&self, old: &str, new: &str) -> Result<(), String> {
        if self.store.problem.is_some() || !self.is_protected(old) {
            return Ok(());
        }
        self.store.update(|saved| {
            saved.containers.remove(old);
            saved.containers.insert(new.to_owned());
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::store::tests::empty_dir;

    #[test]
    fn protection_is_switched_and_remembered() {
        let dir = empty_dir("protection");
        let first = Protection::load(&dir);
        first.set("web", true).unwrap();
        first.set("cache", true).unwrap();
        first.set("cache", false).unwrap();
        let second = Protection::load(&dir);
        assert!(second.is_protected("web"));
        assert!(!second.is_protected("cache"));
        second.rename("web", "front").unwrap();
        second.rename("cache", "store").unwrap();
        let third = Protection::load(&dir);
        assert!(third.is_protected("front") && !third.is_protected("web"));
        assert!(!third.is_protected("store"));
    }

    #[test]
    fn unreadable_list_protects_everything() {
        let dir = empty_dir("protection-unreadable");
        std::fs::create_dir_all(dir.join("docker-service-gui")).unwrap();
        std::fs::write(dir.join("docker-service-gui/protected.json"), "{").unwrap();
        let protection = Protection::load(&dir);
        assert!(protection.problem().is_some());
        assert!(protection.is_protected("anything"));
        assert!(protection.set("web", false).is_err());
    }
}
