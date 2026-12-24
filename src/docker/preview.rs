//! What is known about a compose file before it is started: which containers it may replace,
//! what in it deserves a second look, and which ports are taken already.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, TcpListener};

use serde::Deserialize;

use super::answer::or_default;
use super::inspect::{Details, inspect_all};
use super::projects::{includes_foreign_parts, read_compose};
use super::risks;

pub struct Preview {
    /// Names of the containers it has made, stopped ones included.
    pub containers: Vec<String>,
    /// One line for each thing to know before.
    pub notes: Vec<String>,
}

/// Nothing is fetched or started by this.
pub async fn preview(file: &str) -> Result<Preview, String> {
    let resolved = read_compose(file, None, &["config", "--format", "json"]).await;
    let text = resolved.text.clone();
    let all = inspect_all().await.rows;
    match resolved.done() {
        Err(problem) if includes_foreign_parts(&problem) => {
            let mine = all.iter().filter(|c| c.compose_files().contains(&file));
            return Ok(Preview {
                containers: mine.map(|c| c.name().to_owned()).collect(),
                notes: vec![
                    "It includes parts from another server. They are fetched now, and nobody \
                     has looked at them"
                        .to_owned(),
                ],
            });
        }
        other => other?,
    }
    let names = ["ps", "--all", "--format", "{{.Name}}"];
    let names = read_compose(file, None, &names).await;
    let containers: Vec<String> = names.text.lines().map(str::to_owned).collect();
    names.done()?;
    // If the text is not understood, the start itself will tell what is wrong.
    let resolved: Resolved = serde_json::from_str(&text).unwrap_or_default();
    let mut notes = resolved.risks();
    // Another machine has other ports.
    if std::env::var_os("DOCKER_HOST").is_none() {
        notes.extend(resolved.taken_ports(&all, &containers));
    }
    Ok(Preview { containers, notes })
}

/// A compose file the way Docker understands it: `docker compose config --format json`.
#[derive(Default, Deserialize)]
struct Resolved {
    #[serde(default)]
    services: BTreeMap<String, Service>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Service {
    privileged: bool,
    #[serde(deserialize_with = "or_default")]
    cap_add: Vec<String>,
    network_mode: String,
    pid: String,
    #[serde(deserialize_with = "or_default")]
    volumes: Vec<Mount>,
    #[serde(deserialize_with = "or_default")]
    ports: Vec<Published>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Mount {
    source: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Published {
    host_ip: String,
    /// Empty if Docker chooses a free one.
    published: String,
    protocol: String,
}

impl Published {
    fn is_open(&self) -> bool {
        !self.published.is_empty() && matches!(self.host_ip.as_str(), "" | "0.0.0.0" | "::")
    }

    /// Whether some program of this machine listens there.
    fn is_taken(&self, port: u16) -> bool {
        let address = self.host_ip.parse::<IpAddr>();
        let address = address.unwrap_or(Ipv4Addr::UNSPECIFIED.into());
        // Other errors, like a missing right, say nothing about the port.
        TcpListener::bind((address, port)).is_err_and(|e| e.kind() == ErrorKind::AddrInUse)
    }
}

impl Service {
    fn controls_machine(&self) -> bool {
        self.privileged
            || self.pid == "host"
            || self
                .cap_add
                .iter()
                .any(|right| risks::is_strong_right(right))
            || self.volumes.iter().any(|m| risks::gives_control(&m.source))
    }
}

impl Resolved {
    fn risks(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (name, service) in &self.services {
            if service.controls_machine() {
                lines.push(format!("{name} can control this whole machine"));
            }
            if service.network_mode == "host" {
                lines.push(format!("{name} uses the network of this machine directly"));
            }
            let open = service.ports.iter().filter(|port| port.is_open());
            let open: Vec<&str> = open.map(|port| port.published.as_str()).collect();
            if !open.is_empty() {
                let ports = open.join(", ");
                lines.push(format!(
                    "{name} can be reached from your network, port {ports}"
                ));
            }
        }
        lines
    }

    /// Services that cannot start because of a port. `mine` are the containers of this file,
    /// which hold their ports already.
    fn taken_ports(&self, all: &[Details], mine: &[String]) -> Vec<String> {
        let holder = |number: u16| {
            let mut all = all.iter().filter(|container| container.state.running);
            all.find(|c| c.ports().iter().any(|port| port.number == number))
        };
        let mut lines = Vec::new();
        for (name, service) in &self.services {
            for port in service.ports.iter().filter(|port| port.protocol != "udp") {
                // A range like "8000-8010" is left to Docker.
                let Ok(number) = port.published.parse() else {
                    continue;
                };
                let by = match holder(number) {
                    Some(container) if mine.iter().any(|name| name == container.name()) => continue,
                    _ if !port.is_taken(number) => continue,
                    Some(container) => container.name(),
                    None => "another program",
                };
                lines.push(format!(
                    "{name} cannot start: port {number} is used by {by}"
                ));
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_judged_by_its_services() {
        let text = r#"{"name":"demo","services":{
            "agent":{"image":"a","volumes":[{"type":"bind","source":"/var/run/docker.sock"}],
                "network_mode":"host"},
            "db":{"image":"b","volumes":null,"ports":[
                {"target":5432,"published":"5432","host_ip":"127.0.0.1"},{"target":1}]},
            "root":{"cap_add":["SYS_ADMIN"]},
            "web":{"image":"c","ports":[{"target":80,"published":"8080"},
                {"target":443,"published":"8443","host_ip":"0.0.0.0"}]}}}"#;
        let resolved: Resolved = serde_json::from_str(text).unwrap();
        assert_eq!(
            resolved.risks(),
            [
                "agent can control this whole machine",
                "agent uses the network of this machine directly",
                "root can control this whole machine",
                "web can be reached from your network, port 8080, 8443",
            ]
        );
    }

    #[test]
    fn taken_ports_are_named_unless_they_are_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let text = format!(
            r#"{{"services":{{"web":{{"ports":[
                {{"published":"{port}","host_ip":"127.0.0.1","protocol":"tcp"}},
                {{"published":"{port}","host_ip":"127.0.0.1","protocol":"udp"}},
                {{"published":"8000-8010"}},{{"target":80}}]}}}}}}"#
        );
        let resolved: Resolved = serde_json::from_str(&text).unwrap();
        let container = format!(
            r#"{{"Name":"/other","State":{{"Running":true}},"NetworkSettings":{{"Ports":
                {{"80/tcp":[{{"HostIp":"127.0.0.1","HostPort":"{port}"}}]}}}}}}"#
        );
        let all = [serde_json::from_str::<Details>(&container).unwrap()];
        let line = |by: &str| format!("web cannot start: port {port} is used by {by}");
        assert_eq!(resolved.taken_ports(&[], &[]), [line("another program")]);
        assert_eq!(resolved.taken_ports(&all, &[]), [line("other")]);
        assert!(resolved.taken_ports(&all, &["other".to_owned()]).is_empty());
        drop(listener);
        assert!(resolved.taken_ports(&[], &[]).is_empty());
    }
}
