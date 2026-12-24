//! Commands inside a running container, one after another, and a way to a real terminal.

use std::ffi::OsStr;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use crate::ui::output::{Ended, OutputView};
use crate::ui::{keep_until_closed, line, main_button, margins, on, on_async};

/// Terminal programs and the option after which the command stands.
const TERMINALS: &[(&str, &str)] = &[
    ("ptyxis", "--"),
    ("kgx", "--"),
    ("gnome-terminal", "--"),
    ("konsole", "-e"),
    ("xterm", "-e"),
];
/// Bash where the image has it.
const SHELL: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

struct Exec {
    id: String,
    output: OutputView,
    entry: gtk::Entry,
    run: gtk::Button,
    stop: gtk::Button,
}

pub fn open(parent: &impl IsA<gtk::Widget>, id: &str, name: &str) {
    let entry = gtk::Entry::builder()
        .placeholder_text("Command, for example: ls -la /")
        .hexpand(true)
        .build();
    entry.add_css_class("monospace");
    let stop = gtk::Button::builder()
        .label("Stop Waiting")
        .tooltip_text("The command itself may go on inside the container")
        .visible(false)
        .build();
    let exec = Rc::new(Exec {
        id: id.to_owned(),
        output: OutputView::new(),
        entry,
        run: main_button("Run"),
        stop,
    });
    let bottom = margins(line(6), 8, 12);
    bottom.append(&exec.entry);
    bottom.append(&exec.run);
    bottom.append(&exec.stop);
    let terminal = gtk::Button::builder()
        .label("Open Terminal")
        .tooltip_text("For programs that ask questions or draw on the screen")
        .build();
    let bar = adw::HeaderBar::new();
    bar.pack_start(&terminal);
    let view = adw::ToolbarView::builder()
        .content(&exec.output.widget)
        .build();
    view.add_top_bar(&bar);
    view.add_bottom_bar(&bottom);
    let dialog = adw::Dialog::builder()
        .title(format!("Commands in {name}"))
        .content_width(900)
        .content_height(560)
        .child(&view)
        .focus_widget(&exec.entry)
        .build();

    exec.entry.connect_activate(on_async(&exec, Exec::run));
    exec.run.connect_clicked(on_async(&exec, Exec::run));
    exec.stop
        .connect_clicked(on(&exec, |exec, _| exec.output.stop()));
    terminal.connect_clicked(on(&exec, |exec, _| {
        if let Err(problem) = open_terminal(&exec.id) {
            exec.output.add(&problem);
        }
    }));
    dialog.connect_closed(on(&exec, |exec, _| exec.output.stop()));
    exec.output
        .add("Every command starts in a new shell: join steps with &&, like cd /etc && ls");
    keep_until_closed(&dialog, exec);
    dialog.present(Some(parent));
}

impl Exec {
    /// Runs what is typed, one command at a time.
    async fn run(self: Rc<Self>) {
        let text = self.entry.text().trim().to_owned();
        if text.is_empty() || !self.run.is_visible() {
            return;
        }
        self.entry.set_text("");
        self.set_running(true);
        self.output.add(&format!("\n$ {text}"));
        let command = ["docker", "exec", &self.id, "sh", "-c", &text].map(str::to_owned);
        match self.output.run(&command, None).await {
            Ended::Done => {}
            Ended::Stopped => self
                .output
                .add("[Not waiting any more; it may go on inside the container]"),
            ended => self.output.add(&format!("[{ended}]")),
        }
        self.set_running(false);
    }

    fn set_running(&self, running: bool) {
        self.run.set_visible(!running);
        self.stop.set_visible(running);
    }
}

fn open_terminal(id: &str) -> Result<(), String> {
    let (program, option) = TERMINALS
        .iter()
        .find(|(program, _)| glib::find_program_in_path(program).is_some())
        .ok_or("No known terminal program is installed")?;
    let argv = [
        program, option, "docker", "exec", "-it", id, "sh", "-c", SHELL,
    ]
    .map(OsStr::new);
    gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE)
        .map(drop)
        .map_err(|e| format!("Cannot open {program}: {e}"))
}
