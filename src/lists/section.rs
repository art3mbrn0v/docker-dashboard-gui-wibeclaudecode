//! A section with a table: loads its rows from Docker and shows how that went.

use std::cell::{Cell, OnceCell};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use crate::docker::Answer;
use crate::ui::table::{self, Table};
use crate::ui::{self, margins};

type Rows = Answer<glib::BoxedAnyObject>;
/// Loads the rows. It may hand over incomplete ones first, through the section.
type Load = Box<dyn Fn(Rc<Section>) -> Pin<Box<dyn Future<Output = Rows>>>>;
type Same = fn(&glib::BoxedAnyObject, &glib::BoxedAnyObject) -> bool;

/// Quick answers come before this, so the spinner does not flash for them.
const SPINNER_DELAY: Duration = Duration::from_millis(300);

pub struct Section {
    pub title: &'static str,
    pub icon: &'static str,
    /// The pages with the lines about problems and progress under them.
    pub view: gtk::Box,
    /// "blank" until the first answer or the spinner, then "loading", "table",
    /// "empty" or "error".
    pages: gtk::Stack,
    loading: adw::StatusPage,
    updating: gtk::Revealer,
    note: gtk::Label,
    /// The line about what could not be loaded, under a table that is still useful.
    problem: gtk::Revealer,
    problem_text: gtk::Label,
    /// When the rows on the screen were loaded.
    loaded_at: Cell<i64>,
    store: gio::ListStore,
    error: adw::StatusPage,
    load: Load,
    same: Same,
    /// A request to Docker is running.
    busy: Cell<bool>,
    /// Something changed during that request, so its answer may already be old.
    again: Cell<bool>,
}

impl Section {
    /// `load` gets the section, for rows that can be shown early.
    pub fn new<T, F>(
        title: &'static str,
        icon: &'static str,
        table: Table,
        load: impl Fn(Rc<Self>) -> F + 'static,
    ) -> Rc<Self>
    where
        T: PartialEq + 'static,
        F: Future<Output = Answer<T>> + 'static,
    {
        let loading = adw::StatusPage::builder()
            .title(format!("Loading {title}…"))
            .build();
        loading.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&loading))));
        let empty = adw::StatusPage::builder()
            .icon_name(icon)
            .title(format!("No {title}"))
            .build();
        let error = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(format!("Cannot Load {title}"))
            .build();
        let pages = gtk::Stack::builder().vexpand(true).build();
        pages.add_named(&gtk::Box::default(), Some("blank"));
        pages.add_named(&loading, Some("loading"));
        pages.add_named(&table.widget, Some("table"));
        pages.add_named(&empty, Some("empty"));
        pages.add_named(&error, Some("error"));

        let note = gtk::Label::builder()
            .label("Updating…")
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let progress = margins(ui::line(12), 8, 0);
        progress.set_halign(gtk::Align::Center);
        progress.append(&adw::Spinner::new());
        progress.append(&note);
        let updating = slide_up(&progress);

        let problem_text = ui::message();
        let line = margins(ui::line(12), 8, 12);
        line.add_css_class("error");
        line.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        line.append(&problem_text);
        let problem = slide_up(&line);

        let view = ui::stack_of(0);
        view.append(&pages);
        view.append(&problem);
        view.append(&updating);
        Rc::new(Self {
            title,
            icon,
            view,
            pages,
            loading,
            updating,
            note,
            problem,
            problem_text,
            loaded_at: Cell::new(0),
            store: table.rows,
            error,
            load: Box::new(move |section| {
                let answer = load(section);
                Box::pin(async move { boxed(answer.await) })
            }),
            same: table::same::<T>,
            busy: Cell::new(false),
            again: Cell::new(false),
        })
    }

    /// Adds a button above the table.
    pub fn tool(&self, label: &str) -> gtk::Button {
        let button = gtk::Button::builder()
            .label(label)
            .halign(gtk::Align::Start)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .build();
        self.view.prepend(&button);
        button
    }

    /// Explains a wait that can be long, next to the spinner.
    pub fn slow_because(self: Rc<Self>, reason: &str) -> Rc<Self> {
        self.loading.set_description(Some(reason));
        self.note.set_label(&format!("Updating… {reason}"));
        self
    }

    /// Asks Docker again. The old rows stay on the screen until the answer comes.
    /// While one request is running, further ones are ignored: they would only
    /// make Docker do the same work twice.
    pub fn refresh(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        let section = self.clone();
        glib::timeout_add_local_once(SPINNER_DELAY, move || section.show_progress());
        let section = self.clone();
        glib::spawn_future_local(async move {
            let answer = (section.load)(section.clone()).await;
            section.busy.set(false);
            section.show(answer);
            if section.again.replace(false) {
                section.refresh();
            }
        });
    }

    /// Like `refresh`, but never skipped: during a running request it waits its turn.
    pub fn reload(self: &Rc<Self>) {
        if self.busy.get() {
            self.again.set(true);
        } else {
            self.refresh();
        }
    }

    fn show_progress(&self) {
        if !self.busy.get() {
            return;
        }
        if self.pages.visible_child_name().as_deref() == Some("blank") {
            self.pages.set_visible_child_name("loading");
        } else {
            self.updating.set_reveal_child(true);
        }
    }

    /// Shows incomplete rows while the rest is still loading. Complete rows from
    /// the last time are better than these, so they are left alone.
    pub fn show_early<T: 'static>(self: &Rc<Self>, early: Vec<T>) {
        if self.store.n_items() > 0 {
            return;
        }
        let early: Vec<_> = early.into_iter().map(table::row).collect();
        self.store.extend_from_slice(&early);
        self.pages.set_visible_child_name("table");
        let section = self.clone();
        glib::timeout_add_local_once(SPINNER_DELAY, move || section.show_progress());
    }

    /// Touches only the rows that differ. A rebuilt row loses its place on the screen,
    /// the keyboard focus, and a click that is just being made in it.
    fn replace_changed(&self, new: &[glib::BoxedAnyObject]) {
        let old: Vec<glib::BoxedAnyObject> = self.store.iter().flatten().collect();
        if old.len() == new.len() {
            for (index, (old, new)) in old.iter().zip(new).enumerate() {
                if !(self.same)(old, new) {
                    self.store
                        .splice(index as u32, 1, std::slice::from_ref(new));
                }
            }
            return;
        }
        let (head, tail) = ui::common_ends(&old, new, self.same);
        let removed = old.len() - head - tail;
        self.store
            .splice(head as u32, removed as u32, &new[head..new.len() - tail]);
    }

    /// Shows everything that could be loaded, and a line about what could not.
    fn show(&self, answer: Rows) {
        self.updating.set_reveal_child(false);
        let keep_old = answer.rows.is_empty() && self.store.n_items() > 0;
        let page = match (&answer.problem, answer.rows.is_empty()) {
            (Some(_), true) if keep_old => "table",
            (Some(problem), true) => {
                // The description is markup, and Docker's text may contain < and &.
                self.error
                    .set_description(Some(&glib::markup_escape_text(problem)));
                "error"
            }
            (None, true) => "empty",
            (_, false) => "table",
        };
        match &answer.problem {
            Some(problem) if page == "table" => {
                let age = if keep_old {
                    format!(
                        "This is old data from {}. ",
                        ui::clock(self.loaded_at.get())
                    )
                } else {
                    String::new()
                };
                self.problem_text.set_label(&format!("{age}{problem}"));
                self.problem.set_reveal_child(true);
            }
            _ => self.problem.set_reveal_child(false),
        }
        if answer.problem.is_none() || !answer.rows.is_empty() {
            self.replace_changed(&answer.rows);
            self.loaded_at.set(ui::now());
        }
        self.pages.set_visible_child_name(page);
    }
}

fn slide_up(child: &gtk::Box) -> gtk::Revealer {
    gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideUp)
        .child(child)
        .build()
}

fn boxed<T: 'static>(answer: Answer<T>) -> Rows {
    Answer {
        rows: answer.rows.into_iter().map(table::row).collect(),
        problem: answer.problem,
    }
}

/// The section that something belongs to. It is made after its buttons, and they must not
/// keep it alive.
#[derive(Default)]
pub struct Owner(OnceCell<Weak<Section>>);

impl Owner {
    pub fn set(&self, section: &Rc<Section>) {
        let first = self.0.set(Rc::downgrade(section)).is_ok();
        assert!(first, "it belongs to one section only");
    }

    pub fn reload(&self) {
        if let Some(section) = self.0.get().and_then(Weak::upgrade) {
            section.reload();
        }
    }
}
