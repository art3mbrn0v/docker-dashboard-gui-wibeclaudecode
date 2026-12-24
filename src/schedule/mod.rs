//! Work that is done at a certain time, also while the window is closed.
//!
//! The clock is systemd's: every task has a timer of the user, which starts this program
//! with `--run-task ID`. `units` writes the timers, `runner` does the work, `page` is the
//! section in the window.

mod page;
mod runner;
mod task_dialog;
mod units;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use page::SchedulePage;
pub use runner::run_task;
pub use units::Clock;

use crate::docker::names::check_name;
use crate::settings::store::Store;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    ClearCache,
    Start,
    Stop,
    Restart,
    /// Pulls the images again and makes the containers new if there is a newer one.
    Renew,
}

impl Work {
    /// Whether it interrupts containers, which protected ones must not suffer.
    fn interrupts(self) -> bool {
        matches!(self, Self::Stop | Self::Restart | Self::Renew)
    }

    /// Whether it should still be done after a time when the machine was off. Stopping
    /// something in the morning because it was missed at night would only surprise.
    fn is_made_up_for(self) -> bool {
        matches!(self, Self::ClearCache | Self::Renew)
    }
}

/// By name: the id changes when a container is made again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Container(String),
    /// All containers of a Compose project.
    Project(String),
}

impl Target {
    fn name(&self) -> &str {
        match self {
            Self::Container(name) | Self::Project(name) => name,
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Container(name) => name.clone(),
            Self::Project(name) => format!("project {name}"),
        }
    }
}

const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    /// The hour of the time has no meaning then.
    Hour,
    Day,
    /// 0 is Monday.
    Week(usize),
    /// "2026-12-31"
    Once(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Digits and small letters; it is a part of file names.
    pub id: String,
    pub work: Work,
    /// Nothing for the build cache.
    pub target: Option<Target>,
    pub repeat: Repeat,
    pub hour: u8,
    pub minute: u8,
    pub is_on: bool,
}

impl Task {
    /// The file may have been changed by hand, and its texts get into files of systemd.
    fn is_valid(&self) -> bool {
        let id_fits = |c: char| c.is_ascii_digit() || c.is_ascii_lowercase();
        let has_target = match &self.target {
            Some(target) => check_name(target.name()).as_deref() == Ok(target.name()),
            None => self.work == Work::ClearCache,
        };
        let has_day = match &self.repeat {
            Repeat::Hour | Repeat::Day => true,
            Repeat::Week(day) => *day < DAYS.len(),
            Repeat::Once(date) => {
                date.len() == 10 && date.chars().all(|c| c.is_ascii_digit() || c == '-')
            }
        };
        !self.id.is_empty()
            && self.id.chars().all(id_fits)
            && has_target
            && has_day
            && self.hour < 24
            && self.minute < 60
    }

    /// "Stop web"
    pub fn title(&self) -> String {
        let target = self.target.as_ref().map(Target::describe);
        let target = target.unwrap_or_default();
        match self.work {
            Work::ClearCache => "Clear the build cache".to_owned(),
            Work::Start => format!("Start {target}"),
            Work::Stop => format!("Stop {target}"),
            Work::Restart => format!("Restart {target}"),
            Work::Renew => format!("Newest image for {target}"),
        }
    }

    /// "Every Monday at 03:00"
    pub fn when(&self) -> String {
        let time = format!("{:02}:{:02}", self.hour, self.minute);
        match &self.repeat {
            Repeat::Hour => format!("Every hour at minute {:02}", self.minute),
            Repeat::Day => format!("Every day at {time}"),
            Repeat::Week(day) => {
                format!("Every {} at {time}", DAYS.get(*day).unwrap_or(&"?"))
            }
            Repeat::Once(date) => format!("Once, {date} at {time}"),
        }
    }

    /// The same for systemd.
    fn calendar(&self) -> String {
        let time = format!("{:02}:{:02}:00", self.hour, self.minute);
        match &self.repeat {
            Repeat::Hour => format!("*-*-* *:{:02}:00", self.minute),
            Repeat::Day => format!("*-*-* {time}"),
            Repeat::Week(day) => {
                format!(
                    "{} *-*-* {time}",
                    DAYS.get(*day).map_or("", |day| &day[..3])
                )
            }
            Repeat::Once(date) => format!("{date} {time}"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    tasks: Vec<Task>,
}

/// The tasks as the user has made them.
pub struct Schedule {
    store: Store<Saved>,
}

impl Schedule {
    pub fn load(config_dir: &Path) -> Self {
        Self {
            store: Store::load(config_dir, "schedule.json"),
        }
    }

    pub fn problem(&self) -> Option<&str> {
        self.store.problem.as_deref()
    }

    pub fn tasks(&self) -> Vec<Task> {
        self.store.get().tasks.clone()
    }

    pub fn get(&self, id: &str) -> Option<Task> {
        self.tasks().into_iter().find(|task| task.id == id)
    }

    pub fn add(&self, task: Task) -> Result<(), String> {
        self.store.update(|saved| saved.tasks.push(task))
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.store
            .update(|saved| saved.tasks.retain(|task| task.id != id))
    }

    pub fn switch(&self, id: &str, is_on: bool) -> Result<(), String> {
        self.store.update(|saved| {
            for task in saved.tasks.iter_mut().filter(|task| task.id == id) {
                task.is_on = is_on;
            }
        })
    }

    /// A container has another name now.
    pub fn rename(&self, old: &str, new: &str) -> Result<bool, String> {
        let old = Some(Target::Container(old.to_owned()));
        let is_meant = |task: &Task| task.target == old;
        if self.store.problem.is_some() || !self.tasks().iter().any(is_meant) {
            return Ok(false);
        }
        self.store.update(|saved| {
            for task in saved.tasks.iter_mut().filter(|task| task.target == old) {
                task.target = Some(Target::Container(new.to_owned()));
            }
        })?;
        Ok(true)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::settings::store::tests::empty_dir;

    pub fn task(id: &str, work: Work, target: Option<Target>) -> Task {
        Task {
            id: id.to_owned(),
            work,
            target,
            repeat: Repeat::Day,
            hour: 3,
            minute: 5,
            is_on: true,
        }
    }

    fn web() -> Option<Target> {
        Some(Target::Container("web".to_owned()))
    }

    #[test]
    fn times_are_told_to_people_and_to_systemd() {
        let mut task = task("a1", Work::Stop, web());
        assert_eq!(task.title(), "Stop web");
        for (repeat, when, calendar) in [
            (Repeat::Day, "Every day at 03:05", "*-*-* 03:05:00"),
            (Repeat::Hour, "Every hour at minute 05", "*-*-* *:05:00"),
            (
                Repeat::Week(6),
                "Every Sunday at 03:05",
                "Sun *-*-* 03:05:00",
            ),
            (
                Repeat::Once("2026-12-31".into()),
                "Once, 2026-12-31 at 03:05",
                "2026-12-31 03:05:00",
            ),
        ] {
            task.repeat = repeat;
            assert!(task.is_valid());
            assert_eq!((&*task.when(), &*task.calendar()), (when, calendar));
        }
    }

    #[test]
    fn a_task_from_a_changed_file_is_checked() {
        let good = task("a1", Work::Stop, web());
        assert!(good.is_valid());
        let evil = "2026-12-31\nExec".to_owned();
        for bad in [
            Task {
                id: "../x".into(),
                ..good.clone()
            },
            Task {
                target: None,
                ..good.clone()
            },
            Task {
                target: Some(Target::Project("--all".into())),
                ..good.clone()
            },
            Task {
                repeat: Repeat::Week(7),
                ..good.clone()
            },
            Task {
                repeat: Repeat::Once(evil),
                ..good.clone()
            },
            Task {
                hour: 24,
                ..good.clone()
            },
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
        }
    }

    #[test]
    fn tasks_are_remembered_and_follow_a_new_name() {
        let dir = empty_dir("schedule");
        let schedule = Schedule::load(&dir);
        schedule.add(task("a", Work::Stop, web())).unwrap();
        schedule.add(task("b", Work::ClearCache, None)).unwrap();
        schedule.switch("b", false).unwrap();
        assert!(schedule.rename("web", "front").unwrap());
        assert!(!schedule.rename("web", "other").unwrap());
        let again = Schedule::load(&dir);
        assert_eq!(again.get("a").unwrap().title(), "Stop front");
        assert!(!again.get("b").unwrap().is_on);
        again.remove("a").unwrap();
        assert_eq!(Schedule::load(&dir).tasks().len(), 1);
    }
}
