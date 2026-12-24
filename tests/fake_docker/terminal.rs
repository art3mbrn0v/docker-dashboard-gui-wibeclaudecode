//! The Terminal section with a plain /bin/sh, and its assistant on the fake Docker.

use std::fs;

use adw::gtk;
use adw::prelude::*;
use vte4::{Format, Terminal, TerminalExt};

use crate::common::{Ui, find, find_where, pause, snapshot, wait_until};

struct Shell(Terminal);

impl Shell {
    fn type_text(&self, text: &str) {
        self.0.feed_child(text.as_bytes());
    }

    /// Empties the line first.
    fn retype(&self, text: &str) {
        self.type_text(&format!("\x15{text}"));
    }

    fn text(&self) -> String {
        self.0
            .text_format(Format::Text)
            .unwrap_or_default()
            .to_string()
    }

    fn last_line(&self) -> String {
        let text = self.text();
        text.trim_end()
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned()
    }
}

pub async fn terminal(ui: Ui) {
    // One of the containers is protected, for the warning.
    ui.open("Containers");
    wait_until(|| ui.button("Protect web").is_some(), "containers").await;
    ui.click("Protect web");

    ui.open_page("Terminal");
    let shell = Shell(find(ui.win.upcast_ref()).expect("no terminal"));
    wait_until(|| ui.sees("Show running containers"), "common tasks").await;
    let refresh = || ui.win.lookup_action("refresh").unwrap().is_enabled();
    assert!(!refresh(), "Ctrl+R belongs to the shell");

    // From word to word with clicks.
    shell.type_text("docker ");
    wait_until(|| ui.sees("Next: Commands"), "commands").await;
    ui.activate_row("run");
    wait_until(|| ui.sees("Next: Image"), "images").await;
    assert!(ui.sees("Create and run a new container from an image"));
    shell.type_text("-it --privileged -p 8080:80 -e PASSWORD=secret ");
    wait_until(|| ui.sees("reach port 8080"), "warnings").await;
    assert!(ui.sees("the container can do everything on this machine"));
    assert!(ui.sees("The secret stays in the history"));
    assert!(ui.sees("Allocate a pseudo-TTY"), "both letters of -it");
    pause(300).await;
    snapshot(&ui.win, "terminal");
    ui.activate_row("nginx:alpine");
    wait_until(|| ui.sees("Any program in the container"), "program").await;
    assert!(shell.last_line().ends_with("PASSWORD=secret nginx:alpine"));
    let config = std::env::var("DOCKER_CONFIG").unwrap();
    let asked = fs::read_to_string(format!("{config}/completed")).unwrap();
    assert!(asked.contains("__complete run"), "{asked}");
    assert!(!asked.contains("secret"), "{asked}");

    shell.retype("docker run --pub");
    wait_until(|| ui.sees("-p, --publish list"), "options").await;
    shell.retype("docker stop web");
    wait_until(|| ui.sees("web is protected"), "protected").await;
    shell.retype("docker rnu ");
    wait_until(|| ui.sees("Not in Docker's list of commands"), "mistake").await;

    // A task from the search takes the place of a half-typed command.
    let fits = |entry: &gtk::SearchEntry| entry.is_mapped();
    let search = find_where(ui.win.upcast_ref(), &fits).expect("no search");
    search.set_text("download");
    wait_until(|| ui.sees("Download an image"), "search").await;
    ui.activate_row("Download an image");
    wait_until(|| shell.last_line() == "$ docker pull", "task").await;
    wait_until(|| ui.sees("Download an image from a registry"), "pull").await;
    assert_eq!(search.text(), "");

    // Copying and pasting, which the keys and the menu use too.
    let clipboard = ui.win.clipboard();
    shell.retype("");
    clipboard.set_text("docker ps --all");
    let act = |name: &str| WidgetExt::activate_action(&shell.0, name, None).unwrap();
    act("terminal.paste");
    wait_until(|| ui.sees("Show all containers (default"), "paste").await;
    shell.0.select_all();
    act("terminal.copy");
    let copied = clipboard.read_text_future().await.unwrap().unwrap();
    assert!(copied.contains("$ docker ps --all"), "{copied}");
    shell.0.unselect_all();

    // While a program runs there is nothing to suggest, and closing asks first.
    shell.retype("sleep 3\n");
    wait_until(|| ui.sees("A program is running"), "busy").await;
    ui.win.close();
    wait_until(|| ui.question().is_some(), "question").await;
    assert_eq!(
        ui.question().as_deref(),
        Some("End the Program in the Terminal?")
    );
    ui.answer("Cancel").await;
    wait_until(|| ui.sees("Show running containers"), "prompt").await;

    // The end of the shell is said, and the section opens with a new one.
    shell.type_text("exit\n");
    wait_until(|| shell.text().contains("The shell has ended."), "end").await;
    ui.open_page("Help");
    assert!(refresh());
    ui.open_page("Terminal");
    wait_until(|| shell.last_line().starts_with('$'), "new shell").await;
    shell.type_text("echo $((40 + 2))\n");
    wait_until(|| shell.text().contains("\n42"), "answer").await;
}
