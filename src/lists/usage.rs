//! The line under the container table: resources of the container under the pointer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, glib, pango};
use adw::prelude::*;

use crate::docker::{self, Container, Usage};
use crate::ui::turn::{Ticket, Turn};
use crate::ui::{margins, stack_of};

/// Rows the pointer only passes over are not measured.
const REST: Duration = Duration::from_millis(150);
/// The pointer leaves one cell before it enters the next one of the same row.
const LEAVE: Duration = Duration::from_millis(200);
/// Pause between two measurements, which take about a second themselves.
const PAUSE: Duration = Duration::from_secs(1);

pub struct UsageBar {
    pub bar: gtk::Box,
    name: gtk::Label,
    text: gtk::Label,
    /// Id of the container on the screen; empty if there is none.
    shown: RefCell<String>,
    /// Changes whenever the pointer moves to another container or away.
    turn: Turn,
    leaving: Cell<bool>,
}

impl UsageBar {
    pub fn new() -> Rc<Self> {
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["heading"])
            .build();
        let text = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["numeric"])
            .build();
        let bar = margins(stack_of(4), 8, 12);
        bar.append(&name);
        bar.append(&text);
        let usage = Rc::new(Self {
            bar,
            name,
            text,
            shown: RefCell::default(),
            turn: Turn::default(),
            leaving: Cell::new(false),
        });
        usage.show_hint();
        usage
    }

    /// The pointer is on this container, or on none.
    pub fn point_at(self: &Rc<Self>, container: Option<&Container>) {
        let Some(container) = container else {
            return self.leave();
        };
        self.leaving.set(false);
        if *self.shown.borrow() == container.id {
            return;
        }
        self.shown.replace(container.id.clone());
        let turn = self.turn.next();
        self.name.set_label(&container.name);
        self.show("Measuring…");
        let (usage, id) = (self.clone(), container.id.clone());
        glib::spawn_future_local(async move { usage.watch(id, turn).await });
    }

    fn leave(self: &Rc<Self>) {
        if self.shown.borrow().is_empty() || self.leaving.replace(true) {
            return;
        }
        let usage = self.clone();
        glib::timeout_add_local_once(LEAVE, move || {
            if usage.leaving.replace(false) {
                usage.turn.next();
                usage.show_hint();
            }
        });
    }

    /// Measures again and again while the pointer stays on the container.
    async fn watch(self: Rc<Self>, id: String, turn: Ticket) {
        glib::timeout_future(REST).await;
        while turn.is_current() {
            // The window was hidden; the next move of the pointer starts again.
            if !self.bar.is_mapped() {
                return self.show_hint();
            }
            let answer = docker::usage(&id).await;
            if !turn.is_current() {
                return;
            }
            match answer {
                Ok(usage) => self.show(&describe(&usage)),
                // One line only; the whole text is in the tooltip.
                Err(problem) => self.show(&problem.replace('\n', ". ")),
            }
            glib::timeout_future(PAUSE).await;
        }
    }

    fn show(&self, text: &str) {
        self.text.set_label(text);
        self.text.set_tooltip_text(Some(text));
    }

    fn show_hint(&self) {
        self.shown.replace(String::new());
        self.name.set_label("Resources");
        self.show("Point at a container to see the resources it uses");
    }
}

fn describe(usage: &Usage) -> String {
    if !usage.is_running() {
        return "Not running, uses no processor time or memory".to_owned();
    }
    format!(
        "CPU {}   ·   Memory {} ({})   ·   Network in / out {}   ·   Disk read / write {}   ·   Processes {}",
        usage.cpu, usage.memory, usage.memory_share, usage.network, usage.disk, usage.processes
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_container_is_not_shown_as_zeros() {
        let mut usage = Usage {
            cpu: "0.00%".into(),
            memory: "0B / 0B".into(),
            memory_share: "0.00%".into(),
            network: "0B / 0B".into(),
            disk: "0B / 0B".into(),
            processes: "0".into(),
        };
        assert!(describe(&usage).starts_with("Not running"));
        usage.memory = "10.64MiB / 64MiB".into();
        usage.processes = "13".into();
        assert!(describe(&usage).contains("Memory 10.64MiB / 64MiB (0.00%)"));
    }
}
