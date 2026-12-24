//! The Containers section.

use std::rc::Rc;

use adw::prelude::*;

use super::actions::Actions;
use super::section::Section;
use super::usage::UsageBar;
use crate::docker::{self, Container, Health, units};
use crate::settings::protection::Protection;
use crate::ui::table::{self, Column};
use crate::watch::Watcher;

/// `renamed` is called after a container was renamed, with its old and its new name.
pub fn containers(
    protection: Rc<Protection>,
    watcher: Rc<Watcher>,
    renamed: impl Fn(&str, &str) -> Result<(), String> + 'static,
) -> Rc<Section> {
    let actions = Actions::new(protection, renamed);
    let usage = UsageBar::new();
    let pointed = usage.clone();
    let buttons = actions.clone();
    let table = table::build_with_hover(
        vec![
            Column::new("Name", |c: &Container| c.name.clone()),
            Column::new("Status", |c: &Container| c.status.clone()).styled(|c| match c.health() {
                Health::Good => "success",
                Health::Bad => "error",
                Health::Idle => "dim-label",
            }),
            Column::widgets("Actions", move |c: &Container| buttons.buttons(c)),
            Column::new("Image", |c: &Container| c.image.clone()),
            Column::new("Project", |c: &Container| c.project.clone()),
            Column::new("Ports", |c: &Container| units::short_ports(&c.ports)).wide(),
            Column::new("Created", |c: &Container| {
                units::short_time(&c.created).to_owned()
            })
            .sorted_by(|a, b| a.created.cmp(&b.created)),
        ],
        move |container| pointed.point_at(container),
    );
    let section = Section::new("Containers", "view-grid-symbolic", table, move |_| {
        let watcher = watcher.clone();
        async move {
            let mut answer = docker::containers().await;
            if answer.problem.is_none() {
                watcher.observe(&mut answer.rows);
            }
            answer
        }
    });
    actions.attach(&section);
    section.view.append(&usage.bar);
    section
}
