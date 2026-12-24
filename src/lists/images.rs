//! The Images section.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;

use super::removal::{Removal, Target, in_use};
use super::section::Section;
use super::{by_count, by_size, search_dialog};
use crate::docker::{self, Image, Kind, units};
use crate::settings::Settings;
use crate::ui::on;
use crate::ui::table::{self, Column};

pub fn images(settings: Rc<Settings>) -> Rc<Section> {
    let removal = Removal::new();
    let buttons = removal.clone();
    let table = table::build(vec![
        Column::new("Repository", |i: &Image| i.repository.clone()).wide(),
        Column::new("Tag", |i: &Image| i.tag.clone()),
        Column::new("Image ID", |i: &Image| i.id.clone()),
        Column::new("Size", |i: &Image| i.size.clone()).sorted_by(|a, b| by_size(&a.size, &b.size)),
        Column::new("Containers", |i: &Image| {
            units::known(&i.containers).to_owned()
        })
        .sorted_by(|a, b| by_count(&a.containers, &b.containers)),
        Column::new("Created", |i: &Image| {
            units::short_time(&i.created).to_owned()
        })
        .sorted_by(|a, b| a.created.cmp(&b.created)),
        Column::widgets("Actions", move |i: &Image| {
            let name = i.full_name().unwrap_or_else(|| i.id.clone());
            buttons.button(Target {
                kind: Kind::Image,
                id: name.clone(),
                blocked: in_use(&i.containers),
                warning: "It has to be pulled or built again if it is needed later.",
                name,
            })
        }),
    ]);
    let section = Section::new("Images", "view-paged-symbolic", table, |_| docker::images());
    removal.attach(&section);
    let find = section.tool("Find and Pull…");
    find.connect_clicked(on(&section, move |section, button: &gtk::Button| {
        let registries = &settings.get().registries;
        let addresses: Vec<&str> = registries.iter().map(|r| r.address.as_str()).collect();
        let section = Rc::downgrade(section);
        search_dialog::open(button, &addresses, move || {
            if let Some(section) = section.upgrade() {
                section.reload();
            }
        });
    }));
    section
}
