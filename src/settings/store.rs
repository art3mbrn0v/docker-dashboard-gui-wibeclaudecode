//! A small JSON file with settings of this program.

use std::cell::{Ref, RefCell};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct Store<T> {
    file: PathBuf,
    value: RefCell<T>,
    /// Why the file could not be read. The value is the default one then, and the
    /// file is not touched: it may still be repaired.
    pub problem: Option<String>,
}

impl<T: Clone + Default + Serialize + DeserializeOwned> Store<T> {
    pub fn load(config_dir: &Path, name: &str) -> Self {
        let file = config_dir.join("docker-service-gui").join(name);
        let read = match fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e.to_string()),
        };
        let (value, problem) = match read {
            Ok(value) => (value, None),
            Err(e) => (
                T::default(),
                Some(format!(
                    "Cannot read {}. Repair or delete the file and start the program again. {e}",
                    file.display()
                )),
            ),
        };
        Self {
            file,
            value: RefCell::new(value),
            problem,
        }
    }

    pub fn get(&self) -> Ref<'_, T> {
        self.value.borrow()
    }

    /// Saves first: what is not in the file must not look changed.
    pub fn update(&self, change: impl FnOnce(&mut T)) -> Result<(), String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let mut new = self.value.borrow().clone();
        change(&mut new);
        self.write(&new)
            .map_err(|e| format!("Cannot save {}: {e}", self.file.display()))?;
        self.value.replace(new);
        Ok(())
    }

    /// Through a second file, so a crash never leaves half of the text.
    fn write(&self, value: &T) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        let draft = self.file.with_extension("json.new");
        let text = serde_json::to_string_pretty(value)? + "\n";
        // What containers there are, and what is done when, concerns nobody else. The mode
        // counts for a new file only, so an old draft has to go.
        let _ = fs::remove_file(&draft);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options.open(&draft)?.write_all(text.as_bytes())?;
        fs::rename(&draft, &self.file)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn empty_dir(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/store-tests")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn value_survives_a_restart() {
        let dir = empty_dir("restart");
        let first = Store::<Vec<String>>::load(&dir, "list.json");
        first.update(|list| list.push("web".into())).unwrap();
        assert_eq!(
            *Store::<Vec<String>>::load(&dir, "list.json").get(),
            ["web"]
        );
    }

    #[test]
    fn unreadable_file_is_not_overwritten() {
        let dir = empty_dir("unreadable");
        let file = dir.join("docker-service-gui/list.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "{ broken").unwrap();
        let store = Store::<Vec<String>>::load(&dir, "list.json");
        assert!(store.problem.is_some());
        assert!(store.update(|list| list.push("web".into())).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ broken");
    }

    #[test]
    fn failed_save_changes_nothing() {
        let dir = empty_dir("failed-save");
        let store = Store::<Vec<String>>::load(&dir, "list.json");
        // A file stands where the directory should be.
        fs::write(dir.join("docker-service-gui"), "").unwrap();
        assert!(store.update(|list| list.push("web".into())).is_err());
        assert!(store.get().is_empty());
    }
}
