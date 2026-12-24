//! The assistant of the terminal with the installed Docker and the shell named by SHELL,
//! with the settings of the user. Nothing is run, only typed:
//! `cargo test --test dev_terminal -- --ignored`.

mod common;

use adw::prelude::*;
use common::{Ui, find, pause, snapshot, wait_until, with_window};
use vte4::{Format, Terminal, TerminalExt};

const WEB: &str = "dsgui-dev-web-1";

async fn retype(terminal: &Terminal, text: &str) {
    terminal.feed_child(b"\x15");
    pause(400).await;
    terminal.feed_child(text.as_bytes());
}

fn shows(terminal: &Terminal, text: &str) -> bool {
    let all = terminal.text_format(Format::Text).unwrap_or_default();
    // A long line continues in the next row.
    all.replace('\n', "").contains(text)
}

async fn assistant(ui: Ui) {
    ui.open_page("Terminal");
    let terminal: Terminal = find(ui.win.upcast_ref()).expect("no terminal");
    wait_until(|| ui.sees("Show running containers"), "prompt").await;
    pause(1500).await;
    snapshot(&ui.win, "dev-terminal-start");

    retype(&terminal, "docker ").await;
    wait_until(|| ui.sees("Next: Commands"), "commands").await;
    snapshot(&ui.win, "dev-terminal-commands");
    retype(&terminal, "docker stop dsgui-dev-w").await;
    wait_until(|| ui.sees(WEB), "containers").await;
    ui.activate_row(WEB);
    wait_until(|| shows(&terminal, &format!("docker stop {WEB}")), "click").await;

    // Longer than one row of the terminal.
    let long = format!(
        "docker run --rm {}--volume /:/host ",
        "--env A=1 ".repeat(20)
    );
    retype(&terminal, &long).await;
    wait_until(|| ui.sees("Next: Image"), "long line").await;
    assert!(ui.sees("controls the whole machine"));
    pause(300).await;
    snapshot(&ui.win, "dev-terminal-long");

    retype(&terminal, "docker compose up --det").await;
    wait_until(|| ui.sees("-d, --detach"), "options of compose").await;
    retype(&terminal, "docker network connect ").await;
    wait_until(|| ui.sees("dsgui-dev_default"), "networks").await;
    retype(&terminal, "docker volume rm ").await;
    wait_until(|| ui.sees("It cannot be restored"), "warning").await;
    snapshot(&ui.win, "dev-terminal-warning");
    retype(&terminal, "").await;
    wait_until(|| ui.sees("Show running containers"), "empty line").await;
}

#[test]
#[ignore = "needs the sample containers and a graphical session"]
fn the_assistant_understands_the_real_shell_and_docker() {
    with_window(assistant);
}
