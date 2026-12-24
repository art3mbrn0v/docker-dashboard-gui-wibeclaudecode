//! The Networks section.

use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::removal::{Removal, Target};
use super::section::Section;
use crate::docker::{self, Kind, Network, names};
use crate::links;
use crate::ui::table::{self, Column};
use crate::ui::{ask, on};

pub fn networks() -> Rc<Section> {
    let removal = Removal::new();
    let buttons = removal.clone();
    let table = table::build(vec![
        Column::new("Name", |n: &Network| n.name.clone()),
        Column::new("Project", |n: &Network| n.project.clone()),
        Column::new("Driver", |n: &Network| n.driver.clone()),
        Column::new("Addresses", |n: &Network| n.subnet.clone()),
        Column::new("Internet", |n: &Network| {
            if n.internal || n.driver == "null" {
                "No".to_owned()
            } else {
                "Yes".to_owned()
            }
        }),
        Column::new("Containers", |n: &Network| n.containers.join(", ")).wide(),
        Column::widgets("Actions", move |n: &Network| {
            let blocked = if n.is_built_in() {
                Some("it belongs to Docker itself".to_owned())
            } else {
                // Docker would allow it for stopped ones, and they could not start again.
                (!n.containers.is_empty()).then(|| "containers use it".to_owned())
            };
            buttons.button(Target {
                kind: Kind::Network,
                id: n.id.clone(),
                name: n.name.clone(),
                blocked,
                warning: "Compose makes its networks again at the next start.",
            })
        }),
    ]);
    let icon = "network-workgroup-symbolic";
    let section = Section::new("Networks", icon, table, |_| docker::networks());
    removal.attach(&section);
    let create = section.tool("Create Network…");
    create.connect_clicked(on(&removal, |removal, button: &gtk::Button| {
        glib::spawn_future_local(create_network(removal.clone(), button.clone()));
    }));
    let map = section.tool("Map…");
    map.set_tooltip_text(Some("Which containers use each other"));
    map.connect_clicked(links::open_running);
    section
}

async fn create_network(removal: Rc<Removal>, button: gtk::Button) {
    let hint = "Containers in one network find each other by name";
    let name = ask::text(&button, "Create Network", hint, "Create", names::check_name);
    let Some(name) = name.await else {
        return;
    };
    let result = docker::create_network(&name).await;
    removal.finished(result.map_err(|e| format!("Cannot create {name}. {e}")));
}
