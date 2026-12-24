//! What `docker inspect` knows about one container, in words.

use adw::gtk::{self, glib};
use adw::prelude::*;

use crate::docker::inspect::{self, Details, Mount};
use crate::docker::units;
use crate::ui::{error_message, line, margins, message, scroll, stack_of, with_header};

pub fn open(parent: &impl IsA<gtk::Widget>, id: &str, name: &str) {
    let content = adw::Bin::builder()
        .child(&adw::Spinner::new())
        .height_request(200)
        .build();
    let page = scroll(&content);
    let dialog = adw::Dialog::builder()
        .title(format!("Details of {name}"))
        .content_width(760)
        .content_height(640)
        .child(&with_header(&page))
        .build();
    dialog.present(Some(parent));
    let (id, content) = (id.to_owned(), content.downgrade());
    glib::spawn_future_local(async move {
        let answer = inspect::inspect(&[&id]).await;
        let result = answer.only("This container does not exist any more");
        if let Some(content) = content.upgrade() {
            content.set_child(Some(&match result {
                Ok(details) => facts(&details).upcast::<gtk::Widget>(),
                Err(problem) => margins(error_message(&problem), 24, 24).upcast(),
            }));
        }
    });
}

fn facts(details: &Details) -> gtk::Box {
    let all = margins(stack_of(24), 18, 18);
    for (title, rows) in [
        ("State", state(details)),
        ("Program", program(details)),
        ("Networks and Ports", network(details)),
        ("Data", data(details)),
        ("Limits", limits(details)),
        ("Environment", environment(&details.config.env)),
    ] {
        if rows.is_empty() {
            continue;
        }
        let group = adw::PreferencesGroup::builder().title(title).build();
        for (name, value) in rows {
            group.add(&fact(&name, &value));
        }
        all.append(&group);
    }
    all
}

/// A name and a value that can be selected and copied.
fn fact(name: &str, value: &str) -> adw::PreferencesRow {
    let title = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .yalign(0.0)
        .width_chars(18)
        .max_width_chars(18)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let text = message();
    text.set_label(value);
    let content = margins(line(12), 10, 12);
    content.append(&title);
    content.append(&text);
    adw::PreferencesRow::builder()
        .title(name)
        .use_markup(false)
        .activatable(false)
        .child(&content)
        .build()
}

type Fact = (String, String);

/// Keeps only what Docker has said something about.
fn known(facts: impl IntoIterator<Item = (&'static str, String)>) -> Vec<Fact> {
    let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
    facts
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn state(details: &Details) -> Vec<Fact> {
    let state = &details.state;
    let time = |text: &str| units::local_time(text).unwrap_or_default();
    let ended = !state.running;
    let health = state.health.as_ref().map(|health| {
        let mut text = health.status.clone();
        if health.failing_streak > 0 {
            text += &format!(", failed {} times in a row", health.failing_streak);
        }
        if health.status != "healthy" && !health.last_output().is_empty() {
            text += &format!("\n{}", health.last_output());
        }
        text
    });
    known([
        ("State", state.status.clone()),
        ("Health", health.unwrap_or_default()),
        ("Error", state.error.clone()),
        (
            "Exit Code",
            if ended && !state.finished_at.is_empty() {
                exit_code(state.exit_code, state.out_of_memory)
            } else {
                String::new()
            },
        ),
        ("Created", time(&details.created)),
        ("Started", time(&state.started_at)),
        (
            "Ended",
            if ended {
                time(&state.finished_at)
            } else {
                String::new()
            },
        ),
        (
            "Restarted by Docker",
            match details.restart_count {
                0 => String::new(),
                count => format!("{count} times"),
            },
        ),
    ])
}

/// The number, and what it usually means.
fn exit_code(code: i32, out_of_memory: bool) -> String {
    let meaning = match code {
        0 => "the program has ended normally",
        137 if out_of_memory => "killed, there was not enough memory",
        125 => "Docker could not start the container",
        126 => "the program cannot be run",
        127 => "the program was not found in the image",
        137 => "killed, usually because it did not stop in time",
        139 => "the program crashed",
        143 => "stopped on request",
        _ => "the program reported an error, its log may say more",
    };
    format!("{code}: {meaning}")
}

fn program(details: &Details) -> Vec<Fact> {
    let config = &details.config;
    let check = config.healthcheck.as_ref();
    let check = check.map(|check| check.test.join(" ")).unwrap_or_default();
    let project = match (details.project(), details.service()) {
        ("", _) => String::new(),
        (project, service) => format!("{project}, service {service}"),
    };
    let waits = details.depends_on();
    let waits: Vec<&str> = waits.iter().map(|(service, _)| *service).collect();
    known([
        ("Image", config.image.clone()),
        ("Command", details.command()),
        (
            "User",
            match config.user.as_str() {
                "" => "root, unless the program changes it".to_owned(),
                user => user.to_owned(),
            },
        ),
        ("Health Check", check),
        ("Compose Project", project),
        ("Starts After", waits.join(", ")),
        ("Id", details.id.chars().take(12).collect()),
    ])
}

fn network(details: &Details) -> Vec<Fact> {
    let mut facts = Vec::new();
    for member in details.networks() {
        let mut text = member.names.join(", ");
        if !member.address.is_empty() {
            text = format!("{}\n{text}", member.address);
        }
        facts.push((member.network, text.trim().to_owned()));
    }
    for port in details.ports() {
        let place = if port.is_open {
            "from the whole network"
        } else {
            "from this machine only"
        };
        let text = format!("leads to {} inside, {place}", port.inside);
        facts.push((format!("Port {}", port.number), text));
    }
    facts
}

fn data(details: &Details) -> Vec<Fact> {
    let place = |mount: &Mount| {
        let from = match mount.kind.as_str() {
            "volume" => format!("volume {}", mount.name),
            "tmpfs" => "memory, lost on every stop".to_owned(),
            _ => mount.source.clone(),
        };
        let read_only = if mount.writable { "" } else { ", read only" };
        (mount.destination.clone(), format!("{from}{read_only}"))
    };
    details.mounts.iter().map(place).collect()
}

fn limits(details: &Details) -> Vec<Fact> {
    let host = &details.host;
    let or_none = |set: bool, text: String| if set { text } else { "none".to_owned() };
    let log = &host.log_config.driver;
    let log = if details.has_endless_log() {
        format!("{log}, without a size limit")
    } else {
        log.clone()
    };
    let rights = if details.controls_machine() {
        "can control the whole machine".to_owned()
    } else {
        host.cap_add.join(", ")
    };
    known([
        (
            "Memory",
            or_none(host.memory > 0, units::readable(host.memory as f64)),
        ),
        (
            "Processor Cores",
            or_none(
                host.nano_cpus > 0,
                format!("{}", host.nano_cpus as f64 / 1e9),
            ),
        ),
        (
            "Processes",
            or_none(host.pids_limit > 0, host.pids_limit.to_string()),
        ),
        (
            "Restart",
            match host.restart_policy.name.as_str() {
                "" | "no" => "never".to_owned(),
                policy => policy.to_owned(),
            },
        ),
        ("Log", log),
        ("Extra Rights", rights),
    ])
}

/// Passwords are often kept here, so they are not put on the screen.
fn environment(variables: &[String]) -> Vec<Fact> {
    let mut facts: Vec<Fact> = variables
        .iter()
        .map(|variable| {
            let (name, value) = variable.split_once('=').unwrap_or((variable, ""));
            let value = if is_secret(name, value) {
                "hidden, it looks like a secret"
            } else {
                value
            };
            (name.to_owned(), value.to_owned())
        })
        .collect();
    facts.sort();
    facts
}

fn is_secret(name: &str, value: &str) -> bool {
    let name = name.to_uppercase();
    let words = ["PASS", "SECRET", "TOKEN", "CREDENTIAL", "PRIVATE", "APIKEY"];
    let is_key = name.ends_with("KEY") || name.contains("_KEY_");
    // "postgres://user:password@db/app"
    let has_login = value
        .split_once("://")
        .and_then(|(_, rest)| rest.split('/').next()?.rsplit_once('@'))
        .is_some_and(|(login, _)| login.contains(':'));
    !value.is_empty() && (is_key || has_login || words.iter().any(|word| name.contains(word)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognised() {
        assert!(is_secret("MYSQL_ROOT_PASSWORD", "x"));
        assert!(is_secret("api_key", "x"));
        assert!(is_secret("DATABASE_URL", "postgres://app:pw@db/app"));
        assert!(!is_secret("DATABASE_URL", "postgres://db/app"));
        assert!(!is_secret("PATH", "/usr/bin"));
        assert!(!is_secret("KEYBOARD", "de"));
        assert!(
            !is_secret("DB_PASSWORD", ""),
            "an empty one is worth seeing"
        );
    }

    #[test]
    fn exit_codes_are_explained() {
        assert!(exit_code(137, true).contains("memory"));
        assert!(exit_code(137, false).contains("in time"));
        assert!(exit_code(3, false).starts_with("3: "));
    }
}
