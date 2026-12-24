//! Image registries and signing in to them.
//!
//! Signing in is done by `docker login`, so the terminal and this window share it, and
//! this program never stores a password. The password goes to Docker through its standard
//! input: arguments of a program are visible to other users of the machine.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use adw::gtk::glib;
use serde::{Deserialize, Serialize};

use super::command::Setup;
use super::{Answer, command};

/// Docker's own short name of Docker Hub.
pub const HUB: &str = "docker.io";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    pub address: String,
    pub description: String,
    /// Empty if nobody is signed in.
    pub user: String,
    pub signed_in: bool,
}

/// What this program remembers about a registry. Passwords are never here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRegistry {
    pub address: String,
    #[serde(default)]
    pub description: String,
}

impl Registry {
    pub fn is_hub(&self) -> bool {
        self.address == HUB
    }
}

/// The parts of Docker's `config.json` that say who is signed in.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DockerConfig {
    auths: HashMap<String, Auth>,
    /// Name of the program that keeps the passwords, if there is one.
    creds_store: String,
    cred_helpers: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Auth {
    auth: String,
}

fn config_file() -> PathBuf {
    let dir = std::env::var_os("DOCKER_CONFIG")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| glib::home_dir().join(".docker"), PathBuf::from);
    dir.join("config.json")
}

fn read_config() -> Result<DockerConfig, String> {
    let file = config_file();
    match fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text)
            // The text of the error may quote the file, so only the place is shown.
            .map_err(|e| {
                format!(
                    "Cannot read {}: line {}, column {}",
                    file.display(),
                    e.line(),
                    e.column()
                )
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DockerConfig::default()),
        Err(e) => Err(format!("Cannot read {}: {e}", file.display())),
    }
}

/// Whether Docker keeps passwords in a protected store instead of its text file.
pub fn has_password_store() -> bool {
    read_config().is_ok_and(|config| !config.creds_store.is_empty())
}

/// Docker Hub, the saved registries, and those signed in from the terminal.
pub async fn list(saved: Vec<SavedRegistry>) -> Answer<Registry> {
    let config = match read_config() {
        Ok(config) => config,
        Err(problem) => {
            return Answer {
                rows: merge(saved, &BTreeMap::new()),
                problem: Some(problem),
            };
        }
    };
    let mut users = users_in_file(&config);
    let mut problem = None;
    for helper in config.helpers() {
        match users_in_store(helper).await {
            Ok(found) => users.extend(found),
            Err(e) => problem = Some(e),
        }
    }
    Answer {
        rows: merge(saved, &users),
        problem,
    }
}

impl DockerConfig {
    /// Names of the programs that keep passwords, each once.
    fn helpers(&self) -> BTreeSet<&str> {
        let all = self.cred_helpers.values().chain([&self.creds_store]);
        all.map(String::as_str)
            .filter(|name| !name.is_empty() && !name.contains('/'))
            .collect()
    }
}

/// Addresses and users that a password store knows.
async fn users_in_store(helper: &str) -> Result<BTreeMap<String, String>, String> {
    let program = format!("docker-credential-{helper}");
    let output = command::run(&[&program, "list"], command::quick()).await;
    match serde_json::from_str::<HashMap<String, String>>(&output.text) {
        Ok(found) if output.problem.is_none() => {
            let found = found.into_iter();
            Ok(found.map(|(a, user)| (short_address(&a), user)).collect())
        }
        _ => Err(format!("{program} does not say who is signed in")),
    }
}

fn users_in_file(config: &DockerConfig) -> BTreeMap<String, String> {
    config
        .auths
        .iter()
        // With a password store the entries here are empty marks.
        .filter(|(_, auth)| !auth.auth.is_empty())
        .map(|(address, auth)| (short_address(address), user_of(&auth.auth)))
        .collect()
}

/// The name from "name:password" in base64. The password is dropped right here.
fn user_of(auth: &str) -> String {
    let bytes = glib::base64_decode(auth);
    let end = bytes.iter().position(|b| *b == b':').unwrap_or(0);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn merge(saved: Vec<SavedRegistry>, users: &BTreeMap<String, String>) -> Vec<Registry> {
    let row = |address: String, description: String| Registry {
        signed_in: users.contains_key(&address),
        user: users.get(&address).cloned().unwrap_or_default(),
        address,
        description,
    };
    let mut rows = vec![row(HUB.into(), "Docker Hub (hub.docker.com)".into())];
    rows.extend(saved.into_iter().map(|r| row(r.address, r.description)));
    for address in users.keys() {
        if !rows.iter().any(|r| r.address == *address) {
            rows.push(row(address.clone(), "Signed in from the terminal".into()));
        }
    }
    rows
}

/// "https://index.docker.io/v1/" and "hub.docker.com" as "docker.io",
/// "https://registry.local:5000/" as "registry.local:5000".
fn short_address(text: &str) -> String {
    let text = text.trim();
    let text = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let host = text.split('/').next().unwrap_or_default().to_lowercase();
    match host.as_str() {
        "docker.io" | "index.docker.io" | "registry-1.docker.io" | "hub.docker.com" => HUB.into(),
        _ => host,
    }
}

/// The address as Docker needs it, or what is wrong with it.
pub fn check_address(text: &str) -> Result<String, &'static str> {
    let address = short_address(text);
    let (host, port) = match address.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (address.as_str(), None),
    };
    let host_fits = host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    let port_fits = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0));
    if address.is_empty() {
        Err("Enter the address of the registry")
    } else if !host_fits || !port_fits {
        Err("The address looks like registry.example.com or registry.local:5000")
    } else if !host.contains('.') && port.is_none() && host != "localhost" {
        // Docker takes such a name for a user of Docker Hub, not for a registry.
        Err("A short name needs a port, for example registry:5000")
    } else {
        Ok(address)
    }
}

/// Signs in through Docker, which checks the password with the registry.
pub async fn sign_in(address: &str, user: &str, password: &str) -> Result<(), String> {
    close_config_file()?;
    let user = format!("--username={user}");
    let mut command = vec!["docker", "login", &user, "--password-stdin"];
    if address != HUB {
        command.push(address);
    }
    let setup = Setup {
        input: Some(password),
        ..Setup::default()
    };
    let output = command::run_with(&command, setup, command::quick()).await;
    output.problem.map_or(Ok(()), Err)
}

pub async fn sign_out(address: &str) -> Result<(), String> {
    let mut command = vec!["docker", "logout"];
    if address != HUB {
        command.push(address);
    }
    let output = command::run(&command, command::quick()).await;
    output.problem.map_or(Ok(()), Err)
}

/// Without a password store the password ends up in Docker's file, and Docker keeps
/// the permissions of an existing one. So nobody else may read it.
fn close_config_file() -> Result<(), String> {
    let file = config_file();
    let Ok(data) = fs::metadata(&file) else {
        return Ok(()); // Docker creates it closed.
    };
    if data.permissions().mode() & 0o077 == 0 {
        return Ok(());
    }
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("Cannot close {} from other users: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_cleaned_and_checked() {
        for (typed, clean) in [
            ("https://Registry.Example.com/", "registry.example.com"),
            ("registry.local:5000", "registry.local:5000"),
            ("localhost:5000/v2/", "localhost:5000"),
            ("hub.docker.com", HUB),
            ("https://index.docker.io/v1/", HUB),
            ("registry:5000", "registry:5000"),
        ] {
            assert_eq!(check_address(typed).as_deref(), Ok(clean), "{typed}");
        }
        for wrong in [
            "",
            "-u.example.com",
            "a b.com",
            "host:port",
            "host:0",
            "registry",
        ] {
            assert!(check_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn users_are_read_without_passwords() {
        // demo:secret:with:colons
        let text = r#"{"auths":{
            "https://index.docker.io/v1/":{"auth":"ZGVtbzpzZWNyZXQ6d2l0aDpjb2xvbnM="},
            "registry.local:5000":{}
        },"plugins":{}}"#;
        let config: DockerConfig = serde_json::from_str(text).unwrap();
        let users = users_in_file(&config);
        assert_eq!(users, BTreeMap::from([(HUB.to_owned(), "demo".to_owned())]));
    }

    #[test]
    fn hub_is_first_and_unknown_sign_ins_are_listed() {
        let saved = vec![SavedRegistry {
            address: "registry.local:5000".into(),
            description: "Office".into(),
        }];
        let users = BTreeMap::from([
            ("registry.local:5000".to_owned(), "me".to_owned()),
            ("ghcr.io".to_owned(), "other".to_owned()),
        ]);
        let rows = merge(saved, &users);
        let short: Vec<_> = rows
            .iter()
            .map(|r| (r.address.as_str(), r.user.as_str(), r.signed_in))
            .collect();
        assert_eq!(
            short,
            [
                (HUB, "", false),
                ("registry.local:5000", "me", true),
                ("ghcr.io", "other", true)
            ]
        );
    }

    #[test]
    fn every_password_store_is_asked_once() {
        let text = r#"{"credsStore":"pass","credHelpers":{"a":"pass","b":"ecr-login","c":"../evil","d":""}}"#;
        let config: DockerConfig = serde_json::from_str(text).unwrap();
        assert_eq!(config.helpers(), BTreeSet::from(["ecr-login", "pass"]));
    }
}
