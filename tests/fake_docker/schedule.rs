//! The Schedule section. The clock is a stand-in; the work is done by the real program,
//! started the way systemd would start it.

use std::fs;
use std::path::PathBuf;

use adw::prelude::*;

use crate::common::{Ui, pause, snapshot, wait_until};

fn folder() -> PathBuf {
    std::env::var("DOCKER_CONFIG").unwrap().into()
}

fn read(name: &str) -> String {
    fs::read_to_string(folder().join(name)).unwrap_or_default()
}

/// Texts of the timers, in the order of their names.
fn timers() -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder().join("home/systemd/user")) else {
        return Vec::new();
    };
    let paths = entries.map(|entry| entry.unwrap().path());
    let mut paths: Vec<PathBuf> = paths
        .filter(|path| path.extension().is_some_and(|end| end == "timer"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

async fn add(ui: &Ui, choices: &[(&str, &str)], time: &str) {
    ui.click_label("Add Task…");
    wait_until(|| ui.sees("When"), "new task").await;
    for (title, choice) in choices {
        ui.select(title, choice);
    }
    ui.fill("Time", time);
    pause(300).await;
    snapshot(&ui.win, "schedule-new");
    ui.answer("Add").await;
}

pub async fn schedule(ui: Ui) {
    ui.open_page("Schedule");
    wait_until(|| ui.sees("No Tasks Yet"), "empty page").await;
    assert_eq!(read("systemctl"), "", "nothing to tell the clock");

    add(&ui, &[("When", "Every Sunday")], "4:30").await;
    wait_until(|| ui.sees("next 2100-01-01 "), "time of the clock").await;
    assert!(ui.sees("Every Sunday at 04:30"));
    assert!(
        timers()[0].contains("OnCalendar=Sun *-*-* 04:30:00\nAccuracySec=5s\nPersistent=true\n")
    );
    assert!(read("systemctl").contains("--user enable docker-service-gui-"));

    // It fails the first time; the reason stays in the row.
    ui.click("Do now: Clear the build cache");
    wait_until(|| ui.sees("Failed, exit code 1"), "failure").await;
    assert!(ui.sees_text("the builder is busy"));
    ui.close_dialog().await;
    wait_until(
        || ui.sees(": ERROR: the builder is busy"),
        "failure in the row",
    )
    .await;
    ui.click("Do now: Clear the build cache");
    wait_until(|| ui.sees_text("Freed 1.78MB\nDone"), "clearing").await;
    ui.close_dialog().await;
    wait_until(|| ui.sees(": done"), "success in the row").await;

    // A container, by its name, and later by its new name.
    let stop = [
        ("What", "Stop"),
        ("Container or Project", "web"),
        ("When", "Every Day"),
    ];
    add(&ui, &stop, "22:00").await;
    wait_until(|| ui.sees("Stop web"), "second task").await;
    assert!(ui.sees("loginctl enable-linger"));
    pause(300).await;
    snapshot(&ui.win, "schedule");
    ui.open("Containers");
    wait_until(|| ui.button("Protect web").is_some(), "Containers").await;
    ui.choose("web", "rename");
    wait_until(|| ui.question().is_some(), "new name").await;
    pause(300).await;
    ui.entry(|entry| entry.text() == "web").set_text("front");
    ui.answer("Rename").await;
    wait_until(|| ui.button("Protect front").is_some(), "renamed row").await;
    ui.click("Protect front");
    ui.open_page("Schedule");
    wait_until(|| ui.sees("Stop front"), "renamed task").await;
    let renamed = || timers().iter().any(|text| text.contains(": Stop front\n"));
    wait_until(renamed, "renamed timer").await;

    // Protected containers are left alone.
    ui.click("Do now: Stop front");
    let refusal = "front is protected, so nothing was done";
    wait_until(|| ui.sees_text(refusal), "refusal").await;
    ui.close_dialog().await;

    // Switched off, a task stays in the list without a timer.
    ui.toggle("On or off: Stop front");
    wait_until(|| timers().len() == 1, "timer switched off").await;
    assert!(read("systemctl").contains("--user disable --now docker-service-gui-"));
    for title in ["Stop front", "Clear the build cache"] {
        ui.click(&format!("Delete task: {title}"));
        wait_until(|| ui.question().is_some(), "question").await;
        ui.answer("Delete").await;
        wait_until(|| !ui.sees(title), "deleted task").await;
    }
    wait_until(|| timers().is_empty(), "no timers").await;
    let left = fs::read_dir(folder().join("home/systemd/user")).unwrap();
    assert_eq!(left.count(), 0, "the common service is gone as well");
}
