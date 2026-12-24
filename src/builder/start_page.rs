//! What the Builder shows before a file is open: new files, ready-made stacks and the
//! projects that run on this machine.

use std::path::PathBuf;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::stacks::STACKS;
use super::{Builder, Kind, compose, dockerfile};
use crate::docker::projects;
use crate::ui::{link_row, on, on_async};

impl Builder {
    pub(super) fn start_page(self: &Rc<Self>) -> adw::PreferencesPage {
        let group = adw::PreferencesGroup::builder()
            .title("Builder")
            .description(
                "Put a file together in a form and edit its text beside it. \
                 Nothing is written or started until you say so.",
            )
            .build();
        let line = |title: &str, subtitle: &str, icon: &str| {
            let row = link_row(title, subtitle);
            row.add_prefix(&gtk::Image::from_icon_name(icon));
            group.add(&row);
            row
        };
        let compose = line(
            "New Compose File",
            "Containers that work together: images, ports, volumes, networks",
            "document-new-symbolic",
        );
        let dockerfile = line(
            "New Dockerfile",
            "Steps that build an image of your own",
            "document-new-symbolic",
        );
        let several = line(
            "New Dockerfile With Several Images",
            "Images that share a common beginning, so it is built and stored once",
            "document-new-symbolic",
        );
        let open = line("Open a File…", "", "document-open-symbolic");
        compose.connect_activated(on(self, |builder, _| {
            builder.start(Kind::Compose, None, compose::EMPTY);
        }));
        dockerfile.connect_activated(on(self, |builder, _| {
            builder.start(Kind::Dockerfile, None, dockerfile::EMPTY);
        }));
        several.connect_activated(on(self, |builder, _| {
            builder.start(Kind::Dockerfile, None, dockerfile::SEVERAL);
        }));
        open.connect_activated(on_async(self, Self::choose_and_open));
        let stacks = adw::PreferencesGroup::builder()
            .title("Ready-Made Stacks")
            .description("Several containers that are already linked, as a start for your own")
            .build();
        for stack in STACKS {
            let row = link_row(stack.title, stack.subtitle);
            row.connect_activated(on(self, move |builder, _| {
                builder.start(Kind::Compose, None, stack.text);
                builder.stack.set(Some(stack));
            }));
            stacks.add(&row);
        }
        let projects = adw::PreferencesGroup::new();
        projects.add(&self.projects);
        let page = adw::PreferencesPage::new();
        page.add(&group);
        page.add(&stacks);
        page.add(&projects);
        page
    }

    /// Lists the compose files that Docker knows from its containers.
    pub fn refresh(self: &Rc<Self>) {
        let builder = self.clone();
        glib::spawn_future_local(async move {
            let group = adw::PreferencesGroup::builder()
                .title("Projects on This Machine")
                .build();
            let (projects, note) = match projects::projects().await {
                Ok(projects) if projects.is_empty() => {
                    (projects, "No containers made by Compose".to_owned())
                }
                Ok(projects) => (projects, String::new()),
                Err(problem) => (Vec::new(), problem),
            };
            group.set_description(Some(&glib::markup_escape_text(&note)));
            for project in &projects {
                for file in project.files() {
                    let row = link_row(&project.name, &format!("{file}\n{}", project.status));
                    let path = PathBuf::from(file);
                    row.connect_activated(on(&builder, move |builder, _| builder.open(&path)));
                    group.add(&row);
                }
            }
            builder.projects.set_child(Some(&group));
        });
    }
}
