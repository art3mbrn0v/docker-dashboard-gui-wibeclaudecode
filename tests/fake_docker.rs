//! Opens the real window on a fake Docker that is slow, stuck or half working.
//! Run through `sh tools/check.sh --window`, which puts tests/fake-docker in PATH and
//! chooses the scenario with FAKE_DOCKER. One process runs one scenario.

use adw::prelude::*;

mod common;
#[path = "fake_docker/schedule.rs"]
mod schedule;
#[path = "fake_docker/terminal.rs"]
mod terminal;
#[path = "fake_docker/tools.rs"]
mod tools;

use tools::{builder, tools};

use common::{SECTIONS, Ui, find_where, pause, snapshot, wait_until, with_window};

const SERVICE_ERROR: &str =
    "Last error in the Docker service log, 20:15: disk is broken: I/O error";

#[test]
#[ignore = "needs a graphical session and tests/fake-docker in PATH"]
fn scenario() {
    match std::env::var("FAKE_DOCKER").as_deref() {
        Ok("slow") => with_window(slow),
        Ok("stuck") => with_window(stuck),
        Ok("no-sizes") => with_window(no_sizes),
        Ok("breaks-later") => with_window(breaks_later),
        Ok("actions") => with_window(actions),
        Ok("protected") => with_window(protected),
        Ok("watch") => with_window(watch),
        Ok("settings") => with_window(settings),
        Ok("usage") => with_window(usage),
        Ok("tools") => with_window(tools),
        Ok("builder") => with_window(builder),
        Ok("schedule") => with_window(schedule::schedule),
        Ok("terminal") => with_window(terminal::terminal),
        other => panic!("unknown scenario {other:?}"),
    }
}

/// Every answer takes 2 seconds: the spinner shows, then a progress line on refresh.
async fn slow(ui: Ui) {
    let section = ui.open("Images");
    pause(800).await;
    assert_eq!(section.page(), "loading");
    wait_until(|| section.page() == "table", "Images").await;
    assert!(!section.is_updating());
    ui.refresh();
    pause(800).await;
    assert_eq!(
        section.page(),
        "table",
        "old rows must stay during a refresh"
    );
    assert!(section.is_updating());
    wait_until(|| !section.is_updating(), "Images").await;

    let section = ui.open("Volumes");
    wait_until(|| section.page() == "table", "Volumes").await;
    pause(800).await;
    assert!(section.is_updating(), "sizes are still being measured");
    snapshot(&ui.win, "slow-volumes");
    wait_until(|| !section.is_updating(), "Volumes").await;
    assert_eq!(section.problem(), None);
}

/// Docker never answers: every section gives up and says why.
async fn stuck(ui: Ui) {
    for name in SECTIONS {
        let section = ui.open(name);
        wait_until(|| section.page() == "error", name).await;
        let text = section.error_page();
        assert!(text.contains("No answer from docker within 1 s"), "{text}");
        assert!(text.contains(SERVICE_ERROR), "{text}");
        pause(300).await;
        snapshot(&ui.win, &format!("stuck-{name}"));
    }
}

/// Only measuring the disk is stuck: the volumes are listed, the problem is one line.
async fn no_sizes(ui: Ui) {
    let section = ui.open("Volumes");
    wait_until(|| section.problem().is_some(), "Volumes").await;
    assert_eq!((section.page().as_str(), section.rows()), ("table", 2));
    assert!(!section.is_updating());
    let problem = section.problem().unwrap();
    assert!(
        problem.starts_with("Volume sizes are unknown. No answer"),
        "{problem}"
    );
    assert!(problem.contains(SERVICE_ERROR), "{problem}");
    pause(500).await;
    snapshot(&ui.win, "no-sizes");

    let section = ui.open("Containers");
    wait_until(|| section.page() == "table", "Containers").await;
    assert_eq!(section.problem(), None);
}

/// Docker works and then gets stuck: the old rows stay and are marked as old.
/// When it recovers, the line goes away.
async fn breaks_later(ui: Ui) {
    let switch = std::env::var("FAKE_DOCKER_SWITCH").expect("FAKE_DOCKER_SWITCH is not set");
    let section = ui.open("Containers");
    wait_until(|| section.page() == "table", "Containers").await;
    assert_eq!(section.problem(), None);

    std::fs::write(&switch, "").unwrap();
    ui.refresh();
    wait_until(|| section.problem().is_some(), "Containers").await;
    assert_eq!((section.page().as_str(), section.rows()), ("table", 2));
    let problem = section.problem().unwrap();
    assert!(problem.starts_with("This is old data from "), "{problem}");
    pause(500).await;
    snapshot(&ui.win, "breaks-later");

    ui.hover("web", true);
    let failed = || section.usage().1.starts_with("No answer from docker");
    wait_until(failed, "usage of a stuck Docker").await;
    ui.hover("web", false);

    std::fs::remove_file(&switch).unwrap();
    ui.refresh();
    wait_until(|| section.problem().is_none(), "Containers").await;
}

/// Buttons: a stop that works, a start that fails and a restart that gets stuck.
async fn actions(ui: Ui) {
    let section = ui.open("Containers");
    wait_until(|| ui.button("Stop web").is_some(), "Containers").await;
    assert!(ui.button("Restart web").is_some() && ui.button("Start web").is_none());
    assert!(ui.button("Start job").is_some() && ui.button("Restart job").is_none());

    ui.click("Stop web");
    pause(400).await;
    assert_eq!(
        ui.question(),
        None,
        "an unprotected container stops at once"
    );
    assert!(ui.button("Stop web").is_none(), "no spinner in the row");
    assert!(
        ui.button("Start job").is_some(),
        "other rows must stay usable"
    );
    snapshot(&ui.win, "action-running");
    wait_until(|| ui.button("Start web").is_some(), "stop").await;
    assert_eq!(section.failures(), None);

    ui.click("Start web");
    wait_until(|| ui.button("Restart web").is_some(), "start").await;

    ui.click("Start job");
    wait_until(|| section.failures().is_some(), "failed start").await;
    assert_eq!(
        section.failures().as_deref(),
        Some("Cannot start job. port is already allocated")
    );
    ui.click("Restart web");
    let stuck = || {
        section
            .failures()
            .is_some_and(|f| f.contains("Cannot restart web"))
    };
    wait_until(stuck, "stuck restart").await;
    let text = section.failures().unwrap();
    assert!(text.contains("Cannot start job"), "both stay: {text}");
    assert!(
        text.contains("No answer from docker within 3 s. Docker may still"),
        "{text}"
    );
    assert!(text.contains(SERVICE_ERROR), "{text}");
    // A reload must not wipe the failures, and the row is usable again.
    pause(500).await;
    snapshot(&ui.win, "action-failed");
    assert!(ui.button("Stop web").is_some());

    ui.click("Dismiss");
    assert_eq!(section.failures(), None);
}

/// Pointing at a container shows its resources, moving away hides them.
async fn usage(ui: Ui) {
    let section = ui.open("Containers");
    wait_until(|| section.page() == "table", "Containers").await;
    let hint = section.usage();
    assert_eq!(hint.0, "Resources");

    ui.hover("web", true);
    assert_eq!(section.usage(), ("web".into(), "Measuring…".into()));
    wait_until(|| section.usage().1.starts_with("CPU 1.50%"), "web").await;
    // From one cell to the next of the same row: nothing blinks.
    ui.hover("web", false);
    ui.hover("Up 2 hours", true);
    pause(500).await;
    assert!(section.usage().1.contains("Memory 10MiB / 64MiB (15.62%)"));
    snapshot(&ui.win, "usage");

    ui.hover("Up 2 hours", false);
    ui.hover("job", true);
    wait_until(|| section.usage().1.starts_with("Not running"), "job").await;
    assert_eq!(section.usage().0, "job");

    ui.hover("job", false);
    pause(500).await;
    assert_eq!(section.usage(), hint);
}

/// A protected container: questions before a stop and a restart, no deleting.
async fn protected(ui: Ui) {
    let section = ui.open("Containers");
    let has = |tooltip: &str| ui.button(tooltip).is_some();
    let asked = || ui.question().is_some();
    wait_until(|| has("Protect web"), "Containers").await;
    ui.click("Protect web");
    wait_until(|| has("Remove protection from web"), "protect").await;
    assert!(has("Protect job"), "only one container is protected");

    // A new name; the protection moves along.
    let rename = async |old: &str, new: &str| {
        ui.choose(old, "rename");
        wait_until(asked, "rename question").await;
        wait_until(|| ui.sees("will not find it"), "rename question").await;
        ui.entry(|e| e.text() == old).set_text(new);
        ui.answer("Rename").await;
    };
    rename("web", "front").await;
    wait_until(|| has("Remove protection from front"), "new name").await;
    rename("front", "web").await;
    wait_until(|| has("Remove protection from web"), "old name").await;
    rename("job", "web").await;
    wait_until(|| section.failures().is_some(), "refused name").await;
    assert_eq!(
        section.failures().as_deref(),
        Some("Cannot rename job. name web is already in use")
    );

    ui.click("Restart web");
    wait_until(asked, "restart question").await;
    assert_eq!(ui.question().as_deref(), Some("Restart web?"));
    ui.answer("Cancel").await;
    ui.click("Stop web");
    wait_until(asked, "stop question").await;
    assert_eq!(ui.question().as_deref(), Some("Stop web?"));
    pause(400).await;
    snapshot(&ui.win, "protected-question");
    ui.answer("Cancel").await;
    pause(300).await;
    assert!(has("Stop web"), "a cancelled stop must do nothing");
    ui.click("Stop web");
    wait_until(asked, "stop question").await;
    ui.answer("Stop").await;
    wait_until(|| has("Start web"), "stop").await;

    // Stopped, but still protected: deleting is closed, even for a forced click.
    let delete = ui.button("Remove the protection to delete web").unwrap();
    assert!(!delete.is_sensitive());
    delete.emit_clicked();
    pause(400).await;
    assert_eq!((ui.question(), section.rows()), (None, 2));
    snapshot(&ui.win, "protected-stopped");

    ui.click("Remove protection from web");
    wait_until(|| has("Delete web"), "remove the protection").await;
    ui.click("Delete web");
    wait_until(asked, "delete question").await;
    ui.answer("Cancel").await;
    pause(300).await;
    assert_eq!(section.rows(), 2);
    ui.click("Delete web");
    wait_until(asked, "delete question").await;
    ui.answer("Delete").await;
    wait_until(|| section.rows() == 1, "delete").await;
}

/// The window follows the containers by itself and tells failures from planned stops.
async fn watch(ui: Ui) {
    let switch = std::env::var("FAKE_DOCKER_SWITCH").expect("FAKE_DOCKER_SWITCH is not set");
    let clock = std::cell::Cell::new(i64::from(u32::MAX));
    let send = |events: &[(&str, &str)], web: &str| {
        std::fs::write(&switch, web).unwrap();
        let mut lines = String::new();
        for (action, attribute) in events {
            clock.set(clock.get() + 1);
            let time = clock.get();
            lines += &format!(
                "{{\"Action\":\"{action}\",\"Actor\":{{\"ID\":\"web1\",\"Attributes\":{{\"name\":\"web\"{attribute}}}}},\"time\":{time},\"timeNano\":{time}000000000}}\n"
            );
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{switch}-events"))
            .unwrap();
        std::io::Write::write_all(&mut file, lines.as_bytes()).unwrap();
    };
    let running = r#""state":"running","status":"Up 1 second""#;
    let has = |tooltip: &str| ui.button(tooltip).is_some();
    let badge = |number: &str| ui.badge().as_deref() == Some(number);

    // Another section is open. "job" failed long ago: counted, but no news.
    let _ = ui.open("Images");
    wait_until(|| badge("1"), "first count").await;
    assert_eq!((ui.incidents(), ui.notes.borrow().len()), (None, 0));

    send(
        &[("die", r#","exitCode":"5""#)],
        r#""state":"exited","status":"Exited (5) 1 second ago""#,
    );
    wait_until(|| badge("2"), "crash").await;
    assert!(
        ui.incidents()
            .unwrap()
            .ends_with("web stopped with exit code 5")
    );
    assert_eq!(*ui.notes.borrow(), ["web stopped with exit code 5"]);
    pause(400).await;
    snapshot(&ui.win, "watch-crash");

    // The open table follows without a click.
    let _ = ui.open("Containers");
    wait_until(|| has("Start web"), "table").await;
    let job = ui.button("Start job").unwrap();
    send(&[("start", "")], running);
    wait_until(|| has("Stop web") && badge("1"), "start").await;
    assert_eq!(
        ui.button("Start job"),
        Some(job),
        "an unchanged row was rebuilt"
    );
    ui.click("Dismiss");
    assert_eq!(ui.incidents(), None);

    // A planned stop by force has an exit code too, but it is not a failure.
    let forced = r#""state":"exited","status":"Exited (137) 1 second ago""#;
    send(
        &[
            ("kill", r#","signal":"15""#),
            ("die", r#","exitCode":"137""#),
        ],
        forced,
    );
    wait_until(|| has("Start web"), "planned stop").await;
    pause(400).await;
    assert!(badge("1"));
    assert_eq!((ui.incidents(), ui.notes.borrow().len()), (None, 1));

    send(&[("start", "")], running);
    wait_until(|| has("Stop web"), "start again").await;

    // The connection breaks and "web" fails unseen; the next list reveals it, once.
    std::fs::write(
        &switch,
        r#""state":"exited","status":"Exited (9) 1 second ago""#,
    )
    .unwrap();
    std::fs::write(format!("{switch}-events"), "disconnect\n").unwrap();
    wait_until(|| ui.notes.borrow().len() == 2, "missed failure").await;
    assert!(ui.notes.borrow()[1].starts_with("web is in trouble: Exited (9)"));

    // Listening goes on after the break.
    send(&[("health_status: unhealthy", "")], running);
    wait_until(|| ui.notes.borrow().len() == 3, "events after a reconnect").await;
    assert_eq!(ui.notes.borrow()[2], "web does not pass its health check");
}

/// Registries: add with a wrong and a right password, sign out, sign in, remove.
async fn settings(ui: Ui) {
    let config = std::env::var("DOCKER_CONFIG").expect("DOCKER_CONFIG must not be the real one");
    let config = format!("{config}/config.json");
    let has = |tooltip: &str| ui.button(tooltip).is_some();
    let open = || ui.win.visible_dialog().is_some();
    ui.open_settings();
    wait_until(|| has("Sign in to docker.io"), "Docker Hub").await;
    assert!(!has("Remove docker.io"), "Docker Hub cannot be removed");
    pause(300).await;
    snapshot(&ui.win, "settings-empty");

    let theme = find_where(ui.win.upcast_ref(), &|row: &adw::ComboRow| {
        row.is_mapped() && row.title() == "Theme"
    });
    let theme = theme.expect("no choice of a theme");
    theme.set_selected(2);
    pause(500).await;
    assert!(adw::StyleManager::default().is_dark());
    snapshot(&ui.win, "settings-dark");
    theme.set_selected(1);
    assert!(!adw::StyleManager::default().is_dark());

    ui.click("Add a registry");
    ui.fill("Address", "not an address");
    ui.press("Add");
    wait_until(|| ui.sees("The address looks like"), "address check").await;
    ui.fill("Address", "https://registry.local:5000/");
    ui.fill("Description (optional)", "Office");
    ui.fill("User Name", "demo");
    ui.press("Add");
    wait_until(|| ui.sees("Enter both"), "missing password").await;
    ui.fill("Password or Access Token", "wrong");
    ui.press("Add");
    wait_until(|| ui.sees("401 Unauthorized"), "wrong password").await;
    assert!(open(), "the form must stay open after an error");
    pause(300).await;
    snapshot(&ui.win, "settings-form");
    ui.fill("Password or Access Token", "right password");
    ui.press("Add");
    wait_until(|| has("Sign out of registry.local:5000"), "sign in").await;
    wait_until(|| !open(), "form").await;
    assert!(ui.sees("Office") && ui.sees("Signed in as demo"));
    pause(300).await;
    snapshot(&ui.win, "settings");
    // The file existed and was open to everybody.
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&config).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);

    ui.click("Add a registry");
    ui.fill("Address", "registry.local:5000");
    ui.press("Add");
    wait_until(|| ui.sees("is in the list already"), "duplicate").await;
    ui.press("Cancel");
    wait_until(|| !open(), "cancel").await;

    ui.click("Sign out of registry.local:5000");
    wait_until(|| has("Sign in to registry.local:5000"), "sign out").await;
    ui.click("Sign in to registry.local:5000");
    ui.fill("User Name", "demo");
    ui.fill("Password or Access Token", "right password");
    ui.press("Sign In");
    wait_until(|| has("Sign out of registry.local:5000"), "sign in again").await;
    wait_until(|| !open(), "form").await;

    // The build cache: a question first; a failure is shown and can be tried again.
    assert!(ui.sees("1.78MB on the disk"));
    ui.click("Clear the build cache");
    wait_until(|| ui.question().is_some(), "cache question").await;
    ui.answer("Cancel").await;
    pause(300).await;
    assert!(
        ui.sees("1.78MB on the disk"),
        "a cancelled question must do nothing"
    );
    ui.click("Clear the build cache");
    wait_until(|| ui.question().is_some(), "cache question").await;
    ui.answer("Clear").await;
    wait_until(|| ui.sees("the builder is busy"), "failed clearing").await;
    wait_until(|| ui.sees("1.78MB on the disk"), "size after a failure").await;
    ui.click("Clear the build cache");
    wait_until(|| ui.question().is_some(), "cache question").await;
    ui.answer("Clear").await;
    wait_until(|| ui.sees("Freed 1.78MB. Empty"), "clearing").await;
    assert!(!ui.button("Clear the build cache").unwrap().is_sensitive());

    ui.click("Remove registry.local:5000");
    wait_until(|| ui.question().is_some(), "remove question").await;
    ui.answer("Remove").await;
    wait_until(|| !ui.sees("registry.local:5000"), "remove").await;
    assert!(
        !std::fs::read_to_string(&config)
            .unwrap()
            .contains("registry.local")
    );
}
