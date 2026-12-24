//! Numbers and facts for the Statistics page, and what in them deserves attention.

use std::collections::HashMap;

use serde::Deserialize;

use crate::docker::inspect::{Details, Port};
use crate::docker::{self, Answer, command, names, units};

/// One line of `docker system df`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiskUse {
    #[serde(rename = "Type")]
    pub kind: String,
    pub total_count: String,
    pub active: String,
    pub size: String,
    /// "1.2GB (40%)"
    pub reclaimable: String,
}

/// Measures the disk, so it may take long with a lot of data.
pub async fn disk() -> Answer<DiskUse> {
    let command = ["docker", "system", "df", "--format", "{{json .}}"];
    let answer = command::run(&command, command::slow()).await;
    docker::parse_lines(answer).explained().await
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Machine {
    pub server_version: String,
    pub driver: String,
    pub docker_root_dir: String,
    #[serde(rename = "NCPU")]
    pub processors: u32,
    pub mem_total: u64,
    pub operating_system: String,
    pub kernel_version: String,
    pub logging_driver: String,
}

pub async fn machine() -> Result<Machine, String> {
    let command = ["docker", "info", "--format", "{{json .}}"];
    let output = command::run(&command, command::quick()).await;
    docker::parse_lines(output).only("Docker says nothing about itself")
}

/// What every running container uses now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Load {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "CPUPerc")]
    pub cpu: String,
    #[serde(rename = "MemUsage")]
    pub memory: String,
    #[serde(rename = "MemPerc")]
    pub memory_share: String,
    /// Received and sent since the start: "22.9kB / 1.68kB"
    #[serde(rename = "NetIO")]
    pub network: String,
}

impl Load {
    /// 100 is one processor core.
    pub fn cpu_percent(&self) -> f64 {
        percent(&self.cpu)
    }

    /// Share of the limit, or of the whole machine if there is no limit; 1 is all of it.
    pub fn memory_part(&self) -> f64 {
        percent(&self.memory_share) / 100.0
    }

    pub fn memory_bytes(&self) -> f64 {
        let used = self.memory.split('/').next().unwrap_or_default();
        units::size_in_bytes(used.trim())
    }
}

fn percent(text: &str) -> f64 {
    text.trim_end_matches('%').parse().unwrap_or(0.0)
}

pub async fn loads() -> Answer<Load> {
    let command = ["docker", "stats", "--no-stream", "--format", "{{json .}}"];
    docker::parse_lines(command::run(&command, command::quick()).await)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub title: &'static str,
    pub names: Vec<String>,
    pub advice: &'static str,
}

/// What is worth looking at, the most pressing first. `images` are the ids that the names
/// of images stand for now.
pub fn findings(all: &[Details], images: &HashMap<String, String>) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut look = |title, advice, fits: &dyn Fn(&Details) -> Option<String>| {
        let mut names: Vec<String> = all
            .iter()
            .filter_map(|c| Some(format!("{}{}", c.name(), fits(c)?)))
            .collect();
        names.sort();
        if !names.is_empty() {
            found.push(Finding {
                title,
                names,
                advice,
            });
        }
    };
    let yes = |fits: bool| fits.then(String::new);
    look(
        "Ran out of memory",
        "The system has killed the program. Raise the limit or look for a leak.",
        &|c| yes(c.state.out_of_memory),
    );
    look(
        "Health check fails",
        "The program runs but does not work. What the check says is in the details.",
        &|c| {
            let health = c.state.health.as_ref().filter(|_| c.state.running)?;
            (health.status == "unhealthy").then(|| format!(" ({} times)", health.failing_streak))
        },
    );
    look(
        "Restarted by Docker",
        "The program keeps failing. Its log says why.",
        &|c| (c.restart_count > 0).then(|| format!(" ({} times)", c.restart_count)),
    );
    look(
        "Can control the whole machine",
        "It has all rights, or it reaches the Docker socket, the root folder or every process. \
         Whoever breaks in gets everything.",
        &|c| yes(c.controls_machine()),
    );
    look(
        "Reachable from the network",
        "The port is open on every address of this machine, and Docker passes the firewall. \
         Write 127.0.0.1: before the port if only this machine needs it.",
        &|c| {
            let open = c.ports().into_iter().filter(|port| port.is_open);
            let open: Vec<String> = open.map(|port| port.number.to_string()).collect();
            (!open.is_empty()).then(|| format!(" ({})", open.join(", ")))
        },
    );
    look(
        "Shares the network of the machine",
        "All its ports are open, and it reaches services that listen on 127.0.0.1.",
        &|c| yes(c.host.network_mode == "host"),
    );
    look(
        "Runs an older image",
        "Its image has been replaced under the same name. Create the container again to use \
         the new one.",
        &|c| yes(is_outdated(c, images)),
    );
    look(
        "No memory limit",
        "One such container can take all memory of the machine.",
        &|c| yes(c.state.running && c.host.memory == 0),
    );
    look(
        "Log without a size limit",
        "It grows until the disk is full. Set max-size for the json-file log.",
        &|c| yes(c.has_endless_log()),
    );
    look(
        "Will not start by itself",
        "There is no restart policy: after a failure or a reboot it stays stopped.",
        &|c| yes(c.state.running && matches!(c.host.restart_policy.name.as_str(), "no" | "")),
    );
    look(
        "No health check",
        "Docker knows that the program runs, but not whether it works.",
        &|c| yes(c.state.running && !c.has_health_check()),
    );
    found
}

/// The name of its image stands for another image now, usually after a pull or a build.
fn is_outdated(container: &Details, images: &HashMap<String, String>) -> bool {
    // A name with "@sha256:" is not in the list and never moves.
    let id = images.get(&names::with_tag(&container.config.image));
    id.is_some_and(|id| !container.image.is_empty() && *id != container.image)
}

/// A port of this machine and the container behind it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UsedPort {
    pub port: Port,
    pub container: String,
}

/// Ports that containers use now, by number.
pub fn used_ports(all: &[Details]) -> Vec<UsedPort> {
    let mut used: Vec<UsedPort> = all
        .iter()
        .flat_map(|container| {
            container.ports().into_iter().map(|port| UsedPort {
                port,
                container: container.name().to_owned(),
            })
        })
        .collect();
    used.sort();
    used
}

/// Sum of the memory limits of the running containers; nothing if one has no limit.
pub fn promised_memory(all: &[Details]) -> Option<f64> {
    let limits = all.iter().filter(|c| c.state.running);
    let limits: Vec<i64> = limits.map(|c| c.host.memory).collect();
    let is_limited = !limits.is_empty() && limits.iter().all(|limit| *limit > 0);
    is_limited.then(|| limits.iter().map(|limit| *limit as f64).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Details {
        serde_json::from_str(text).unwrap()
    }

    const CARELESS: &str = r#"{"Name":"/web","Image":"sha256:old","RestartCount":4,
        "State":{"Running":true,"OOMKilled":true,"Health":{"Status":"unhealthy","FailingStreak":7}},
        "Config":{"Image":"app"},
        "HostConfig":{"NetworkMode":"host","RestartPolicy":{"Name":"no"},"LogConfig":{"Type":"json-file"}},
        "Mounts":[{"Type":"bind","Source":"/var/run/docker.sock"}],
        "NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"0.0.0.0","HostPort":"8080"},
            {"HostIp":"::","HostPort":"8080"}],"81/tcp":null}}}"#;
    const CAREFUL: &str = r#"{"Name":"/good","Image":"sha256:new","State":{"Running":true},
        "Config":{"Image":"app:latest","Healthcheck":{"Test":["CMD","true"]}},
        "HostConfig":{"Memory":1000,"RestartPolicy":{"Name":"always"},
            "LogConfig":{"Type":"json-file","Config":{"max-size":"10m"}}},
        "NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"127.0.0.1","HostPort":"80"}]}}}"#;

    #[test]
    fn a_careless_container_is_noticed() {
        let images = HashMap::from([("app:latest".to_owned(), "sha256:new".to_owned())]);
        let all = [read(CARELESS), read(CAREFUL)];
        let found = findings(&all, &images);
        assert_eq!(found.len(), 11);
        let only_web = |f: &Finding| f.names.len() == 1 && f.names[0].starts_with("web");
        assert!(found.iter().all(only_web));
        assert_eq!(found[1].names, ["web (7 times)"]);
        assert_eq!(found[2].names, ["web (4 times)"]);
        assert_eq!(found[4].names, ["web (8080)"]);
        assert!(findings(&all[1..], &images).is_empty());
    }

    #[test]
    fn an_image_is_outdated_only_if_its_name_has_moved() {
        let images = HashMap::from([("host:5000/app:latest".to_owned(), "new".to_owned())]);
        let runs = |name: &str, id: &str| {
            let text = format!(r#"{{"Image":"{id}","Config":{{"Image":"{name}"}}}}"#);
            is_outdated(&read(&text), &images)
        };
        assert!(runs("host:5000/app", "old"));
        assert!(!runs("host:5000/app", "new"));
        assert!(!runs("host:5000/app@sha256:123", "old"));
        assert!(!runs("deleted:1", "old"));
    }

    #[test]
    fn ports_and_limits_of_all_containers_are_added_up() {
        let all = [read(CARELESS), read(CAREFUL)];
        let used = used_ports(&all).into_iter();
        let used: Vec<_> = used
            .map(|u| (u.port.number, u.container, u.port.is_open))
            .collect();
        assert_eq!(
            used,
            [
                (80, "good".to_owned(), false),
                (8080, "web".to_owned(), true)
            ]
        );
        assert_eq!(promised_memory(&all), None);
        assert_eq!(promised_memory(&all[1..]), Some(1000.0));
        assert_eq!(promised_memory(&[]), None);
    }

    #[test]
    fn loads_are_numbers() {
        let load = Load {
            name: "web".into(),
            cpu: "1.50%".into(),
            memory: "10MiB / 64MiB".into(),
            memory_share: "15.62%".into(),
            network: String::new(),
        };
        assert_eq!(load.cpu_percent(), 1.5);
        assert_eq!(load.memory_bytes(), 10_485_760.0);
    }
}
