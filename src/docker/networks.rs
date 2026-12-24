//! Networks and the containers in them.

use std::collections::HashMap;

use serde::Deserialize;

use super::answer::{Answer, parse_lines};
use super::{COMPOSE_PROJECT, command};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub project: String,
    /// "172.18.0.0/16"; empty if Docker does not manage the addresses.
    pub subnet: String,
    /// No way out to the internet.
    pub internal: bool,
    /// Names of the containers in it, stopped ones included.
    pub containers: Vec<String>,
}

impl Network {
    /// Docker makes these itself and does not allow deleting them.
    pub fn is_built_in(&self) -> bool {
        matches!(self.name.as_str(), "bridge" | "host" | "none")
    }
}

#[derive(Deserialize)]
struct Details {
    id: String,
    name: String,
    driver: String,
    internal: bool,
    labels: Option<HashMap<String, String>>,
    subnets: Option<Vec<Subnet>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Subnet {
    #[serde(default)]
    subnet: String,
}

#[derive(Deserialize)]
struct Membership {
    name: String,
    networks: String,
}

const DETAILS: &str = r#"{"id":{{json .Id}},"name":{{json .Name}},"driver":{{json .Driver}},"internal":{{json .Internal}},"labels":{{json .Labels}},"subnets":{{json .IPAM.Config}}}"#;
/// `docker network inspect` leaves out stopped containers, which also need their network.
const MEMBERSHIPS: &[&str] = &[
    "docker",
    "container",
    "ls",
    "-a",
    "--format",
    r#"{"name":{{json .Names}},"networks":{{json .Networks}}}"#,
];

pub async fn networks() -> Answer<Network> {
    let ids = command::run(&["docker", "network", "ls", "--quiet"], command::quick()).await;
    if let Some(problem) = ids.problem {
        return Answer::failed(problem).explained().await;
    }
    let mut command = vec!["docker", "network", "inspect", "--format", DETAILS];
    command.extend(ids.text.lines());
    let details = parse_lines::<Details>(command::run(&command, command::quick()).await);
    let members = parse_lines::<Membership>(command::run(MEMBERSHIPS, command::quick()).await);
    let rows = details.rows.into_iter();
    let answer = Answer {
        rows: rows.map(|network| network.with(&members.rows)).collect(),
        problem: details.problem.or(members.problem),
    };
    answer.explained().await
}

impl Details {
    fn with(self, members: &[Membership]) -> Network {
        let is_in = |member: &&Membership| member.networks.split(',').any(|n| n == self.name);
        let containers = members.iter().filter(is_in);
        let subnets = self.subnets.unwrap_or_default().into_iter();
        let labels = self.labels.unwrap_or_default();
        Network {
            containers: containers.map(|member| member.name.clone()).collect(),
            project: labels.get(COMPOSE_PROJECT).cloned().unwrap_or_default(),
            subnet: subnets.map(|s| s.subnet).collect::<Vec<_>>().join(", "),
            id: self.id,
            name: self.name,
            driver: self.driver,
            internal: self.internal,
        }
    }
}

pub async fn create_network(name: &str) -> Result<(), String> {
    let command = ["docker", "network", "create", name];
    command::run(&command, command::quick()).await.done()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containers_are_matched_by_the_whole_name() {
        let details: Details = serde_json::from_str(
            r#"{"id":"1","name":"front","driver":"bridge","internal":false,
                "labels":{"com.docker.compose.project":"demo"},
                "subnets":[{"Subnet":"172.18.0.0/16"},{"Subnet":"fd00::/64"}]}"#,
        )
        .unwrap();
        let member = |name: &str, networks: &str| Membership {
            name: name.into(),
            networks: networks.into(),
        };
        let network = details.with(&[member("web", "back,front"), member("db", "front_2")]);
        assert_eq!(network.containers, ["web"]);
        assert_eq!(network.project, "demo");
        assert_eq!(network.subnet, "172.18.0.0/16, fd00::/64");
        assert!(!network.is_built_in());
    }
}
