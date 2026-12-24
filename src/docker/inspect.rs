//! Everything `docker inspect` knows about containers: how they were set up and how they
//! are doing. The names of the fields are Docker's own.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::answer::{Answer, or_default, parse_lines};
use super::{COMPOSE_PROJECT, command, helper, risks};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Details {
    pub id: String,
    /// With a slash in front, see [`Details::name`].
    name: String,
    pub created: String,
    /// Id of the image; the name is in [`Config`].
    pub image: String,
    pub restart_count: u32,
    pub state: State,
    pub config: Config,
    #[serde(rename = "HostConfig")]
    pub host: Host,
    #[serde(deserialize_with = "or_default")]
    pub mounts: Vec<Mount>,
    #[serde(rename = "NetworkSettings")]
    network: NetworkSettings,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct State {
    pub status: String,
    pub running: bool,
    #[serde(rename = "OOMKilled")]
    pub out_of_memory: bool,
    pub exit_code: i32,
    /// Why Docker could not start it.
    pub error: String,
    pub started_at: String,
    pub finished_at: String,
    /// Nothing without a health check.
    pub health: Option<Health>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Health {
    /// "starting", "healthy" or "unhealthy"
    pub status: String,
    pub failing_streak: u32,
    /// The last few runs, the newest one at the end.
    #[serde(deserialize_with = "or_default")]
    log: Vec<HealthRun>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct HealthRun {
    output: String,
}

impl Health {
    /// What the check printed last.
    pub fn last_output(&self) -> &str {
        self.log.last().map_or("", |run| run.output.trim())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Config {
    pub image: String,
    pub user: String,
    #[serde(deserialize_with = "or_default")]
    pub entrypoint: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub cmd: Vec<String>,
    /// "NAME=value"
    #[serde(deserialize_with = "or_default")]
    pub env: Vec<String>,
    pub healthcheck: Option<HealthCheck>,
    #[serde(deserialize_with = "or_default")]
    labels: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HealthCheck {
    /// Begins with "CMD" or "CMD-SHELL"; "NONE" switches the check of the image off.
    #[serde(deserialize_with = "or_default")]
    pub test: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Host {
    /// Bytes; 0 is no limit.
    pub memory: i64,
    /// Billionths of a processor core; 0 is no limit.
    pub nano_cpus: i64,
    #[serde(deserialize_with = "or_default")]
    pub pids_limit: i64,
    pub privileged: bool,
    pub network_mode: String,
    pub pid_mode: String,
    pub restart_policy: RestartPolicy,
    pub log_config: LogConfig,
    #[serde(deserialize_with = "or_default")]
    pub cap_add: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct RestartPolicy {
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LogConfig {
    #[serde(rename = "Type")]
    pub driver: String,
    #[serde(deserialize_with = "or_default")]
    config: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Mount {
    /// "volume", "bind" or "tmpfs"
    #[serde(rename = "Type")]
    pub kind: String,
    /// Name of the volume; empty for folders.
    pub name: String,
    pub source: String,
    pub destination: String,
    #[serde(rename = "RW")]
    pub writable: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct NetworkSettings {
    #[serde(deserialize_with = "or_default")]
    ports: BTreeMap<String, Option<Vec<Binding>>>,
    #[serde(deserialize_with = "or_default")]
    networks: BTreeMap<String, Endpoint>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Binding {
    host_ip: String,
    host_port: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Endpoint {
    #[serde(rename = "IPAddress")]
    address: String,
    /// Names under which the other containers of the network find this one.
    #[serde(rename = "DNSNames", deserialize_with = "or_default")]
    names: Vec<String>,
}

/// A port of this machine that leads into a container.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Port {
    pub number: u16,
    /// "80/tcp"
    pub inside: String,
    /// Reachable from other machines, not only from this one.
    pub is_open: bool,
}

/// A network the container is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub network: String,
    /// Empty while the container does not run.
    pub address: String,
    pub names: Vec<String>,
}

impl Details {
    pub fn name(&self) -> &str {
        self.name.trim_start_matches('/')
    }

    /// The Compose project; empty without one.
    pub fn project(&self) -> &str {
        self.label(COMPOSE_PROJECT)
    }

    /// Its name in the compose file; empty without one.
    pub fn service(&self) -> &str {
        self.label("com.docker.compose.service")
    }

    fn label(&self, name: &str) -> &str {
        self.config.labels.get(name).map_or("", String::as_str)
    }

    /// The compose files it was made from; none without Compose.
    pub fn compose_files(&self) -> Vec<&str> {
        let files = self.label("com.docker.compose.project.config_files");
        files.split(',').filter(|file| !file.is_empty()).collect()
    }

    /// The folder where relative paths of these files begin.
    pub fn compose_folder(&self) -> &str {
        self.label("com.docker.compose.project.working_dir")
    }

    /// Services that Compose starts first, with the condition it waits for.
    pub fn depends_on(&self) -> Vec<(&str, &str)> {
        let label = self.label("com.docker.compose.depends_on");
        let parts = label.split(',').filter(|part| !part.is_empty());
        parts
            .map(|part| {
                // "db:service_healthy:true"
                let mut fields = part.split(':');
                let service = fields.next().unwrap_or_default();
                (service, fields.next().unwrap_or("service_started"))
            })
            .collect()
    }

    /// Ports of this machine that lead here. The same port on IPv4 and IPv6 is one.
    pub fn ports(&self) -> Vec<Port> {
        let mut ports: Vec<Port> = Vec::new();
        for (inside, bindings) in &self.network.ports {
            for binding in bindings.iter().flatten() {
                let Ok(number) = binding.host_port.parse() else {
                    continue;
                };
                let host = binding.host_ip.as_str();
                let is_local = host.starts_with("127.") || host == "::1";
                let known = ports
                    .iter_mut()
                    .find(|port| port.number == number && port.inside == *inside);
                match known {
                    Some(port) => port.is_open |= !is_local,
                    None => ports.push(Port {
                        number,
                        inside: inside.clone(),
                        is_open: !is_local,
                    }),
                }
            }
        }
        ports.sort();
        ports
    }

    pub fn networks(&self) -> Vec<Membership> {
        let networks = self.network.networks.iter();
        networks
            .map(|(network, endpoint)| Membership {
                network: network.clone(),
                address: endpoint.address.clone(),
                names: endpoint.names.clone(),
            })
            .collect()
    }

    /// Whether Docker can tell if the program works.
    pub fn has_health_check(&self) -> bool {
        let check = self.config.healthcheck.as_ref();
        check.is_some_and(|check| !matches!(check.test.first().map(String::as_str), Some("NONE")))
    }

    /// Whoever breaks into it gets the whole machine.
    pub fn controls_machine(&self) -> bool {
        let rights = &self.host.cap_add;
        self.host.privileged
            || self.host.pid_mode == "host"
            || self.mounts.iter().any(|m| risks::gives_control(&m.source))
            || rights.iter().any(|right| risks::is_strong_right(right))
    }

    /// The log is a file that grows without an end.
    pub fn has_endless_log(&self) -> bool {
        let log = &self.host.log_config;
        log.driver == "json-file" && !log.config.contains_key("max-size")
    }

    /// The program with its arguments, the way Docker starts it.
    pub fn command(&self) -> String {
        let parts = self.config.entrypoint.iter().chain(&self.config.cmd);
        parts.map(String::as_str).collect::<Vec<_>>().join(" ")
    }
}

/// Looks at these containers. One that has just disappeared is left out.
pub async fn inspect(ids: &[&str]) -> Answer<Details> {
    if ids.is_empty() {
        return Answer {
            rows: Vec::new(),
            problem: None,
        };
    }
    let mut command = vec!["docker", "inspect", "--type=container"];
    command.push("--format={{json .}}");
    command.extend(ids);
    let mut output = command::run(&command, command::quick()).await;
    output.problem = output.problem.and_then(without_missing);
    parse_lines(output)
}

/// The same for all containers, stopped ones included.
pub async fn inspect_all() -> Answer<Details> {
    let command = ["docker", "ps", "--all", "--quiet"];
    let ids = command::run(&command, command::quick()).await;
    if let Some(problem) = ids.problem {
        return Answer::failed(problem);
    }
    let mut answer = inspect(&ids.text.lines().collect::<Vec<_>>()).await;
    answer.rows.retain(|c| c.label(helper::LABEL).is_empty());
    answer
}

/// A container may be deleted between the list and the look at it; that is no problem.
fn without_missing(problem: String) -> Option<String> {
    let lines = problem.lines();
    let left: Vec<&str> = lines
        .filter(|line| !line.to_lowercase().contains("no such container"))
        .collect();
    (!left.is_empty()).then(|| left.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = r#"{"Id":"97f8","Name":"/demo-web-1","RestartCount":2,
        "State":{"Status":"running","Running":true,"OOMKilled":false,"ExitCode":0,"Health":
            {"Status":"unhealthy","FailingStreak":3,"Log":[{"Output":"old"},{"Output":"refused\n"}]}},
        "Config":{"Image":"nginx:alpine","Entrypoint":["/start.sh"],"Cmd":["nginx","-g","daemon off;"],
            "Env":null,"Healthcheck":{"Test":["CMD","true"]},"Labels":{
            "com.docker.compose.project":"demo","com.docker.compose.service":"web",
            "com.docker.compose.depends_on":"db:service_healthy:true,cache:service_started:false"}},
        "HostConfig":{"Memory":0,"PidsLimit":null,"CapAdd":null,"LogConfig":{"Type":"json-file","Config":null}},
        "Mounts":null,
        "NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"0.0.0.0","HostPort":"8080"},
            {"HostIp":"::","HostPort":"8080"}],"443/tcp":null,"81/tcp":[{"HostIp":"127.0.0.1","HostPort":"81"}]},
            "Networks":{"demo_default":{"IPAddress":"172.18.0.2","DNSNames":["demo-web-1","web"]}}}}"#;

    #[test]
    fn a_container_is_read_with_its_empty_places() {
        let web: Details = serde_json::from_str(WEB).unwrap();
        assert_eq!(
            (web.name(), web.project(), web.service()),
            ("demo-web-1", "demo", "web")
        );
        assert_eq!(
            web.depends_on(),
            [("db", "service_healthy"), ("cache", "service_started")]
        );
        assert_eq!(web.command(), "/start.sh nginx -g daemon off;");
        assert_eq!(web.state.health.as_ref().unwrap().last_output(), "refused");
        assert!(web.has_health_check() && web.has_endless_log() && !web.controls_machine());
        assert_eq!(web.networks()[0].address, "172.18.0.2");
        let empty: Details = serde_json::from_str("{}").unwrap();
        assert!(empty.depends_on().is_empty() && !empty.has_health_check());
    }

    #[test]
    fn a_port_is_listed_once_and_marked_if_open() {
        let web: Details = serde_json::from_str(WEB).unwrap();
        let ports: Vec<_> = web
            .ports()
            .into_iter()
            .map(|p| (p.number, p.inside, p.is_open))
            .collect();
        assert_eq!(
            ports,
            [
                (81, "81/tcp".to_owned(), false),
                (8080, "80/tcp".to_owned(), true)
            ]
        );
    }

    #[test]
    fn a_container_that_has_gone_is_no_problem() {
        let gone = "Error response from daemon: No such container: 1";
        assert_eq!(without_missing(gone.into()), None);
        let both = format!("{gone}\npermission denied");
        assert_eq!(without_missing(both).as_deref(), Some("permission denied"));
    }
}
