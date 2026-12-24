//! The delete button in the rows of images, volumes and networks.

use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::count;
use super::section::{Owner, Section};
use crate::docker::{self, Kind};
use crate::ui::message_bar::MessageBar;
use crate::ui::{ask, icon_button, on};

/// What the button of one row deletes.
pub struct Target {
    pub kind: Kind,
    /// For Docker.
    pub id: String,
    /// For people.
    pub name: String,
    /// Why it cannot be deleted now; the button is off then.
    pub blocked: Option<String>,
    pub warning: &'static str,
}

/// Why something with this many containers cannot be deleted. Docker itself refuses
/// if the number is not known.
pub fn in_use(containers: &str) -> Option<String> {
    match count(containers) {
        0 => None,
        1 => Some("a container uses it".to_owned()),
        many => Some(format!("{many} containers use it")),
    }
}

pub struct Removal {
    section: Owner,
    /// The line with the problem.
    pub bar: MessageBar,
}

impl Removal {
    pub fn new() -> Rc<Self> {
        let removal = Rc::new(Self {
            section: Owner::default(),
            bar: MessageBar::new(gtk::RevealerTransitionType::SlideUp),
        });
        let dismiss = on(&removal, |removal, _| removal.bar.show(&[]));
        removal.bar.on_dismiss(dismiss);
        removal
    }

    pub fn attach(&self, section: &Rc<Section>) {
        section.view.append(&self.bar.widget);
        self.section.set(section);
    }

    /// Something in the section was changed, or could not be: shows the problem under the
    /// table, or removes an old one, and reads the table again.
    pub fn finished(&self, result: Result<(), String>) {
        self.bar.show(result.err().as_slice());
        self.section.reload();
    }

    pub fn button(self: &Rc<Self>, target: Target) -> gtk::Widget {
        let tooltip = match &target.blocked {
            Some(reason) => format!("Cannot delete {}: {reason}", target.name),
            None => format!("Delete {}", target.name),
        };
        let button = icon_button("user-trash-symbolic", &tooltip);
        button.set_halign(gtk::Align::Start);
        button.set_sensitive(target.blocked.is_none());
        let target = Rc::new(target);
        button.connect_clicked(on(self, move |removal, button: &gtk::Button| {
            glib::spawn_future_local(removal.clone().run(button.clone(), target.clone()));
        }));
        button.upcast()
    }

    async fn run(self: Rc<Self>, button: gtk::Button, target: Rc<Target>) {
        let name = &target.name;
        let heading = format!("Delete {name}?");
        if target.blocked.is_some()
            || !ask::confirm(&self.bar.widget, &heading, target.warning, "Delete").await
        {
            return;
        }
        button.set_sensitive(false);
        self.bar.show(&[]);
        let result = docker::remove(target.kind, &target.id).await;
        button.set_sensitive(true);
        self.finished(result.map_err(|e| format!("Cannot delete {name}. {e}")));
    }
}
