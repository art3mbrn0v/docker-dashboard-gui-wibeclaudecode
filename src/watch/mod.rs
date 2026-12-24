//! Watches the containers while the window is open: listens to `docker events`, keeps the
//! table fresh, counts containers in trouble and reports new incidents.

pub mod notify;
mod tracker;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use crate::docker::{Container, Health, command};
use crate::lists::{Owner, Section};
use crate::ui::message_bar::MessageBar;
use crate::ui::{clock, now, on};
use tracker::{Event, Tracker, Trouble};

/// The whole list is read this often even without events.
const CHECK_EVERY: Duration = Duration::from_secs(60);
/// Several events usually come together; the table is read once for all of them.
const GATHER: Duration = Duration::from_millis(300);
/// Pause before listening again after Docker went away; doubles up to the limit.
const FIRST_RETRY: u64 = 2;
const LAST_RETRY: u64 = 30;
/// Incidents shown at once; the bar must not push the table away.
const SHOWN: usize = 3;

/// Everything that changes a row of the table; health checks also send others all the time.
const EVENTS: &[&str] = &[
    "docker",
    "events",
    "--format",
    "{{json .}}",
    "--filter=type=container",
    "--filter=event=create",
    "--filter=event=start",
    "--filter=event=kill",
    "--filter=event=oom",
    "--filter=event=die",
    "--filter=event=pause",
    "--filter=event=unpause",
    "--filter=event=rename",
    "--filter=event=destroy",
    "--filter=event=health_status",
];

/// Something went wrong with a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incident {
    id: String,
    pub name: String,
    pub text: String,
    /// Seconds since 1970.
    time: i64,
}

impl Incident {
    /// About something else than a container.
    pub fn about(name: &str, text: &str) -> Self {
        Self {
            id: String::new(),
            name: name.to_owned(),
            text: text.to_owned(),
            time: now(),
        }
    }
}

type Report = Box<dyn Fn(&Incident)>;

pub struct Watcher {
    tracker: RefCell<Tracker>,
    /// The newest incident of each container, newest last. Stay until dismissed.
    incidents: RefCell<Vec<Incident>>,
    pub bar: MessageBar,
    /// Number of containers in trouble, for the sidebar.
    pub badge: gtk::Label,
    section: Owner,
    report: OnceCell<Report>,
    /// Containers in trouble in the last complete list.
    failing: RefCell<Option<BTreeSet<String>>>,
    /// When events may have been missed, because Docker or the connection was gone.
    gap_since: Cell<Option<i64>>,
    /// Time of the last event in nanoseconds; listening continues from there.
    last_event: Cell<i64>,
    listener: RefCell<Option<gio::Subprocess>>,
    reload_planned: Cell<bool>,
    stopped: Cell<bool>,
}

impl Watcher {
    pub fn new() -> Rc<Self> {
        let badge = gtk::Label::builder()
            .hexpand(true)
            .halign(gtk::Align::End)
            .visible(false)
            .css_classes(["error", "heading", "numeric"])
            .build();
        let watcher = Rc::new(Self {
            tracker: RefCell::default(),
            incidents: RefCell::default(),
            bar: MessageBar::new(gtk::RevealerTransitionType::SlideDown),
            badge,
            section: Owner::default(),
            report: OnceCell::new(),
            failing: RefCell::default(),
            gap_since: Cell::new(None),
            last_event: Cell::new(glib::real_time() * 1000),
            listener: RefCell::default(),
            reload_planned: Cell::new(false),
            stopped: Cell::new(false),
        });
        watcher.bar.on_dismiss(on(&watcher, |watcher, _| {
            watcher.incidents.borrow_mut().clear();
            watcher.show_incidents();
        }));
        watcher
    }

    /// Starts watching. `report` is called once for every new incident.
    pub fn start(self: &Rc<Self>, section: &Rc<Section>, report: impl Fn(&Incident) + 'static) {
        self.section.set(section);
        let first = self.report.set(Box::new(report)).is_ok();
        assert!(first, "the watcher is started once");
        glib::spawn_future_local(self.clone().listen());
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(CHECK_EVERY, move || match weak.upgrade() {
            Some(watcher) if !watcher.stopped.get() => {
                watcher.reload_soon();
                glib::ControlFlow::Continue
            }
            _ => glib::ControlFlow::Break,
        });
    }

    /// The window is closing.
    pub fn stop(&self) {
        self.stopped.set(true);
        if let Some(listener) = self.listener.take() {
            listener.force_exit();
        }
    }

    /// Takes a complete, fresh list: marks containers that were stopped on purpose
    /// and counts the ones in trouble.
    pub fn observe(&self, containers: &mut [Container]) {
        for container in containers.iter_mut() {
            container.stopped_on_purpose =
                self.tracker.borrow().is_stopped_on_purpose(&container.id);
        }
        let failing: Vec<&Container> = containers
            .iter()
            .filter(|c| c.health() == Health::Bad)
            .collect();
        self.show_badge(&failing);
        let ids = failing.iter().map(|c| c.id.clone()).collect();
        let before = self.failing.replace(Some(ids));
        // Events were missed: what broke meanwhile is visible only by comparing.
        if let (Some(since), Some(before)) = (self.gap_since.take(), before) {
            for container in failing {
                if !before.contains(&container.id) && !self.is_reported(&container.id, since) {
                    self.add(Trouble {
                        id: container.id.clone(),
                        name: container.name.clone(),
                        time: now(),
                        text: format!("is in trouble: {}", container.status),
                        repeated: false,
                    });
                }
            }
        }
    }

    fn show_badge(&self, failing: &[&Container]) {
        let names: Vec<&str> = failing.iter().map(|c| c.name.as_str()).collect();
        self.badge.set_visible(!failing.is_empty());
        self.badge.set_label(&failing.len().to_string());
        self.badge
            .set_tooltip_text(Some(&format!("Need attention: {}", names.join(", "))));
    }

    fn is_reported(&self, id: &str, since: i64) -> bool {
        let incidents = self.incidents.borrow();
        incidents.iter().any(|i| i.id == id && i.time >= since)
    }

    async fn listen(self: Rc<Self>) {
        let mut retry = FIRST_RETRY;
        while !self.stopped.get() {
            let started = Instant::now();
            self.listen_once().await;
            if self.stopped.get() {
                return;
            }
            if self.gap_since.get().is_none() {
                self.gap_since.set(Some(now()));
            }
            if started.elapsed() > Duration::from_secs(10) {
                retry = FIRST_RETRY;
            }
            // Reading the list shows in the table what is wrong with Docker.
            self.reload_soon();
            glib::timeout_future(Duration::from_secs(retry)).await;
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    /// Reads events until Docker ends the stream.
    async fn listen_once(self: &Rc<Self>) {
        let last = self.last_event.get();
        let since = format!(
            "--since={}.{:09}",
            last / 1_000_000_000,
            last % 1_000_000_000
        );
        let mut command = EVENTS.to_vec();
        command.push(&since);
        let Ok((process, lines)) = command::stream(&command) else {
            return;
        };
        self.listener.replace(Some(process.clone()));
        self.reload_soon();
        while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
            if self.stopped.get() {
                break;
            }
            match serde_json::from_str::<Event>(&line) {
                // After a reconnect the last event comes once more.
                Ok(event) if event.time_nano > self.last_event.get() => self.handle(&event),
                Ok(_) => {}
                Err(e) => eprintln!("unexpected line from docker events: {e}"),
            }
        }
        process.force_exit();
    }

    fn handle(self: &Rc<Self>, event: &Event) {
        self.last_event.set(event.time_nano);
        let trouble = self.tracker.borrow_mut().event(event);
        if let Some(trouble) = trouble {
            self.add(trouble);
        }
        self.reload_soon();
    }

    fn add(&self, trouble: Trouble) {
        let incident = Incident {
            id: trouble.id,
            name: trouble.name,
            text: trouble.text,
            time: trouble.time,
        };
        let mut incidents = self.incidents.borrow_mut();
        incidents.retain(|i| i.id != incident.id);
        incidents.push(incident.clone());
        drop(incidents);
        self.show_incidents();
        if let Some(report) = self.report.get().filter(|_| !trouble.repeated) {
            report(&incident);
        }
    }

    fn show_incidents(&self) {
        let incidents = self.incidents.borrow();
        let mut lines: Vec<String> = incidents
            .iter()
            .rev()
            .take(SHOWN)
            .map(|i| format!("{}  {} {}", clock(i.time), i.name, i.text))
            .collect();
        if incidents.len() > SHOWN {
            lines.push(format!("and {} more", incidents.len() - SHOWN));
        }
        self.bar.show(&lines);
    }

    fn reload_soon(self: &Rc<Self>) {
        if self.reload_planned.replace(true) {
            return;
        }
        let watcher = self.clone();
        glib::timeout_add_local_once(GATHER, move || {
            watcher.reload_planned.set(false);
            if !watcher.stopped.get() {
                watcher.section.reload();
            }
        });
    }
}
