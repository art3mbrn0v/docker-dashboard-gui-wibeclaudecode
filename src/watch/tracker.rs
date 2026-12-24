//! Decides which Docker events are trouble. No windows and no processes here,
//! only events in and incidents out.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::docker::helper;

/// So many crashes within `LOOP_SECONDS` are reported once as a loop.
const LOOP_CRASHES: usize = 3;
const LOOP_SECONDS: i64 = 300;
/// A container that ran out of memory dies right after the event about it.
const OOM_SECONDS: i64 = 10;
/// Signals for "reload" or "write a report"; they do not mean that someone stops it.
const HARMLESS_SIGNALS: [&str; 3] = ["1", "10", "12"];

/// One line of `docker events`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Event {
    action: String,
    actor: Actor,
    #[serde(rename = "time")]
    pub time: i64,
    #[serde(rename = "timeNano")]
    pub time_nano: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Actor {
    #[serde(rename = "ID")]
    id: String,
    attributes: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub id: String,
    pub name: String,
    pub time: i64,
    pub text: String,
    /// Part of a crash loop that was reported already.
    pub repeated: bool,
}

/// What is known about the containers. All keys are short ids, as in `docker ps`.
#[derive(Debug, Default)]
pub struct Tracker {
    /// Someone asked it to stop and it has not ended yet.
    stopping: HashSet<String>,
    stopped_on_purpose: HashSet<String>,
    out_of_memory: HashMap<String, i64>,
    crashes: HashMap<String, Vec<i64>>,
}

impl Tracker {
    pub fn is_stopped_on_purpose(&self, id: &str) -> bool {
        self.stopped_on_purpose.contains(id)
    }

    pub fn event(&mut self, event: &Event) -> Option<Trouble> {
        let id: String = event.actor.id.chars().take(12).collect();
        let attribute = |name: &str| event.actor.attributes.get(name).map(String::as_str);
        if attribute(helper::LABEL).is_some() {
            return None;
        }
        let mut repeated = false;
        let text = match event.action.as_str() {
            "kill" => {
                if !HARMLESS_SIGNALS.contains(&attribute("signal").unwrap_or_default()) {
                    self.stopping.insert(id);
                }
                return None;
            }
            "oom" => {
                self.out_of_memory.insert(id, event.time);
                return None;
            }
            "start" => {
                self.stopping.remove(&id);
                self.stopped_on_purpose.remove(&id);
                return None;
            }
            "destroy" => {
                self.forget(&id);
                return None;
            }
            "die" => {
                let oom = self.out_of_memory.remove(&id);
                if self.stopping.remove(&id) {
                    self.crashes.remove(&id);
                    self.stopped_on_purpose.insert(id);
                    return None;
                }
                let code = attribute("exitCode").unwrap_or("?");
                let reason = if oom.is_some_and(|at| event.time - at <= OOM_SECONDS) {
                    "ran out of memory".to_owned()
                } else if matches!(code, "0" | "143") {
                    // It finished its work, or was asked to end from inside.
                    return None;
                } else {
                    format!("stopped with exit code {code}")
                };
                let crashes = self.crashes.entry(id.clone()).or_default();
                crashes.retain(|at| event.time - at < LOOP_SECONDS);
                crashes.push(event.time);
                repeated = crashes.len() > LOOP_CRASHES;
                if crashes.len() >= LOOP_CRASHES {
                    format!(
                        "keeps failing, {} times in 5 minutes: {reason}",
                        crashes.len()
                    )
                } else {
                    reason
                }
            }
            "health_status: unhealthy" => "does not pass its health check".to_owned(),
            _ => return None,
        };
        Some(Trouble {
            name: attribute("name").unwrap_or(&id).to_owned(),
            id,
            time: event.time,
            text,
            repeated,
        })
    }

    fn forget(&mut self, id: &str) {
        self.stopping.remove(id);
        self.stopped_on_purpose.remove(id);
        self.out_of_memory.remove(id);
        self.crashes.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "97f8ef137e07aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn send(
        tracker: &mut Tracker,
        time: i64,
        action: &str,
        key: &str,
        value: &str,
    ) -> Option<Trouble> {
        let line = format!(
            r#"{{"Type":"container","Action":"{action}","Actor":{{"ID":"{ID}","Attributes":{{"name":"web","{key}":"{value}"}}}},"scope":"local","time":{time},"timeNano":{time}000000000}}"#
        );
        tracker.event(&serde_json::from_str(&line).unwrap())
    }

    #[test]
    fn crash_is_trouble() {
        let mut t = Tracker::default();
        let trouble = send(&mut t, 100, "die", "exitCode", "3").unwrap();
        assert_eq!(trouble.name, "web");
        assert_eq!(trouble.id, "97f8ef137e07");
        assert_eq!(trouble.text, "stopped with exit code 3");
        assert!(!t.is_stopped_on_purpose("97f8ef137e07"));
    }

    #[test]
    fn stop_on_purpose_is_not_trouble_even_with_an_exit_code() {
        let mut t = Tracker::default();
        send(&mut t, 100, "kill", "signal", "15");
        assert_eq!(send(&mut t, 110, "die", "exitCode", "137"), None);
        assert!(t.is_stopped_on_purpose("97f8ef137e07"));
        send(&mut t, 120, "start", "image", "app");
        assert!(!t.is_stopped_on_purpose("97f8ef137e07"));
        assert!(send(&mut t, 130, "die", "exitCode", "137").is_some());
    }

    #[test]
    fn reload_signal_does_not_hide_a_later_crash() {
        let mut t = Tracker::default();
        send(&mut t, 100, "kill", "signal", "1");
        assert!(send(&mut t, 110, "die", "exitCode", "1").is_some());
    }

    #[test]
    fn finished_job_is_not_trouble() {
        let mut t = Tracker::default();
        assert_eq!(send(&mut t, 100, "die", "exitCode", "0"), None);
    }

    #[test]
    fn memory_and_health_are_named() {
        let mut t = Tracker::default();
        send(&mut t, 100, "oom", "image", "app");
        let trouble = send(&mut t, 101, "die", "exitCode", "137").unwrap();
        assert_eq!(trouble.text, "ran out of memory");
        // An old event about memory does not explain a crash much later.
        send(&mut t, 1000, "oom", "image", "app");
        let trouble = send(&mut t, 2000, "die", "exitCode", "1").unwrap();
        assert_eq!(trouble.text, "stopped with exit code 1");
        let trouble = send(&mut t, 2001, "health_status: unhealthy", "image", "app").unwrap();
        assert_eq!(trouble.text, "does not pass its health check");
        assert_eq!(
            send(&mut t, 2002, "health_status: healthy", "image", "app"),
            None
        );
    }

    #[test]
    fn loop_is_reported_once() {
        let mut t = Tracker::default();
        let mut crash = |time| send(&mut t, time, "die", "exitCode", "3").unwrap();
        assert!(!crash(100).text.contains("keeps failing"));
        crash(110);
        let third = crash(120);
        assert!(third.text.starts_with("keeps failing, 3 times"));
        assert!(!third.repeated);
        assert!(crash(130).repeated);
        // Much later it is news again.
        let later = crash(1000);
        assert_eq!(later.text, "stopped with exit code 3");
        assert!(!later.repeated);
    }
}
