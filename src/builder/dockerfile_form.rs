//! The form for a Dockerfile: its images, and the steps of each one in order.

use std::ops::Range;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::dockerfile::{self, INSTRUCTIONS, Stage, Step};
use super::source::{Applied, Source, release_focus};
use crate::docker::names::check_stage;
use crate::ui::{ask, boxed_list, icon_button, line, margins, on, on_async, scroll, stack_of};

pub struct DockerfileForm {
    pub widget: gtk::Box,
    images: gtk::Box,
    pub source: Source,
}

impl DockerfileForm {
    pub fn new(text: &gtk::TextBuffer) -> Rc<Self> {
        let add = gtk::Button::builder()
            .label("Add Image…")
            .tooltip_text("One more image in this file, built on the first one")
            .halign(gtk::Align::Start)
            .build();
        let form = Rc::new(Self {
            widget: stack_of(18),
            images: stack_of(24),
            source: Source::new(text),
        });
        form.widget.append(&form.source.problem);
        form.widget.append(&form.images);
        form.widget.append(&add);
        add.connect_clicked(on_async(&form, Self::ask_for_image));
        form
    }

    /// The images of the current text.
    pub fn stages(&self) -> Vec<Stage> {
        dockerfile::stages(&dockerfile::steps(&self.source.read()))
    }

    /// Fills the form from the current text.
    pub fn show(self: &Rc<Self>) {
        let steps = dockerfile::steps(&self.source.read());
        let stages = dockerfile::stages(&steps);
        self.source.say(None);
        self.source.fill(|| {
            release_focus(&self.widget);
            while let Some(old) = self.images.first_child() {
                self.images.remove(&old);
            }
            // Arguments may stand before the first image.
            let first = stages
                .first()
                .map_or(steps.len(), |stage| stage.steps.start);
            if first > 0 || stages.is_empty() {
                self.images.append(&self.steps_of(&steps, 0..first));
            }
            for stage in &stages {
                let image = stack_of(6);
                if stages.len() > 1 {
                    image.append(&heading(stage));
                }
                image.append(&self.steps_of(&steps, stage.steps.clone()));
                self.images.append(&image);
            }
        });
    }

    /// Rows of some steps, with a button for one more below them.
    fn steps_of(self: &Rc<Self>, steps: &[Step], range: Range<usize>) -> gtk::Box {
        let list = boxed_list();
        for index in range.clone() {
            list.append(&self.row(index, &steps[index], index + 1 == steps.len()));
        }
        let add = gtk::MenuButton::builder()
            .label("Add Step")
            .halign(gtk::Align::Start)
            .build();
        let form = Rc::downgrade(self);
        // Made when it is needed: a file with ten images has ten such buttons.
        add.set_create_popup_func(move |button| {
            if let Some(form) = form.upgrade() {
                button.set_popover(Some(&form.choices(range.end)));
            }
        });
        let all = stack_of(12);
        if list.first_child().is_some() {
            all.append(&list);
        }
        all.append(&add);
        all
    }

    /// The instructions to choose from; a new step comes after the first `count` ones.
    fn choices(self: &Rc<Self>, count: usize) -> gtk::Popover {
        let choices = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        for (name, _, help) in INSTRUCTIONS {
            let row = adw::ActionRow::builder()
                .title(*name)
                .subtitle(*help)
                .activatable(true)
                .build();
            choices.append(&row);
        }
        let scroll = scroll(&choices);
        scroll.set_vexpand(false);
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(420);
        scroll.set_width_request(380);
        let popover = gtk::Popover::builder().child(&scroll).build();
        let (form, weak) = (Rc::downgrade(self), popover.downgrade());
        choices.connect_row_activated(move |_, row| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            let chosen = usize::try_from(row.index()).ok();
            if let Some((name, example, _)) = chosen.and_then(|i| INSTRUCTIONS.get(i))
                && let Some(form) = form.upgrade()
            {
                // Later, because this replaces the button that the list hangs on.
                glib::idle_add_local_once(move || {
                    form.rebuild(|text| dockerfile::add(text, count, name, example));
                });
            }
        });
        popover
    }

    async fn ask_for_image(self: Rc<Self>) {
        let hint = "The name of the new image in this file. It is built on the first one, \
                    so what they have in common is stored once.";
        let name = ask::text(&self.widget, "Add an Image", hint, "Add", check_stage).await;
        if let Some(name) = name {
            self.rebuild(|text| dockerfile::add_image(text, &name));
        }
    }

    fn row(self: &Rc<Self>, index: usize, step: &Step, is_last: bool) -> gtk::Box {
        let known = INSTRUCTIONS
            .iter()
            .find(|(name, ..)| *name == step.instruction);
        let name = gtk::Label::builder()
            .label(&step.instruction)
            .xalign(0.0)
            .width_chars(12)
            .css_classes(["heading"])
            .build();
        name.set_tooltip_text(known.map(|(_, _, help)| *help));
        let arguments = gtk::Entry::builder()
            .text(&step.arguments)
            .hexpand(true)
            .sensitive(!step.is_long)
            .build();
        arguments.add_css_class("monospace");
        if step.is_long {
            arguments.set_tooltip_text(Some("Takes several lines, change it in the text"));
        }
        let instruction = step.instruction.clone();
        arguments.connect_changed(on(self, move |form, entry: &gtk::Entry| {
            let (new, instruction) = (entry.text(), instruction.clone());
            let change = on(form, move |form, ()| {
                form.apply(|text| dockerfile::change(text, index, &instruction, &new));
            });
            form.source.later.set(index, false, move || change(&()));
        }));
        let up = self.button("go-up-symbolic", "Move up", index > 0, move |text| {
            dockerfile::swap(text, index - 1)
        });
        let down = self.button("go-down-symbolic", "Move down", !is_last, move |text| {
            dockerfile::swap(text, index)
        });
        let tooltip = format!("Delete step {}", index + 1);
        let delete = self.button("user-trash-symbolic", &tooltip, true, move |text| {
            dockerfile::remove(text, index)
        });
        let row = margins(line(6), 6, 12);
        row.set_margin_end(6);
        row.append(&name);
        row.append(&arguments);
        row.append(&up);
        row.append(&down);
        row.append(&delete);
        row
    }

    fn button(
        self: &Rc<Self>,
        icon: &str,
        tooltip: &str,
        is_on: bool,
        edit: impl Fn(&str) -> Result<String, String> + 'static,
    ) -> gtk::Button {
        let button = icon_button(icon, tooltip);
        button.set_sensitive(is_on);
        let edit = Rc::new(edit);
        button.connect_clicked(on(self, move |form, _| {
            let (form, edit) = (form.clone(), edit.clone());
            // Later, because this replaces the button that is being clicked.
            glib::idle_add_local_once(move || form.rebuild(|text| edit(text)));
        }));
        button
    }

    /// A change after which the rows are different.
    fn rebuild(self: &Rc<Self>, edit: impl FnOnce(&str) -> Result<String, String>) {
        self.source.later.flush();
        if self.apply(edit) {
            self.show();
        }
    }

    /// Whether the change was made.
    fn apply(self: &Rc<Self>, edit: impl FnOnce(&str) -> Result<String, String>) -> bool {
        let applied = self.source.apply(edit);
        if applied == Applied::Outdated {
            self.show();
        }
        applied == Applied::Done
    }
}

/// "web" and "built on base".
fn heading(stage: &Stage) -> gtk::Box {
    let name = stage.name.as_deref().unwrap_or("Image without a name");
    let name = gtk::Label::builder()
        .label(name)
        .css_classes(["heading"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let note = gtk::Label::builder()
        .label(format!("built on {}", stage.base))
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let heading = line(8);
    heading.append(&name);
    heading.append(&note);
    heading
}
