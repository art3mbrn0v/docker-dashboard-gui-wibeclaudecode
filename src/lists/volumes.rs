//! The Volumes section.

use std::rc::Rc;

use adw::prelude::*;

use super::removal::{Removal, Target, in_use};
use super::section::Section;
use super::{by_count, by_size, files_dialog};
use crate::docker::{self, Kind, Volume, units};
use crate::ui::table::{self, Column};
use crate::ui::{icon_button, line, on};

pub fn volumes() -> Rc<Section> {
    let removal = Removal::new();
    let buttons = removal.clone();
    let table = table::build(vec![
        Column::new("Name", |v: &Volume| v.name.clone()).wide(),
        Column::new("Project", |v: &Volume| v.project().to_owned()),
        Column::new("Size", |v: &Volume| units::known(&v.size).to_owned())
            .sorted_by(|a, b| by_size(&a.size, &b.size)),
        Column::new("Containers", |v: &Volume| units::known(&v.links).to_owned())
            .sorted_by(|a, b| by_count(&a.links, &b.links)),
        Column::new("Driver", |v: &Volume| v.driver.clone()),
        Column::widgets("Actions", move |v: &Volume| {
            let files = icon_button("folder-symbolic", &format!("Files in {}", v.name));
            let name = v.name.clone();
            files.connect_clicked(on(&buttons, move |removal, _| {
                files_dialog::open_volume(&removal.bar.widget, &name);
            }));
            let delete = buttons.button(Target {
                kind: Kind::Volume,
                id: v.name.clone(),
                name: v.name.clone(),
                blocked: in_use(&v.links),
                warning: "All data in it will be lost for good.",
            });
            let cell = line(0);
            cell.append(&files);
            cell.append(&delete);
            cell.upcast()
        }),
    ]);
    let section = Section::new("Volumes", "drive-harddisk-symbolic", table, |section| {
        docker::volumes(move |early| section.show_early(early))
    })
    .slow_because("Docker is measuring disk space, this may take a while");
    removal.attach(&section);
    section
}
