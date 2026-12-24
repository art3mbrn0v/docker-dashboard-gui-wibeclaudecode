//! Ports, volumes and the like in the compose form: a row of fields for each entry.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::gtk::{self, glib};
use adw::prelude::*;

use super::compose::{self, Entry, List, Row};
use super::compose_form::ComposeForm;
use crate::ui::{icon_button, line, on, window_of};

/// How the form calls a list and the fields of its entries.
pub struct Texts {
    pub list: List,
    title: &'static str,
    hint: &'static str,
    fields: &'static [&'static str],
}

/// The field for the options of a volume, which is narrow.
const READ_ONLY: &str = "ro";
/// Where a container finds the shared folder.
const SHARED_INSIDE: &str = "/shared";

pub const LISTS: &[Texts] = &[
    Texts {
        list: List::Ports,
        title: "Ports",
        hint: "Start with 127.0.0.1: to keep the port on this machine",
        fields: &["127.0.0.1:8080", "80"],
    },
    Texts {
        list: List::Volumes,
        title: "Volumes",
        hint: "A name keeps data in a volume, a path like ./data uses a folder",
        fields: &["Name or path here", "/path/inside", READ_ONLY],
    },
    Texts {
        list: List::Environment,
        title: "Environment",
        hint: "Passwords written here can be read by everyone who has the file",
        fields: &["NAME", "value"],
    },
    Texts {
        list: List::Networks,
        title: "Networks",
        hint: "Services in one network find each other by name. \
               Empty means the network of the project",
        fields: &["Name"],
    },
    Texts {
        list: List::DependsOn,
        title: "Starts After",
        hint: "Other services of this file that have to start first",
        fields: &["Service"],
    },
];

const IN_DETAIL: &str = "Written in detail, change it in the text";

pub struct ListGroup {
    form: Weak<ComposeForm>,
    texts: &'static Texts,
    pub widget: adw::PreferencesGroup,
    rows: RefCell<Vec<Rc<EntryRow>>>,
}

struct EntryRow {
    widget: gtk::Box,
    /// Empty if the entry is written in detail.
    fields: Vec<gtk::Entry>,
    /// The place in the file and what the fields held then; nothing for a new row.
    origin: RefCell<Option<(usize, Vec<String>)>>,
}

impl EntryRow {
    fn cells(&self) -> Vec<String> {
        let fields = self.fields.iter();
        fields.map(|field| field.text().into()).collect()
    }
}

impl ListGroup {
    /// Without `entries` the list is written in a way the form does not know.
    pub fn new(
        form: &Rc<ComposeForm>,
        texts: &'static Texts,
        entries: Option<Vec<Entry>>,
    ) -> Rc<Self> {
        let title = texts.title;
        let add = icon_button("list-add-symbolic", &format!("Add to {title}"));
        add.set_sensitive(entries.is_some());
        let hint = entries.as_ref().map_or(IN_DETAIL, |_| texts.hint);
        let widget = adw::PreferencesGroup::builder()
            .title(title)
            .description(hint)
            .build();
        let buttons = line(0);
        let shared = icon_button("folder-publicshare-symbolic", "Add the shared folder");
        shared.set_sensitive(add.is_sensitive());
        shared.set_visible(texts.list == List::Volumes && form.shared_folder().is_some());
        buttons.append(&shared);
        buttons.append(&add);
        widget.set_header_suffix(Some(&buttons));
        let group = Rc::new(Self {
            form: Rc::downgrade(form),
            texts,
            widget,
            rows: RefCell::default(),
        });
        for entry in entries.unwrap_or_default() {
            group.add(Some(&entry));
        }
        add.connect_clicked(on(&group, |group, _| {
            let row = group.add(None);
            row.fields[0].grab_focus();
        }));
        shared.connect_clicked(on(&group, |group, _| group.add_shared_folder()));
        group
    }

    /// Adds a row for an entry of the file, or an empty one.
    fn add(self: &Rc<Self>, entry: Option<&Entry>) -> Rc<EntryRow> {
        let cells = match entry {
            None => Some(vec![String::new(); self.texts.fields.len()]),
            Some(entry) if entry.complex => None,
            Some(entry) => compose::split(self.texts.list, &entry.text),
        };
        let widget = line(6);
        widget.set_margin_top(3);
        widget.set_margin_bottom(3);
        let fields = match &cells {
            Some(cells) => self.fields(&widget, cells),
            None => {
                let text = entry.map_or("", |entry| &entry.text);
                let field = gtk::Entry::builder()
                    .text(text)
                    .tooltip_text(IN_DETAIL)
                    .sensitive(false)
                    .hexpand(true)
                    .build();
                widget.append(&field);
                Vec::new()
            }
        };
        let delete = icon_button("user-trash-symbolic", "Remove");
        widget.append(&delete);
        let place = self.rows.borrow().len();
        let row = Rc::new(EntryRow {
            widget,
            fields,
            origin: RefCell::new(entry.map(|_| (place, cells.unwrap_or_default()))),
        });
        let this = Rc::downgrade(&row);
        delete.connect_clicked(on(self, move |group, _| {
            if let Some(row) = this.upgrade() {
                group.widget.remove(&row.widget);
                let mut rows = group.rows.borrow_mut();
                rows.retain(|other| !Rc::ptr_eq(other, &row));
                drop(rows);
                group.commit();
            }
        }));
        self.widget.add(&row.widget);
        self.rows.borrow_mut().push(row.clone());
        row
    }

    fn add_shared_folder(self: &Rc<Self>) {
        let folder = self.form.upgrade().and_then(|form| form.shared_folder());
        if let Some(folder) = folder {
            let row = self.add(None);
            // Read-only: several containers that write there could spoil each other's data.
            for (field, text) in row.fields.iter().zip([&*folder, SHARED_INSIDE, READ_ONLY]) {
                field.set_text(text);
            }
        }
    }

    fn fields(self: &Rc<Self>, widget: &gtk::Box, cells: &[String]) -> Vec<gtk::Entry> {
        let mut fields = Vec::new();
        for (hint, cell) in self.texts.fields.iter().zip(cells) {
            let field = gtk::Entry::builder()
                .placeholder_text(*hint)
                .hexpand(*hint != READ_ONLY)
                .text(cell)
                .build();
            if *hint == READ_ONLY {
                field.set_width_chars(4);
                field.set_tooltip_text(Some("ro: the container can only read"));
            }
            field.connect_changed(on(self, |group, _| group.commit_soon()));
            widget.append(&field);
            if self.texts.list == List::Volumes && fields.is_empty() {
                let pick = icon_button("folder-open-symbolic", "Choose a folder");
                let source = field.clone();
                pick.connect_clicked(move |button| pick_folder(button, &source));
                widget.append(&pick);
            }
            fields.push(field);
        }
        fields
    }

    fn commit_soon(self: &Rc<Self>) {
        let form = self.form.upgrade();
        if let Some(form) = form.filter(|form| !form.source.is_filling()) {
            let commit = on(self, |group, ()| group.commit());
            let field = Rc::as_ptr(self) as usize;
            form.source.later.set(field, false, move || commit(&()));
        }
    }

    /// Writes the rows into the text. A row that is not finished yet is left out, or
    /// keeps its old text if it had one.
    fn commit(&self) {
        let Some(form) = self.form.upgrade() else {
            return;
        };
        let mut written = Vec::new();
        let mut edits = Vec::new();
        for row in self.rows.borrow().iter() {
            let cells = row.cells();
            let origin = row.origin.borrow().clone();
            let edit = match (origin, compose::join(self.texts.list, &cells)) {
                (Some((place, old)), _) if old == cells => Row::Keep(place),
                (Some((place, _)), Some(text)) => Row::Change(place, text),
                (Some((place, _)), None) => Row::Keep(place),
                (None, Some(text)) => Row::New(text),
                (None, None) => continue,
            };
            written.push((row.clone(), cells, matches!(edit, Row::Keep(_))));
            edits.push(edit);
        }
        if !form.set_entries(self.texts.list, &edits) {
            return;
        }
        // The rows now have new places in the file.
        for (place, (row, cells, is_kept)) in written.into_iter().enumerate() {
            let cells = match row.origin.take() {
                Some((_, old)) if is_kept => old,
                _ => cells,
            };
            row.origin.replace(Some((place, cells)));
        }
    }
}

fn pick_folder(button: &gtk::Button, field: &gtk::Entry) {
    let window = window_of(button);
    let field = field.clone();
    glib::spawn_future_local(async move {
        let dialog = gtk::FileDialog::builder().title("Choose a Folder").build();
        if let Ok(folder) = dialog.select_folder_future(window.as_ref()).await
            && let Some(path) = folder.path()
        {
            // Compose would take a "$" for the beginning of a variable.
            field.set_text(&path.to_string_lossy().replace('$', "$$"));
        }
    });
}
