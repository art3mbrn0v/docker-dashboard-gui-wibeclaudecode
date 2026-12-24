//! Buttons in the rows of the container table: protect, start, stop, restart, delete,
//! log, files, commands, and a menu with the rest.
//!
//! A protected container is stopped or restarted only after a question, and cannot be
//! deleted until the protection is removed. Deleting always asks.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use super::section::{Owner, Section};
use super::{details_dialog, exec_dialog, files_dialog};
use crate::docker::{self, Action, Container, names};
use crate::settings::protection::Protection;
use crate::ui::job::{self, Job};
use crate::ui::message_bar::MessageBar;
use crate::ui::{ask, icon_button, on};

/// A container that fails at start-up usually does so within this time.
const SECOND_LOOK: Duration = Duration::from_secs(2);

/// Called after a container was renamed, with its old and its new name.
type Renamed = Box<dyn Fn(&str, &str) -> Result<(), String>>;

pub struct Actions {
    protection: Rc<Protection>,
    renamed: Renamed,
    section: Owner,
    /// Ids of the containers that are being changed right now.
    pending: RefCell<HashSet<String>>,
    /// What failed, by container name. Stays until dismissed or tried again.
    failures: RefCell<BTreeMap<String, String>>,
    /// Cells on the screen. GTK does not build a cell again while its row is the same,
    /// so they are filled again from here.
    cells: RefCell<Vec<(glib::WeakRef<gtk::Box>, Container)>>,
    /// The line with the failures.
    bar: MessageBar,
}

impl Actions {
    pub fn new(
        protection: Rc<Protection>,
        renamed: impl Fn(&str, &str) -> Result<(), String> + 'static,
    ) -> Rc<Self> {
        let actions = Rc::new(Self {
            protection,
            renamed: Box::new(renamed),
            section: Owner::default(),
            pending: RefCell::default(),
            failures: RefCell::default(),
            cells: RefCell::default(),
            bar: MessageBar::new(gtk::RevealerTransitionType::SlideUp),
        });
        if let Some(problem) = actions.protection.problem() {
            actions.failed("", problem);
        }
        actions.bar.on_dismiss(on(&actions, |actions, _| {
            actions.failures.borrow_mut().clear();
            actions.show_failures();
        }));
        actions
    }

    /// The section to reload after an action.
    pub fn attach(&self, section: &Rc<Section>) {
        section.view.append(&self.bar.widget);
        self.section.set(section);
    }

    /// Buttons for one row, or a spinner while its container is being changed.
    pub fn buttons(self: &Rc<Self>, container: &Container) -> gtk::Widget {
        // Room for all buttons, so nothing moves when they give way to the spinner.
        let cell = gtk::Box::builder()
            .width_request(238)
            .height_request(34)
            .build();
        self.fill(&cell, container);
        let mut cells = self.cells.borrow_mut();
        cells.retain(|(cell, _)| cell.upgrade().is_some());
        cells.push((cell.downgrade(), container.clone()));
        cell.upcast()
    }

    fn refill(self: &Rc<Self>, id: &str) {
        for (cell, container) in self.cells.borrow().iter() {
            if let Some(cell) = cell.upgrade().filter(|_| container.id == id) {
                self.fill(&cell, container);
            }
        }
    }

    fn fill(self: &Rc<Self>, cell: &gtk::Box, container: &Container) {
        while let Some(old) = cell.first_child() {
            cell.remove(&old);
        }
        if self.pending.borrow().contains(&container.id) {
            let spinner = adw::Spinner::builder().margin_start(111).build();
            cell.append(&spinner);
            return;
        }
        let name = &container.name;
        let protected = self.protection.is_protected(name);
        cell.append(&self.lock(container, protected));
        for action in container.actions() {
            cell.append(&self.action_button(*action, container, protected));
        }
        self.add_tools(cell, container);
        cell.append(&self.menu(container));
    }

    fn action_button(
        self: &Rc<Self>,
        action: Action,
        container: &Container,
        protected: bool,
    ) -> gtk::Button {
        let (id, name) = (container.id.clone(), container.name.clone());
        let icon = match action {
            Action::Start => "media-playback-start-symbolic",
            Action::Stop => "media-playback-stop-symbolic",
            Action::Restart => "system-reboot-symbolic",
            Action::Remove => "user-trash-symbolic",
        };
        let button = icon_button(icon, &format!("{} {name}", action.title()));
        if protected && action == Action::Remove {
            button.set_sensitive(false);
            button.set_tooltip_text(Some(&format!("Remove the protection to delete {name}")));
        }
        button.connect_clicked(on(self, move |actions, _| {
            let run = actions.clone().run(action, id.clone(), name.clone());
            glib::spawn_future_local(run);
        }));
        button
    }

    /// Buttons that only open a window: log, files, commands.
    fn add_tools(&self, cell: &gtk::Box, container: &Container) {
        let tool = |icon: &str, tooltip: String, open: fn(&gtk::Widget, &str, &str)| {
            let button = icon_button(icon, &tooltip);
            let (id, name) = (container.id.clone(), container.name.clone());
            // The button may be replaced while its window is open, the bar stays.
            let parent = self.bar.widget.clone();
            button.connect_clicked(move |_| open(parent.upcast_ref(), &id, &name));
            cell.append(&button);
        };
        let name = &container.name;
        tool("view-list-symbolic", format!("Log of {name}"), open_log);
        tool(
            "folder-symbolic",
            format!("Files of {name}"),
            files_dialog::open,
        );
        if container.state == "running" {
            tool(
                "utilities-terminal-symbolic",
                format!("Commands in {name}"),
                exec_dialog::open,
            );
        }
    }

    /// What is needed less often.
    fn menu(self: &Rc<Self>, container: &Container) -> gtk::MenuButton {
        let menu = gio::Menu::new();
        menu.append(Some("Details"), Some("row.details"));
        menu.append(Some("Rename…"), Some("row.rename"));
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(format!("More for {}", container.name))
            .valign(gtk::Align::Center)
            .menu_model(&menu)
            .css_classes(["flat"])
            .build();
        let action = |name: &str, run: fn(&Rc<Self>, &str, &str)| {
            let (id, name_now) = (container.id.clone(), container.name.clone());
            let run = on(self, move |actions, ()| run(actions, &id, &name_now));
            gio::ActionEntry::builder(name)
                .activate(move |_: &gio::SimpleActionGroup, _, _| run(&()))
                .build()
        };
        let group = gio::SimpleActionGroup::new();
        group.add_action_entries([
            action("details", |actions, id, name| {
                details_dialog::open(&actions.bar.widget, id, name);
            }),
            action("rename", |actions, id, name| {
                let run = actions.clone().rename(id.to_owned(), name.to_owned());
                glib::spawn_future_local(run);
            }),
        ]);
        button.insert_action_group("row", Some(&group));
        button
    }

    async fn rename(self: Rc<Self>, id: String, name: String) {
        let body = "Other containers that look for the old name will not find it any more. \
                    Compose gives the old name back when it creates the container again.";
        let heading = format!("Rename {name}");
        let check = names::check_name;
        let new = ask::new_text(&self.bar.widget, &heading, body, "Rename", check, &name);
        let Some(new) = new.await else {
            return;
        };
        self.failures.borrow_mut().remove(&name);
        self.show_failures();
        let result = match docker::rename(&id, &new).await {
            Ok(()) => (self.renamed)(&name, &new),
            Err(problem) => Err(problem),
        };
        if let Err(problem) = result {
            self.failed(&name, format!("Cannot rename {name}. {problem}"));
        }
        self.section.reload();
    }

    /// The button that switches the protection.
    fn lock(self: &Rc<Self>, container: &Container, protected: bool) -> gtk::Button {
        let name = container.name.clone();
        let (icon, tooltip) = if protected {
            (
                "changes-prevent-symbolic",
                format!("Remove protection from {name}"),
            )
        } else {
            ("changes-allow-symbolic", format!("Protect {name}"))
        };
        let button = icon_button(icon, &tooltip);
        button.add_css_class(if protected { "accent" } else { "dim-label" });
        let id = container.id.clone();
        button.connect_clicked(on(self, move |actions, _| {
            // At once: a task of the schedule may be about to stop this container.
            if let Err(problem) = actions.protection.set(&name, !protected) {
                actions.failed(&name, problem);
            }
            let (actions, id) = (actions.clone(), id.clone());
            // Later, because this replaces the button that is being clicked.
            glib::idle_add_local_once(move || actions.refill(&id));
        }));
        button
    }

    /// Asks first where a wrong click would hurt.
    async fn is_confirmed(&self, action: Action, name: &str) -> bool {
        let protected = self.protection.is_protected(name);
        let body = match action {
            Action::Remove if protected => return false,
            Action::Remove => {
                "Everything changed inside the container will be lost. \
                 Its image and volumes stay."
            }
            Action::Stop | Action::Restart if protected => {
                "This container is protected. Its work will be interrupted."
            }
            _ => return true,
        };
        let verb = action.title();
        ask::confirm(&self.bar.widget, &format!("{verb} {name}?"), body, verb).await
    }

    async fn run(self: Rc<Self>, action: Action, id: String, name: String) {
        if !self.is_confirmed(action, &name).await {
            return;
        }
        // A second click may arrive before the buttons are replaced by the spinner.
        if !self.pending.borrow_mut().insert(id.clone()) {
            return;
        }
        self.failures.borrow_mut().remove(&name);
        self.show_failures();
        self.refill(&id);

        let result = docker::act(action, &id).await;

        self.pending.borrow_mut().remove(&id);
        if let Err(problem) = result {
            let verb = action.title().to_lowercase();
            self.failed(&name, format!("Cannot {verb} {name}. {problem}"));
        }
        self.refill(&id);
        // Also after a failure: the container may have changed all the same.
        self.section.reload();
        if matches!(action, Action::Start | Action::Restart) {
            glib::timeout_future(SECOND_LOOK).await;
            self.section.reload();
        }
    }

    fn failed(&self, name: &str, problem: String) {
        self.failures.borrow_mut().insert(name.to_owned(), problem);
        self.show_failures();
    }

    fn show_failures(&self) {
        let lines: Vec<String> = self.failures.borrow().values().cloned().collect();
        self.bar.show(&lines);
    }
}

fn open_log(parent: &gtk::Widget, id: &str, name: &str) {
    let command = ["docker", "logs", "--follow", "--tail=1000", id];
    job::open(parent, Job::log(format!("Log of {name}"), &command), |_| {});
}
