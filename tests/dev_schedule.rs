//! One task through the real systemd of the user: a timer that comes within a minute stops
//! the sample container `dsgui-dev-cache-1`. Run by hand, see README.md.
//!
//! The files of the program are in a folder of the test, but the timers are where systemd
//! looks for them. The test removes them again.

mod common;

use std::path::Path;
use std::time::Duration;

use adw::gtk::glib;
use common::docker;
use docker_service_gui::schedule::{Clock, Repeat, Schedule, Target, Task, Work};

const CONTAINER: &str = "dsgui-dev-cache-1";

fn is_running() -> bool {
    docker(&["inspect", "--format={{.State.Running}}", CONTAINER]) == "true"
}

#[test]
#[ignore = "changes the sample containers and waits for the clock"]
fn a_timer_of_systemd_does_the_work() {
    docker(&["start", CONTAINER]);
    assert!(is_running(), "start dev/compose.yml first");
    let config_dir = glib::user_config_dir();
    assert!(
        !config_dir.join("docker-service-gui/schedule.json").exists(),
        "this test does not touch the schedule of a user"
    );
    let then = glib::DateTime::now_local()
        .unwrap()
        .add_seconds(61.0)
        .unwrap();
    let task = Task {
        id: "test1".into(),
        work: Work::Stop,
        target: Some(Target::Container(CONTAINER.into())),
        repeat: Repeat::Once(then.format("%Y-%m-%d").unwrap().into()),
        hour: then.hour() as u8,
        minute: then.minute() as u8,
        is_on: true,
    };
    let schedule = Schedule::load(&config_dir);
    schedule.add(task).unwrap();
    let program = Path::new(env!("CARGO_BIN_EXE_docker-service-gui"));
    let clock = Clock::new(&config_dir, program);
    let context = glib::MainContext::default();
    let set = context.block_on(clock.set(&schedule.tasks()));
    let mut seconds = 0;
    while set.is_ok() && is_running() && seconds < 75 {
        std::thread::sleep(Duration::from_secs(1));
        seconds += 1;
    }
    let was_stopped = !is_running();
    // Clean up first, whatever has happened.
    schedule.remove("test1").unwrap();
    let removed = context.block_on(clock.set(&schedule.tasks()));
    std::fs::remove_file(config_dir.join("docker-service-gui/schedule.json")).unwrap();
    let outcome = config_dir.join("docker-service-gui/last-runs/test1.json");
    let result = std::fs::read_to_string(&outcome);
    let _ = std::fs::remove_file(outcome);
    // Only if they are empty now.
    for folder in ["docker-service-gui/last-runs", "docker-service-gui"] {
        let _ = std::fs::remove_dir(config_dir.join(folder));
    }
    docker(&["start", CONTAINER]);
    set.unwrap();
    removed.unwrap();
    assert!(was_stopped, "the timer has done nothing");
    assert!(result.unwrap().contains("\"problem\":null"));
}
