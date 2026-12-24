//! Does the work of one task. This runs without a window, started by systemd.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Schedule, Target, Task, Work};
use crate::docker::inspect::{Details, inspect_all};
use crate::docker::{build_cache, command};
use crate::settings::notifications_wanted;
use crate::settings::protection::Protection;
use crate::ui::now;
use crate::watch::notify;

/// Pulling a large image over a slow line takes long. systemd has the last word.
const LIMIT: Duration = Duration::from_secs(25 * 60);

/// How a task went the last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// Seconds since 1970.
    pub time: i64,
    /// Nothing if all went well.
    pub problem: Option<String>,
}

/// Every task has a file of its own, because two may run at the same time.
fn outcome_file(config_dir: &Path, id: &str) -> PathBuf {
    let folder = config_dir.join("docker-service-gui/last-runs");
    folder.join(format!("{id}.json"))
}

pub fn last_outcome(config_dir: &Path, id: &str) -> Option<Outcome> {
    let text = fs::read_to_string(outcome_file(config_dir, id)).ok()?;
    serde_json::from_str(&text).ok()
}

/// For a task that is deleted.
pub fn forget_outcome(config_dir: &Path, id: &str) {
    // It may never have run.
    let _ = fs::remove_file(outcome_file(config_dir, id));
}

/// Does the task with this id and remembers how it went. Returns whether it went well.
pub async fn run_task(config_dir: &Path, id: &str) -> bool {
    let schedule = Schedule::load(config_dir);
    let Some(task) = schedule.get(id).filter(Task::is_valid) else {
        eprintln!("{}", schedule.problem().unwrap_or("There is no such task"));
        return false;
    };
    println!("{}", task.title());
    let problem = work(&task, &Protection::load(config_dir)).await.err();
    println!("{}", problem.as_deref().unwrap_or("Done"));
    let outcome = Outcome {
        time: now(),
        problem,
    };
    if let Err(e) = save(config_dir, id, &outcome) {
        eprintln!("cannot remember the result: {e}");
    }
    if let Some(problem) = &outcome.problem
        && notifications_wanted(config_dir)
    {
        notify::about_task(&task.title(), problem).await;
    }
    outcome.problem.is_none()
}

fn save(config_dir: &Path, id: &str, outcome: &Outcome) -> std::io::Result<()> {
    let file = outcome_file(config_dir, id);
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, serde_json::to_string(outcome)?)
}

async fn work(task: &Task, protection: &Protection) -> Result<(), String> {
    let Some(target) = &task.target else {
        let freed = build_cache::clear().await?;
        println!("Freed {freed}");
        return Ok(());
    };
    let all = inspect_all().await;
    let containers: Vec<&Details> = all
        .rows
        .iter()
        .filter(|container| match target {
            Target::Container(name) => container.name() == name,
            Target::Project(name) => container.project() == name,
        })
        .collect();
    if containers.is_empty() {
        let problem = format!("There is no {}", target.describe());
        return Err(all.problem.unwrap_or(problem));
    }
    if task.work.interrupts() {
        let is_protected = |c: &&&Details| protection.is_protected(c.name());
        if let Some(container) = containers.iter().find(is_protected) {
            return Err(format!(
                "{} is protected, so nothing was done",
                container.name()
            ));
        }
    }
    for command in commands(task.work, target, &containers)? {
        println!("{}", command.join(" "));
        command::run(&command, LIMIT).await.done()?;
    }
    Ok(())
}

fn commands(
    work: Work,
    target: &Target,
    containers: &[&Details],
) -> Result<Vec<Vec<String>>, String> {
    let verb = match work {
        Work::Start => "start",
        Work::Stop => "stop",
        Work::Restart => "restart",
        Work::ClearCache => return Ok(Vec::new()),
        Work::Renew => return renew(containers),
    };
    let words = |words: &[&str]| words.iter().map(|&word| word.to_owned()).collect();
    Ok(vec![match target {
        Target::Container(name) => words(&["docker", verb, name]),
        // Compose finds the containers by their labels, without the file.
        Target::Project(name) => words(&["docker", "compose", "--project-name", name, verb]),
    }])
}

/// Compose makes only those containers again whose image or settings have changed. What is
/// stopped stays stopped.
fn renew(containers: &[&Details]) -> Result<Vec<Vec<String>>, String> {
    let first = containers[0];
    let files = first.compose_files();
    if files.is_empty() {
        return Err(format!(
            "{} was not made by Compose, so nobody knows how to make it again",
            first.name()
        ));
    }
    // These are labels, and an image can set them too. Compose would also take a file from
    // another server.
    let folder = first.compose_folder();
    let is_local = |path: &&str| Path::new(path).is_absolute();
    if !files.iter().all(is_local) || !(folder.is_empty() || is_local(&folder)) {
        return Err(format!(
            "The compose file of {} is not on this machine: {}",
            first.name(),
            files.join(", ")
        ));
    }
    let mut compose: Vec<String> = ["docker", "compose", "--project-name", first.project()]
        .map(str::to_owned)
        .to_vec();
    if !folder.is_empty() {
        compose.extend(["--project-directory".to_owned(), folder.to_owned()]);
    }
    for file in files {
        compose.extend(["--file".to_owned(), file.to_owned()]);
    }
    // A service may have several containers.
    let services = |fits: fn(&Details) -> bool| -> BTreeSet<&str> {
        let fitting = containers.iter().filter(|container| fits(container));
        fitting.map(|container| container.service()).collect()
    };
    let running = services(|container| container.state.running);
    let mut stopped = services(|_| true);
    stopped.retain(|service| !running.contains(service));

    let command = |options: &[&str], services: &BTreeSet<&str>| -> Vec<String> {
        // The names come from labels, which an image can set too: they are no options.
        let words = options.iter().chain(&["--"]).chain(services);
        let words = words.map(|&word| word.to_owned());
        compose.iter().cloned().chain(words).collect()
    };
    // What is built here has no image to pull.
    let pull = ["pull", "--ignore-buildable", "--quiet"];
    let mut commands = vec![command(&pull, &services(|_| true))];
    for (services, start) in [(running, "--detach"), (stopped, "--no-start")] {
        if !services.is_empty() {
            // Other services stay as they are.
            commands.push(command(&["up", start, "--no-deps"], &services));
        }
    }
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(service: &str, running: bool) -> Details {
        let text = format!(
            r#"{{"Name":"/demo-{service}-1","State":{{"Running":{running}}},"Config":{{"Labels":{{
            "com.docker.compose.project":"demo","com.docker.compose.service":"{service}",
            "com.docker.compose.project.config_files":"/a/compose.yml,/a/more.yml",
            "com.docker.compose.project.working_dir":"/a"}}}}}}"#
        );
        serde_json::from_str(&text).unwrap()
    }

    fn joined(commands: Result<Vec<Vec<String>>, String>) -> Vec<String> {
        commands.unwrap().iter().map(|c| c.join(" ")).collect()
    }

    #[test]
    fn work_becomes_commands() {
        let made = container("web", true);
        let off = container("job", false);
        let web = Target::Container("demo-web-1".into());
        let demo = Target::Project("demo".into());
        assert_eq!(
            joined(commands(Work::Stop, &web, &[&made])),
            ["docker stop demo-web-1"]
        );
        assert_eq!(
            joined(commands(Work::Start, &demo, &[&made])),
            ["docker compose --project-name demo start"]
        );
        let compose = "docker compose --project-name demo --project-directory /a \
                       --file /a/compose.yml --file /a/more.yml";
        assert_eq!(
            joined(commands(Work::Renew, &web, &[&made])),
            [
                format!("{compose} pull --ignore-buildable --quiet -- web"),
                format!("{compose} up --detach --no-deps -- web")
            ]
        );
        assert_eq!(
            joined(commands(Work::Renew, &demo, &[&made, &off]))[1..],
            [
                format!("{compose} up --detach --no-deps -- web"),
                format!("{compose} up --no-start --no-deps -- job")
            ]
        );
        let alone = serde_json::from_str(r#"{"Name":"/x"}"#).unwrap();
        assert!(commands(Work::Renew, &web, &[&alone]).is_err());
    }

    #[test]
    fn labels_cannot_bring_a_file_from_another_server() {
        for file in [
            "oci://evil.example/app",
            "https://evil.example/app.git",
            "x.yml",
        ] {
            let text = format!(
                r#"{{"Name":"/x","Config":{{"Labels":{{"com.docker.compose.project":"x",
                "com.docker.compose.project.config_files":"/a/compose.yml,{file}"}}}}}}"#
            );
            let container = serde_json::from_str(&text).unwrap();
            let problem = renew(&[&container]).unwrap_err();
            assert!(problem.contains("is not on this machine"), "{problem}");
        }
    }
}
