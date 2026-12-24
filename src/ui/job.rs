//! A dialog with the output of a command as it comes: logs, pulling, building, starting.
//! There is no time limit here; the user sees what happens and can stop it.

use std::path::PathBuf;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::output::{Ended, OutputView};
use super::{line, margins, on, with_header};

/// Words for the end of a job, and their CSS class.
pub type Meaning = (&'static str, &'static str);

pub struct Job {
    title: String,
    /// One after the other; the first failure ends the job.
    commands: Vec<Vec<String>>,
    folder: Option<PathBuf>,
    /// A log is only watched: closing the dialog is enough to end it.
    is_log: bool,
    /// What the exit code of the last command means, if it is not just good or bad.
    meaning: fn(i32) -> Option<Meaning>,
}

impl Job {
    /// Work that has an end and should not be left by accident.
    pub fn new(title: String, command: &[&str]) -> Self {
        Self {
            title,
            commands: vec![owned(command)],
            folder: None,
            is_log: false,
            meaning: |_| None,
        }
    }

    pub fn log(title: String, command: &[&str]) -> Self {
        Self {
            is_log: true,
            ..Self::new(title, command)
        }
    }

    /// Another command for the end.
    pub fn then(mut self, command: &[&str]) -> Self {
        self.commands.push(owned(command));
        self
    }

    pub fn explained(self, meaning: fn(i32) -> Option<Meaning>) -> Self {
        Self { meaning, ..self }
    }

    pub fn in_folder(self, folder: Option<PathBuf>) -> Self {
        Self { folder, ..self }
    }
}

fn owned(command: &[&str]) -> Vec<String> {
    command.iter().map(|&part| part.to_owned()).collect()
}

/// Runs the job. `done` is called at the end, also after a failure, with the words for it.
pub fn open(parent: &impl IsA<gtk::Widget>, job: Job, done: impl FnOnce(&str) + 'static) {
    let output = Rc::new(OutputView::new());
    let status = gtk::Label::builder()
        .label(if job.is_log {
            "Following the log"
        } else {
            "Running…"
        })
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .build();
    let spinner = adw::Spinner::new();
    let stop = gtk::Button::builder()
        .label("Stop")
        .visible(!job.is_log)
        .build();
    let bottom = margins(line(12), 8, 12);
    bottom.append(&spinner);
    bottom.append(&status);
    bottom.append(&stop);
    let view = with_header(&output.widget);
    view.add_bottom_bar(&bottom);
    let dialog = adw::Dialog::builder()
        .title(&job.title)
        .content_width(900)
        .content_height(560)
        .can_close(job.is_log)
        .child(&view)
        .build();
    stop.connect_clicked(on(&output, |output, _| output.stop()));
    dialog.connect_closed(on(&output, |output, _| output.stop()));
    dialog.present(Some(parent));

    glib::spawn_future_local(async move {
        let mut ended = Ended::Done;
        for command in &job.commands {
            ended = output.run(command, job.folder.as_deref()).await;
            if !matches!(ended, Ended::Done) {
                break;
            }
        }
        let explained = match &ended {
            Ended::Done => (job.meaning)(0),
            Ended::Exit(code) => (job.meaning)(*code),
            _ => None,
        };
        let plain = ended.to_string();
        let (message, class) = match &ended {
            _ if let Some(explained) = explained => explained,
            Ended::Done if job.is_log => ("The log has ended", "dim-label"),
            Ended::Done => (&*plain, "success"),
            Ended::Stopped => (&*plain, "warning"),
            Ended::Exit(_) | Ended::Failed(_) => (&*plain, "error"),
        };
        status.set_label(message);
        status.set_css_classes(&[class]);
        spinner.set_visible(false);
        stop.set_visible(false);
        dialog.set_can_close(true);
        done(message);
    });
}
