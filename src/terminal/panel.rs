//! The assistant beside the terminal: it shows an [`Advice`] and types what is chosen.

use std::cell::RefCell;
use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;

use super::advice::{Advice, Explained};
use super::recipes::GROUPS;
use crate::ui::{margins, message, plain_row, scroll, stack_of};

/// More rows take time to build, and typing on narrows them down.
const MOST_ROWS: usize = 60;
/// Offers above the explanation of what is typed, so that it stays on the screen.
const FIRST_OFFERS: usize = 6;

/// What a click wants to have in the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    /// A whole command, without `docker`.
    Command(String),
    /// The rest of the word at the cursor.
    Rest(String),
}

type Listener = Rc<dyn Fn(Wish)>;

pub struct Panel {
    pub widget: gtk::Box,
    pub search: gtk::SearchEntry,
    body: gtk::ScrolledWindow,
    shown: RefCell<Option<Advice>>,
    choose: Listener,
}

impl Panel {
    pub fn new(choose: impl Fn(Wish) + 'static) -> Self {
        let search = gtk::SearchEntry::builder()
            .placeholder_text("What do you want to do?")
            .tooltip_text("Search in common tasks and in all commands of Docker")
            .build();
        let body = scroll(&adw::Bin::new());
        let widget = stack_of(0);
        widget.append(&margins(search.clone(), 12, 12));
        widget.append(&body);
        Self {
            widget,
            search,
            body,
            shown: RefCell::default(),
            choose: Rc::new(choose),
        }
    }

    pub fn show(&self, advice: Advice) {
        if self.shown.borrow().as_ref() == Some(&advice) {
            return;
        }
        let content = margins(stack_of(18), 6, 12);
        match &advice {
            Advice::Start => self.add_recipes(&content),
            Advice::Busy => content.append(&hint(
                "A program is running in the terminal. The assistant is back when it has ended. \
                 Ctrl+C ends most programs.",
            )),
            Advice::NoDocker => content.append(&hint(
                "The program docker does not answer, so its commands cannot be explained.",
            )),
            Advice::Found(found) if found.is_empty() => content.append(&hint("Nothing found")),
            Advice::Found(found) => {
                let found = found.iter().map(|(task, command)| (&**task, &**command));
                content.append(&self.tasks("Found", found));
            }
            Advice::Command(explained) => self.add_explained(&content, explained),
        }
        self.body.set_child(Some(&content));
        self.body.vadjustment().set_value(0.0);
        self.shown.replace(Some(advice));
    }

    fn add_recipes(&self, content: &gtk::Box) {
        content.append(&hint(
            "Type docker and a space: every word is explained here, with what can follow. A \
             click on a row types it for you, Enter stays yours.",
        ));
        for (title, recipes) in GROUPS {
            let recipes = recipes.iter().map(|recipe| (recipe.task, recipe.command));
            content.append(&self.tasks(title, recipes));
        }
    }

    fn tasks<'a>(
        &self,
        title: &str,
        tasks: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder().title(title).build();
        for (task, command) in tasks.take(MOST_ROWS) {
            let row = plain_row(task, &format!("docker {}", command.trim_end()));
            self.make_choice(&row, Wish::Command(command.to_owned()));
            group.add(&row);
        }
        group
    }

    fn add_explained(&self, content: &gtk::Box, explained: &Explained) {
        let head = stack_of(6);
        let command = message();
        command.set_label(&explained.command);
        command.add_css_class("title-4");
        head.append(&command);
        head.append(&hint(&explained.about));
        for warning in &explained.warnings {
            let text = message();
            text.set_label(&warning.text);
            text.add_css_class(if warning.is_serious {
                "error"
            } else {
                "warning"
            });
            head.append(&text);
        }
        content.append(&head);
        if !explained.offers.is_empty() {
            content.append(&self.offers(explained));
        } else if !explained.next.is_empty() {
            content.append(&hint(&format!("Next: {}", explained.next)));
        }
        if explained.has_options {
            content.append(&hint("Type - to see the options"));
        }
        if !explained.parts.is_empty() {
            let group = adw::PreferencesGroup::builder().title("Typed").build();
            for part in &explained.parts {
                let row = plain_row(&part.text, &part.about);
                if !part.is_known {
                    row.add_css_class("error");
                }
                group.add(&row);
            }
            content.append(&group);
        }
    }

    fn offers(&self, explained: &Explained) -> adw::PreferencesGroup {
        let title = format!("Next: {}", explained.next);
        let group = adw::PreferencesGroup::new();
        // A title is markup, and this one may have a name of Docker in it.
        group.set_title(&gtk::glib::markup_escape_text(&title));
        let first = if explained.parts.is_empty() {
            MOST_ROWS
        } else {
            FIRST_OFFERS
        };
        let hidden: Vec<adw::ActionRow> = (explained.offers.iter().take(MOST_ROWS))
            .enumerate()
            .filter_map(|(number, offer)| {
                let row = plain_row(&offer.text, &offer.about);
                self.make_choice(&row, Wish::Rest(offer.rest.clone()));
                group.add(&row);
                row.set_visible(number < first);
                (number >= first).then_some(row)
            })
            .collect();
        if !hidden.is_empty() {
            let more = plain_row(&format!("{} More", hidden.len()), "");
            more.set_activatable(true);
            more.connect_activated(move |more| {
                more.set_visible(false);
                hidden.iter().for_each(|row| row.set_visible(true));
            });
            group.add(&more);
        }
        if explained.offers.len() > MOST_ROWS {
            group.add(&plain_row("There are more", "Type on to see them"));
        }
        group
    }

    fn make_choice(&self, row: &adw::ActionRow, wish: Wish) {
        row.set_activatable(true);
        row.set_tooltip_text(Some("Type it in the terminal"));
        let choose = self.choose.clone();
        row.connect_activated(move |_| choose(wish.clone()));
    }
}

fn hint(text: &str) -> gtk::Label {
    let hint = message();
    hint.set_label(text);
    hint.add_css_class("dim-label");
    hint
}
