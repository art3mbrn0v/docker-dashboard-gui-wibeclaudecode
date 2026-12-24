//! What a compose file needs beside itself: passwords in the file `.env` and first files.
//! Nothing that exists is ever replaced.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const ENV_FILE: &str = ".env";
const PASSWORD_LENGTH: usize = 32;

/// A variable that holds a secret, so a random value is as good as any.
pub fn is_secret(name: &str) -> bool {
    let name = name.to_uppercase();
    ["PASSWORD", "SECRET", "TOKEN"]
        .iter()
        .any(|end| name.ends_with(end))
}

/// Those of the variables that have no value in `.env` of this folder or in the
/// environment.
pub fn unset(folder: Option<&Path>, names: Vec<String>) -> Vec<String> {
    let file = folder.map(|folder| fs::read_to_string(folder.join(ENV_FILE)));
    let text = file.and_then(Result::ok).unwrap_or_default();
    let known: BTreeSet<&str> = text.lines().filter_map(variable_of).collect();
    let is_set = |name: &String| known.contains(&**name) || std::env::var_os(name).is_some();
    names.into_iter().filter(|name| !is_set(name)).collect()
}

/// "export NAME=value" and "NAME=value" set NAME.
fn variable_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, _) = line.split_once('=')?;
    let name = name.trim();
    (!name.starts_with('#')).then_some(name)
}

/// What is to be made in a folder.
pub struct Companions {
    folder: PathBuf,
    /// Variables that get a random value.
    pub secrets: Vec<String>,
    files: Vec<(&'static str, &'static str)>,
}

impl Companions {
    pub fn new(
        folder: &Path,
        secrets: Vec<String>,
        files: &[(&'static str, &'static str)],
    ) -> Self {
        let missing = files.iter().filter(|(path, _)| !folder.join(path).exists());
        Self {
            folder: folder.to_owned(),
            secrets,
            files: missing.copied().collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty() && self.files.is_empty()
    }

    /// For the question before making them.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.secrets.is_empty() {
            let place = self.folder.join(ENV_FILE);
            parts.push(format!(
                "Random values for {}. They go to {}, which Compose reads by itself.",
                self.secrets.join(", "),
                place.display()
            ));
            if is_open_to_others(&place) {
                parts.push(format!(
                    "Other users of this machine can read that file. To change it: chmod 600 {}",
                    place.display()
                ));
            }
        }
        for (path, _) in &self.files {
            parts.push(format!("A first file {}", self.folder.join(path).display()));
        }
        parts.join("\n\n")
    }

    pub fn make(&self) -> io::Result<()> {
        if !self.secrets.is_empty() {
            self.add_secrets()?;
        }
        for (path, content) in &self.files {
            let path = self.folder.join(path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            File::create_new(path)?.write_all(content.as_bytes())?;
        }
        Ok(())
    }

    fn add_secrets(&self) -> io::Result<()> {
        let path = self.folder.join(ENV_FILE);
        let old = match fs::read(&path) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut new = String::new();
        if old.last().is_some_and(|last| *last != b'\n') {
            new.push('\n');
        }
        for name in &self.secrets {
            new += &format!("{name}={}\n", password()?);
        }
        // The mode counts only for a new file; an old one keeps what its owner has chosen.
        let mut options = OpenOptions::new();
        options.append(true).create(true).mode(0o600);
        options.open(path)?.write_all(new.as_bytes())
    }
}

fn is_open_to_others(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|about| about.permissions().mode() & 0o077 != 0)
}

/// Letters and digits only: they need no quoting anywhere.
fn password() -> io::Result<String> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    // Greater bytes are thrown away, or the first letters would come more often.
    const FAIR: u8 = (256 / LETTERS.len() * LETTERS.len()) as u8;
    let mut password = String::new();
    let mut source = File::open("/dev/urandom")?;
    while password.len() < PASSWORD_LENGTH {
        let mut bytes = [0; PASSWORD_LENGTH];
        source.read_exact(&mut bytes)?;
        let fair = bytes.iter().filter(|byte| **byte < FAIR);
        let letters = fair.map(|byte| char::from(LETTERS[usize::from(*byte) % LETTERS.len()]));
        password.extend(letters.take(PASSWORD_LENGTH - password.len()));
    }
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/companions-tests");
        let folder = folder.join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_what_is_missing_is_made() {
        let folder = folder("missing");
        fs::write(
            folder.join(".env"),
            "# DB_PASSWORD=no\nexport A_TOKEN=1\nX=2",
        )
        .unwrap();
        let wanted = ["DB_PASSWORD", "A_TOKEN"].map(str::to_owned).to_vec();
        let unset_names = unset(Some(&folder), wanted);
        assert_eq!(unset_names, ["DB_PASSWORD"]);
        fs::write(folder.join("mine.txt"), "mine").unwrap();
        let files = [("mine.txt", "new"), ("www/index.php", "page")];
        let companions = Companions::new(&folder, unset_names.clone(), &files);
        assert!(!companions.describe().contains("mine.txt"));
        companions.make().unwrap();

        let text = fs::read_to_string(folder.join(".env")).unwrap();
        let (old, new) = text.split_once("X=2\nDB_PASSWORD=").unwrap();
        assert!(old.starts_with("# DB_PASSWORD=no\n"));
        assert_eq!(new.trim_end().len(), PASSWORD_LENGTH);
        assert_eq!(fs::read_to_string(folder.join("mine.txt")).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(folder.join("www/index.php")).unwrap(),
            "page"
        );
        assert!(unset(Some(&folder), unset_names).is_empty());
        assert!(Companions::new(&folder, Vec::new(), &files).is_empty());
    }

    #[test]
    fn a_new_file_with_passwords_is_private() {
        let folder = folder("private");
        Companions::new(&folder, vec!["A_PASSWORD".into()], &[])
            .make()
            .unwrap();
        let mode = fs::metadata(folder.join(".env")).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        assert_ne!(password().unwrap(), password().unwrap());
        assert!(is_secret("DB_PASSWORD") && is_secret("api_token") && !is_secret("DB_HOST"));
    }
}
