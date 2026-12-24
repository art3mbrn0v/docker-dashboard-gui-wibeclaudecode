//! The timers in systemd: one for every task that is on, and one common service that
//! starts this program for a task.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::Task;
use crate::docker::command;

const PREFIX: &str = "docker-service-gui-";
const SERVICE: &str = "docker-service-gui@.service";
/// systemd answers at once, unless something is wrong with it.
const LIMIT: Duration = Duration::from_secs(20);
/// The Docker that is meant must be the same as in the window.
const DOCKER_VARIABLES: [&str; 3] = ["DOCKER_HOST", "DOCKER_CONTEXT", "DOCKER_CONFIG"];

fn timer_name(id: &str) -> String {
    format!("{PREFIX}{id}.timer")
}

pub struct Clock {
    /// Where the user's own units are.
    folder: PathBuf,
    /// What the timers start.
    program: PathBuf,
}

impl Clock {
    pub fn new(config_dir: &Path, program: &Path) -> Self {
        Self {
            folder: config_dir.join("systemd/user"),
            program: program.to_owned(),
        }
    }

    /// The program that does the work.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Makes the timers match the tasks. Only timers of this program are touched, and
    /// nothing is done if they match already.
    pub async fn set(&self, tasks: &[Task]) -> Result<(), String> {
        let wanted = self.wanted(tasks);
        let old = self.existing().map_err(|e| self.explain(&e))?;
        if wanted == old {
            return Ok(());
        }
        let gone: Vec<&String> = old
            .keys()
            .filter(|name| !wanted.contains_key(*name))
            .collect();
        let gone_timers: Vec<&str> = gone
            .iter()
            .map(|name| name.as_str())
            .filter(|name| name.ends_with(".timer"))
            .collect();
        if !gone_timers.is_empty() {
            systemctl(&["disable", "--now"], &gone_timers).await?;
        }
        let write = || -> io::Result<()> {
            fs::create_dir_all(&self.folder)?;
            for name in &gone {
                fs::remove_file(self.folder.join(name))?;
            }
            for (name, text) in &wanted {
                if old.get(name) != Some(text) {
                    fs::write(self.folder.join(name), text)?;
                }
            }
            Ok(())
        };
        write().map_err(|e| self.explain(&e))?;
        systemctl(&["daemon-reload"], &[]).await?;
        let changed: Vec<&str> = wanted
            .iter()
            .filter(|(name, text)| name.ends_with(".timer") && old.get(*name) != Some(*text))
            .map(|(name, _)| name.as_str())
            .collect();
        if !changed.is_empty() {
            systemctl(&["enable"], &changed).await?;
            // A running timer would keep its old time.
            systemctl(&["restart"], &changed).await?;
        }
        Ok(())
    }

    fn explain(&self, e: &io::Error) -> String {
        format!("Cannot write timers in {}: {e}", self.folder.display())
    }

    /// Name and text of every file there should be.
    fn wanted(&self, tasks: &[Task]) -> BTreeMap<String, String> {
        let on = tasks.iter().filter(|task| task.is_on && task.is_valid());
        let mut files: BTreeMap<String, String> =
            on.map(|task| (timer_name(&task.id), timer(task))).collect();
        if !files.is_empty() {
            files.insert(SERVICE.to_owned(), self.service());
        }
        files
    }

    fn existing(&self) -> io::Result<BTreeMap<String, String>> {
        let mut files = BTreeMap::new();
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(files),
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_mine = name == SERVICE || (name.starts_with(PREFIX) && name.ends_with(".timer"));
            if is_mine {
                files.insert(name, fs::read_to_string(entry.path())?);
            }
        }
        Ok(files)
    }

    fn service(&self) -> String {
        let mut environment = String::new();
        for name in DOCKER_VARIABLES {
            if let Ok(value) = std::env::var(name) {
                let line = quote(&format!("{name}={value}"));
                environment += &format!("Environment={line}\n");
            }
        }
        // In a command line "$" would be a variable as well.
        let program = quote(&self.program.to_string_lossy()).replace('$', "$$");
        format!(
            "# Written by Docker Services, changes will be lost.\n\
             [Unit]\n\
             Description=Task of Docker Services\n\
             \n\
             [Service]\n\
             Type=oneshot\n\
             ExecStart={program} --run-task %i\n\
             {environment}\
             TimeoutStartSec=30min\n\
             NoNewPrivileges=yes\n"
        )
    }
}

fn timer(task: &Task) -> String {
    format!(
        "# Written by Docker Services, changes will be lost.\n\
         [Unit]\n\
         Description=Docker Services: {}\n\
         \n\
         [Timer]\n\
         OnCalendar={}\n\
         AccuracySec=5s\n\
         Persistent={}\n\
         Unit=docker-service-gui@{}.service\n\
         \n\
         [Install]\n\
         WantedBy=timers.target\n",
        task.title(),
        task.calendar(),
        task.work.is_made_up_for(),
        task.id
    )
}

/// One word of a systemd file, whatever it contains.
fn quote(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    let text = text.replace('%', "%%").replace('\n', "\\n");
    format!("\"{text}\"")
}

async fn systemctl(verb: &[&str], units: &[&str]) -> Result<(), String> {
    let command = [&["systemctl", "--user"], verb, units].concat();
    let done = command::run(&command, LIMIT).await.done();
    done.map_err(|problem| format!("The clock of the system does not work: {problem}"))
}

#[derive(Deserialize)]
struct Timer {
    unit: String,
    /// Microseconds since 1970; nothing for a timer that is over.
    next: Option<i64>,
}

/// When the tasks come next, in seconds since 1970, by the id of the task.
pub async fn next_times() -> BTreeMap<String, i64> {
    let pattern = format!("{PREFIX}*");
    let command = [
        "systemctl",
        "--user",
        "list-timers",
        "--all",
        "--output=json",
    ];
    let command = [&command[..], &[&pattern]].concat();
    let output = command::run(&command, LIMIT).await;
    parse_times(&output.text)
}

fn parse_times(text: &str) -> BTreeMap<String, i64> {
    let timers: Vec<Timer> = serde_json::from_str(text).unwrap_or_default();
    let pairs = timers.into_iter().filter_map(|timer| {
        let id = timer.unit.strip_prefix(PREFIX)?.strip_suffix(".timer")?;
        let next = timer.next.filter(|next| *next > 0)?;
        Some((id.to_owned(), next / 1_000_000))
    });
    pairs.collect()
}

/// Whether timers of the user also run while nobody is signed in. `None` if unknown.
pub async fn runs_without_sign_in() -> Option<bool> {
    let user = std::env::var("USER").ok()?;
    let command = [
        "loginctl",
        "show-user",
        &user,
        "--property=Linger",
        "--value",
    ];
    let output = command::run(&command, LIMIT).await;
    match output.text.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::task;
    use super::super::{Target, Work};
    use super::*;

    #[test]
    fn only_tasks_that_are_on_get_a_timer() {
        let clock = Clock::new(Path::new("/c"), Path::new("/home/a b/100%/$gui"));
        let stop = task("a1", Work::Stop, Some(Target::Project("demo".into())));
        let mut off = task("b2", Work::ClearCache, None);
        off.is_on = false;
        let broken = task("../c", Work::ClearCache, None);
        let files = clock.wanted(&[stop, off.clone(), broken]);
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["docker-service-gui-a1.timer", SERVICE]);
        let timer = &files["docker-service-gui-a1.timer"];
        assert!(timer.contains("Description=Docker Services: Stop project demo\n"));
        assert!(timer.contains("OnCalendar=*-*-* 03:05:00\nAccuracySec=5s\nPersistent=false\n"));
        let line = "ExecStart=\"/home/a b/100%%/$$gui\" --run-task %i\n";
        assert!(files[SERVICE].contains(line), "{}", files[SERVICE]);
        assert!(clock.wanted(&[off]).is_empty());
    }

    #[test]
    fn the_next_time_is_read() {
        let text = r#"[
            {"next":1798675200000000,"unit":"docker-service-gui-a1.timer","activates":"x"},
            {"next":null,"unit":"docker-service-gui-b2.timer"},
            {"next":5000000,"unit":"other.timer"}]"#;
        let times = parse_times(text);
        assert_eq!(
            times.into_iter().collect::<Vec<_>>(),
            [("a1".to_owned(), 1_798_675_200)]
        );
        assert!(parse_times("no json").is_empty());
    }
}
