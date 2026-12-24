//! Containers: their list, their state, what can be done with them, what they use.

use serde::Deserialize;

use super::answer::{Answer, parse_lines, short_error};
use super::command;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
    /// Compose project; empty for containers started with `docker run`.
    pub project: String,
    pub created: String,
    /// Not empty for a container that this program has made to read a volume.
    helper: String,
    /// Filled in by the watcher; Docker's list does not tell.
    #[serde(skip)]
    pub stopped_on_purpose: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Good,
    Bad,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
    Remove,
}

impl Action {
    pub fn title(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::Restart => "Restart",
            Self::Remove => "Delete",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            // Without force: Docker itself refuses to remove a running container.
            Self::Remove => "rm",
        }
    }
}

impl Container {
    /// What makes sense to do in the current state.
    pub fn actions(&self) -> &'static [Action] {
        match self.state.as_str() {
            "running" | "restarting" | "paused" => &[Action::Stop, Action::Restart],
            "removing" => &[],
            _ => &[Action::Start, Action::Remove],
        }
    }

    pub fn health(&self) -> Health {
        match self.state.as_str() {
            "running" if self.status.contains("(unhealthy)") => Health::Bad,
            "running" => Health::Good,
            "restarting" | "dead" => Health::Bad,
            // Stopping by force also leaves an exit code, but it is not a failure.
            "exited" if self.stopped_on_purpose => Health::Idle,
            // 143 is a normal stop: the program ended on Docker's SIGTERM.
            "exited"
                if !self.status.starts_with("Exited (0)")
                    && !self.status.starts_with("Exited (143)") =>
            {
                Health::Bad
            }
            _ => Health::Idle,
        }
    }
}

/// Fields are listed one by one: asking for all of them makes Docker measure
/// the disk usage of every container, which is slow.
const CONTAINERS: &[&str] = &[
    "docker",
    "ps",
    "-a",
    "--format",
    r#"{"id":{{json .ID}},"name":{{json .Names}},"image":{{json .Image}},"state":{{json .State}},"status":{{json .Status}},"ports":{{json .Ports}},"project":{{json (.Label "com.docker.compose.project")}},"created":{{json .CreatedAt}},"helper":{{json (.Label "local.lab.docker-service-gui.helper")}}}"#,
];

pub async fn containers() -> Answer<Container> {
    let output = command::run(CONTAINERS, command::quick()).await;
    let mut answer: Answer<Container> = parse_lines(output);
    answer.rows.retain(|container| container.helper.is_empty());
    answer.explained().await
}

/// Starts, stops, restarts or deletes one container.
pub async fn act(action: Action, id: &str) -> Result<(), String> {
    let output = command::run(&["docker", action.command(), id], command::slow()).await;
    match output.problem {
        None => Ok(()),
        Some(problem) if output.timed_out => {
            let problem = format!("{problem}. Docker may still finish it later");
            Err(command::explain(problem).await)
        }
        Some(problem) => Err(short_error(&problem)),
    }
}

pub async fn rename(id: &str, name: &str) -> Result<(), String> {
    let command = ["docker", "rename", id, name];
    command::run(&command, command::quick()).await.done()
}

/// Resources one container uses now. Docker needs about a second to measure them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Usage {
    /// 100% is one processor core.
    #[serde(rename = "CPUPerc")]
    pub cpu: String,
    /// "used / limit"; without a limit the second number is all memory of the machine.
    #[serde(rename = "MemUsage")]
    pub memory: String,
    #[serde(rename = "MemPerc")]
    pub memory_share: String,
    #[serde(rename = "NetIO")]
    pub network: String,
    #[serde(rename = "BlockIO")]
    pub disk: String,
    #[serde(rename = "PIDs")]
    pub processes: String,
}

impl Usage {
    /// Docker answers with zeros for a stopped container.
    pub fn is_running(&self) -> bool {
        self.processes != "0" && self.processes != "--"
    }
}

pub async fn usage(id: &str) -> Result<Usage, String> {
    let format = "{{json .}}";
    let command = ["docker", "stats", "--no-stream", "--format", format, id];
    let output = command::run(&command, command::quick()).await;
    parse_lines(output).only("Docker did not measure this container")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(state: &str, status: &str) -> Container {
        Container {
            id: "97f8ef137e07".into(),
            name: "web".into(),
            image: "app:1".into(),
            state: state.into(),
            status: status.into(),
            ports: String::new(),
            project: String::new(),
            created: String::new(),
            helper: String::new(),
            stopped_on_purpose: false,
        }
    }

    #[test]
    fn health_follows_state_and_exit_code() {
        let health = |state, status| container(state, status).health();
        assert_eq!(health("running", "Up 2 hours (healthy)"), Health::Good);
        assert_eq!(health("running", "Up 2 hours (unhealthy)"), Health::Bad);
        assert_eq!(health("exited", "Exited (0) 1 hour ago"), Health::Idle);
        assert_eq!(health("exited", "Exited (143) 1 hour ago"), Health::Idle);
        assert_eq!(health("exited", "Exited (3) 1 hour ago"), Health::Bad);
        assert_eq!(health("created", "Created"), Health::Idle);
        let mut forced = container("exited", "Exited (137) 1 hour ago");
        assert_eq!(forced.health(), Health::Bad);
        forced.stopped_on_purpose = true;
        assert_eq!(forced.health(), Health::Idle);
    }

    #[test]
    fn actions_follow_the_state() {
        let actions = |state| container(state, "").actions();
        assert_eq!(actions("running"), [Action::Stop, Action::Restart]);
        assert_eq!(actions("restarting"), [Action::Stop, Action::Restart]);
        assert_eq!(actions("exited"), [Action::Start, Action::Remove]);
        assert_eq!(actions("created"), [Action::Start, Action::Remove]);
        assert_eq!(actions("removing"), []);
    }

    #[test]
    fn parses_usage() {
        let text = r#"{"BlockIO":"61.4kB / 36.9kB","CPUPerc":"0.10%","Container":"x","ID":"97f8ef137e07","MemPerc":"16.62%","MemUsage":"10.64MiB / 64MiB","Name":"web","NetIO":"22.9kB / 1.68kB","PIDs":"13"}"#;
        let usage: Usage = serde_json::from_str(text).unwrap();
        assert_eq!(usage.memory, "10.64MiB / 64MiB");
        assert_eq!(usage.disk, "61.4kB / 36.9kB");
        assert!(usage.is_running());
    }
}
