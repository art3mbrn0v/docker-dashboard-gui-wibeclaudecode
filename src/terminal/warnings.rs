//! What a command can break or give away, said before it is started.

use super::explain::Reading;
use crate::docker::risks;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// Data or the safety of this machine are at stake. Otherwise it is only good to know.
    pub is_serious: bool,
    pub text: String,
}

fn serious(text: impl Into<String>) -> Warning {
    let text = text.into();
    Warning {
        is_serious: true,
        text,
    }
}

fn good_to_know(text: impl Into<String>) -> Warning {
    let text = text.into();
    Warning {
        is_serious: false,
        text,
    }
}

/// `is_protected` tells it for the name of a container.
pub fn warnings(reading: &Reading, is_protected: impl Fn(&str) -> bool) -> Vec<Warning> {
    let path: Vec<&str> = reading.path.iter().map(String::as_str).collect();
    // "docker container rm" is the same as "docker rm".
    let command = match &path[..] {
        ["container", rest @ ..] if !rest.is_empty() => rest,
        all => all,
    };
    let mut found = Vec::new();
    if matches!(command, ["stop" | "restart" | "kill" | "rm" | "pause"]) {
        let names = reading.arguments.iter();
        found.extend(names.filter(|name| is_protected(name)).map(|name| {
            serious(format!(
                "{name} is protected, but the protection does not reach into the terminal."
            ))
        }));
    }
    found.extend(about_deleting(command, reading));
    if matches!(command, ["run" | "create"]) {
        found.extend(about_running(reading));
    }
    if command == ["login"] && reading.has("password") {
        found.push(good_to_know(
            "The password stays in the history of the shell. Without this option Docker asks \
             for it.",
        ));
    }
    if matches!(command, ["kill"] | ["compose", "kill"]) {
        found.push(good_to_know(
            "The program gets no time to save its data. The command stop gives it that.",
        ));
    }
    found
}

fn about_deleting(command: &[&str], reading: &Reading) -> Option<Warning> {
    let all = reading.has("all");
    let volumes = reading.has("volumes");
    let text = match command {
        ["rm"] | ["compose", "rm"] if volumes => {
            "Deletes the containers, what was written inside them, and their unnamed volumes."
        }
        ["rm"] | ["compose", "rm"] => {
            "Deletes the containers and what was written inside them. Volumes stay."
        }
        ["compose", "down"] if volumes => {
            "Deletes the containers and the volumes of the project with all their data."
        }
        ["compose", "down"] => {
            return Some(good_to_know(
                "Deletes the containers of the project. Volumes and images stay.",
            ));
        }
        ["volume", "rm"] => "Deletes the data in the volume. It cannot be restored.",
        ["volume", "prune"] if all => {
            "Deletes every volume that no container uses, with its data. It cannot be restored."
        }
        ["volume", "prune"] => {
            "Deletes every unnamed volume that no container uses, with its data."
        }
        // The command "docker container prune" without its first word.
        ["prune"] => "Deletes every stopped container and what was written inside it.",
        ["image", "prune"] if all => {
            return Some(good_to_know(
                "Deletes every image that no container uses. They have to be downloaded or \
                 built again.",
            ));
        }
        ["system", "prune"] => {
            let mut text =
                "Deletes every stopped container, unused networks, the build cache".to_owned();
            text += if all {
                " and every image that no container uses."
            } else {
                " and images without a name."
            };
            if volumes {
                text += " Also unnamed volumes with their data.";
            }
            return Some(serious(text));
        }
        _ => return None,
    };
    Some(serious(text))
}

fn about_running(reading: &Reading) -> Vec<Warning> {
    let mut found = Vec::new();
    if reading.has("privileged") {
        found.push(serious(
            "--privileged: the container can do everything on this machine.",
        ));
    }
    let is_host = |name| reading.values(name).any(|value| value == "host");
    if is_host("network") || is_host("net") {
        found.push(good_to_know(
            "The container uses the network of this machine directly, with all its ports.",
        ));
    }
    let folders = reading.values("volume").chain(reading.values("mount"));
    let controls = folders.map(source).any(risks::gives_control)
        || reading.values("cap-add").any(risks::is_strong_right)
        || is_host("pid");
    if controls {
        found.push(serious(
            "With this folder, socket or right the container controls the whole machine.",
        ));
    }
    for port in reading.values("publish").filter_map(open_port) {
        found.push(good_to_know(format!(
            "Everybody in your network can reach port {port}. For this machine only write \
             127.0.0.1:{port}:…",
        )));
    }
    if reading.values("env").any(is_secret) {
        found.push(good_to_know(
            "The secret stays in the history of the shell and in docker inspect. A file with \
             --env-file keeps it out of the history.",
        ));
    }
    found
}

/// The folder of this machine in "/data:/inside:ro" or "type=bind,source=/data,target=/inside".
fn source(mount: &str) -> &str {
    let named = mount.split(',').find_map(|part| {
        part.strip_prefix("source=")
            .or_else(|| part.strip_prefix("src="))
    });
    named.unwrap_or_else(|| mount.split(':').next().unwrap_or_default())
}

/// The port of this machine, if no address limits it. "80" alone takes a free one.
fn open_port(publish: &str) -> Option<&str> {
    let publish = publish.strip_prefix("0.0.0.0:").unwrap_or(publish);
    let (port, inside) = publish.split_once(':')?;
    let is_port = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    (is_port(port) && !port.contains('.') && !inside.contains(':')).then_some(port)
}

fn is_secret(variable: &str) -> bool {
    let Some((name, value)) = variable.split_once('=') else {
        return false;
    };
    let name = name.to_uppercase();
    let words = ["PASS", "SECRET", "TOKEN", "KEY"];
    !value.is_empty() && words.iter().any(|word| name.contains(word))
}

impl Reading {
    fn has(&self, option: &str) -> bool {
        let mut options = self.options.iter();
        options.any(|(name, value)| name == option && value != "false")
    }

    fn values<'a>(&'a self, option: &'a str) -> impl Iterator<Item = &'a str> {
        let options = self.options.iter();
        options
            .filter(move |(name, _)| name == option)
            .map(|(_, value)| value.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::explain::tests::read;

    fn texts(command: &str) -> String {
        let found = warnings(&read(command), |name| name == "db");
        let line = |warning: &Warning| {
            let mark = if warning.is_serious { "! " } else { "" };
            format!("{mark}{}", warning.text)
        };
        found.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn harmless_commands_have_no_warning() {
        for command in [
            "",
            "ps",
            "run --rm -it busybox sh",
            "run -p 127.0.0.1:8080:80 -p 80 -v data:/data -e MODE=test nginx",
            "stop web",
        ] {
            assert_eq!(texts(command), "", "{command}");
        }
    }

    #[test]
    fn losing_data_is_said_before() {
        assert!(texts("compose down").starts_with("Deletes the containers of the project."));
        assert!(texts("compose down -v").starts_with("! Deletes the containers and the volumes"));
        assert!(texts("compose down --volumes=false").contains("Volumes and images stay"));
        assert!(texts("stop web db").starts_with("! db is protected"));
    }

    #[test]
    fn opening_the_machine_is_said_before() {
        assert!(texts("run --privileged nginx").starts_with("! --privileged"));
        for mount in [
            "-v /:/host",
            "-v /var/run/docker.sock:/var/run/docker.sock",
            "-v=/:/host:ro",
            "--cap-add SYS_ADMIN",
        ] {
            assert!(texts(&format!("run {mount} x")).contains("whole machine"));
        }
        assert!(texts("run -p 8080:80 nginx").contains("reach port 8080"));
        assert!(texts("run -p 0.0.0.0:81:80 nginx").contains("reach port 81"));
        assert!(texts("run -e DB_PASSWORD=x nginx").contains("history of the shell"));
    }
}
