//! The text of a file and a form that makes changes in it. The text is what counts.

use std::cell::{Cell, RefCell};

use adw::gtk;
use adw::prelude::*;

use super::later::Later;
use crate::ui::common_ends;

pub const REFUSED: &str = "The form cannot make this change safely. Edit the text instead.";

pub struct Source {
    buffer: gtk::TextBuffer,
    /// The text that the fields of the form were made from.
    shown: RefCell<String>,
    /// The program itself is filling the fields, so their signals mean nothing.
    filling: Cell<bool>,
    /// Why the last change was not possible.
    pub problem: gtk::Label,
    /// The change of a field where the user is still typing.
    pub later: Later,
}

/// What has become of a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Done,
    Refused,
    /// The text was changed by hand, so the form has to be filled again.
    Outdated,
}

impl Source {
    pub fn new(buffer: &gtk::TextBuffer) -> Self {
        let problem = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .css_classes(["error"])
            .build();
        Self {
            buffer: buffer.clone(),
            shown: RefCell::default(),
            filling: Cell::new(false),
            problem,
            later: Later::default(),
        }
    }

    /// The current text, for filling the form from it.
    pub fn read(&self) -> String {
        self.later.forget();
        let text = text_of(&self.buffer);
        self.shown.replace(text.clone());
        text
    }

    pub fn is_outdated(&self) -> bool {
        text_of(&self.buffer) != *self.shown.borrow()
    }

    pub fn is_filling(&self) -> bool {
        self.filling.get()
    }

    /// Fills fields without taking that for changes by the user.
    pub fn fill(&self, fill: impl FnOnce()) {
        let before = self.filling.replace(true);
        fill();
        self.filling.set(before);
    }

    /// Fills a part of the form again after a change made by the form itself.
    pub fn refill(&self, fill: impl FnOnce(&str)) {
        let text = self.shown.borrow().clone();
        self.fill(|| fill(&text));
    }

    /// Shows a problem above the form, or removes the old one.
    pub fn say(&self, problem: Option<&str>) {
        self.problem.set_visible(problem.is_some());
        self.problem.set_label(problem.unwrap_or_default());
    }

    /// Makes one change in the text. The fields stay as they are, so the user can go on
    /// typing.
    pub fn apply(&self, edit: impl FnOnce(&str) -> Result<String, String>) -> Applied {
        if self.filling.get() {
            return Applied::Refused;
        }
        if self.is_outdated() {
            return Applied::Outdated;
        }
        let result = edit(&self.shown.borrow());
        match result {
            Ok(new) => {
                self.say(None);
                self.shown.replace(new.clone());
                replace(&self.buffer, &new);
                Applied::Done
            }
            Err(problem) => {
                self.say(Some(&problem));
                Applied::Refused
            }
        }
    }
}

pub fn text_of(buffer: &gtk::TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, true).into()
}

/// Changes only the part that differs, so the cursor and the scroll position stay.
fn replace(buffer: &gtk::TextBuffer, new: &str) {
    let old: Vec<char> = text_of(buffer).chars().collect();
    let new: Vec<char> = new.chars().collect();
    let (head, tail) = common_ends(&old, &new, char::eq);
    let mut start = buffer.iter_at_offset(head as i32);
    let mut end = buffer.iter_at_offset((old.len() - tail) as i32);
    let middle: String = new[head..new.len() - tail].iter().collect();
    buffer.begin_user_action();
    buffer.delete(&mut start, &mut end);
    buffer.insert(&mut start, &middle);
    buffer.end_user_action();
}

/// Takes the focus out of a form whose fields are about to be replaced: GTK complains
/// about a field that disappears with it.
pub fn release_focus(form: &gtk::Box) {
    if let Some(root) = form.root()
        && root.focus().is_some_and(|focus| focus.is_ancestor(form))
    {
        root.set_focus(None::<&gtk::Widget>);
    }
}
