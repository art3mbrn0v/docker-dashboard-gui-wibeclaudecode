//! The Statistics page: disk, containers, load, and what deserves attention.
//! Every part loads by itself, so a slow or broken one does not hide the others.

mod facts;
mod groups;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, glib};
use adw::prelude::*;

use crate::docker::inspect::{self, Details};
use crate::docker::{self, Answer, Container, Health};
use crate::ui::{margins, plain_row, stack_of, wide_page};
use facts::Load;
use groups::{
    attention_group, container_row, disk_group, disk_place, group, limits_row, machine_group,
    port_group, problem_row, total_row,
};

/// How often the containers and their load are read while the page is on the screen.
const EVERY: Duration = Duration::from_secs(10);

/// The lists of running and of stopped containers are made anew every few seconds and have
/// to stay open or closed, the way the user left them.
#[derive(Clone)]
struct IsOpen(Rc<Cell<bool>>);

pub struct Statistics {
    pub view: gtk::ScrolledWindow,
    disk: adw::Bin,
    containers: adw::Bin,
    ports: adw::Bin,
    attention: adw::Bin,
    machine: adw::Bin,
    disk_busy: Cell<bool>,
    load_busy: Cell<bool>,
    /// The containers were shown at least once.
    has_containers: Cell<bool>,
    running_open: IsOpen,
    stopped_open: IsOpen,
}

impl Statistics {
    pub fn new() -> Rc<Self> {
        let content = margins(stack_of(24), 24, 12);
        let [containers, attention, ports, disk, machine] = [
            "Containers",
            "Worth a Look",
            "Ports in Use",
            "Disk Space",
            "This Docker",
        ]
        .map(|title| {
            let group = group(title);
            let row = adw::ActionRow::builder().title("Asking Docker…").build();
            row.add_prefix(&adw::Spinner::new());
            group.add(&row);
            let part = adw::Bin::builder().child(&group).build();
            content.append(&part);
            part
        });
        let open = || IsOpen(Rc::new(Cell::new(true)));
        let page = Rc::new(Self {
            view: wide_page(&content),
            disk,
            containers,
            ports,
            attention,
            machine,
            disk_busy: Cell::new(false),
            load_busy: Cell::new(false),
            has_containers: Cell::new(false),
            running_open: open(),
            stopped_open: open(),
        });
        let weak = Rc::downgrade(&page);
        glib::timeout_add_local(EVERY, move || match weak.upgrade() {
            Some(page) => {
                if page.view.is_mapped() {
                    page.refresh_containers();
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        page
    }

    pub fn refresh(self: &Rc<Self>) {
        self.refresh_containers();
        if self.disk_busy.replace(true) {
            return;
        }
        let page = self.clone();
        glib::spawn_future_local(async move {
            let machine = facts::machine().await;
            page.machine.set_child(Some(&machine_group(&machine)));
            let disk = facts::disk().await;
            let place = machine.as_ref().ok().and_then(disk_place);
            page.disk.set_child(Some(&disk_group(&disk, place)));
            page.disk_busy.set(false);
        });
    }

    fn refresh_containers(self: &Rc<Self>) {
        if self.load_busy.replace(true) {
            return;
        }
        let page = self.clone();
        glib::spawn_future_local(async move {
            let containers = docker::containers().await;
            // The first time the list is shown before the slow measuring.
            if !page.has_containers.replace(true) {
                page.show_containers(&containers, None, &[], None);
            }
            let details = inspect::inspect_all().await;
            let findings = facts::findings(&details.rows, &docker::image_ids().await);
            let problem = details.problem.as_deref();
            page.attention
                .set_child(Some(&attention_group(&findings, problem)));
            let ports = facts::used_ports(&details.rows);
            page.ports.set_child(Some(&port_group(&ports, problem)));
            let loads = facts::loads().await;
            let problem = loads.problem.as_deref();
            page.show_containers(&containers, Some(&details.rows), &loads.rows, problem);
            page.load_busy.set(false);
        });
    }

    /// `details` and `loads` come later than the list itself.
    fn show_containers(
        &self,
        all: &Answer<Container>,
        details: Option<&[Details]>,
        loads: &[Load],
        problem: Option<&str>,
    ) {
        let group = group("Containers");
        let bad = all.rows.iter().filter(|c| c.health() == Health::Bad);
        let bad = bad.count();
        let (up, down): (Vec<&Container>, Vec<&Container>) =
            all.rows.iter().partition(|c| c.state == "running");
        group.set_description(Some(&format!(
            "{} running, {} not running, {bad} in trouble",
            up.len(),
            down.len()
        )));
        let problem = all.problem.as_deref().or(problem);
        if let Some(problem) = problem {
            group.add(&problem_row(problem));
        }
        if !loads.is_empty() {
            group.add(&total_row(loads));
        }
        if let Some(details) = details.filter(|all| all.iter().any(|c| c.state.running)) {
            group.add(&limits_row(details));
        }
        if !up.is_empty() {
            group.add(&self.container_list("Running", &up, loads, &self.running_open));
        }
        if !down.is_empty() {
            group.add(&self.container_list("Not Running", &down, loads, &self.stopped_open));
        }
        if all.rows.is_empty() && problem.is_none() {
            group.add(&plain_row("No Containers", ""));
        }
        self.containers.set_child(Some(&group));
    }

    fn container_list(
        &self,
        title: &str,
        containers: &[&Container],
        loads: &[Load],
        open: &IsOpen,
    ) -> adw::ExpanderRow {
        let list = adw::ExpanderRow::builder()
            .title(format!("{title} ({})", containers.len()))
            .expanded(open.0.get())
            .build();
        let open = open.clone();
        list.connect_expanded_notify(move |list| open.0.set(list.is_expanded()));
        for container in containers {
            let load = loads.iter().find(|load| load.name == container.name);
            list.add_row(&container_row(&self.view, container, load));
        }
        list
    }
}
