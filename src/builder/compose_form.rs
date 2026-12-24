//! The form for a compose file: one service at a time, and what the file shares.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;
use serde_norway::Value;

use super::compose::{self, Field, List, Row};
use super::connect;
use super::entries_form::{LISTS, ListGroup};
use super::source::{Applied, Source, release_focus};
use crate::docker::names::check_name;
use crate::links;
use crate::settings::Settings;
use crate::ui::{ask, icon_button, line, on, stack_of};

/// Restart policies: how the file writes them and how the form calls them.
const POLICIES: &[(&str, &str)] = &[
    ("", "Not set"),
    ("no", "Never"),
    ("always", "Always"),
    ("on-failure", "After a Failure"),
    ("unless-stopped", "Unless Stopped by Hand"),
];

pub struct ComposeForm {
    pub widget: gtk::Box,
    picker: gtk::DropDown,
    delete: gtk::Button,
    body: gtk::Box,
    shared: adw::Bin,
    pub source: Source,
    settings: Rc<Settings>,
    service: RefCell<String>,
    lists: RefCell<Vec<Rc<ListGroup>>>,
    /// Volumes and networks that the form has added at the top level.
    mine: RefCell<BTreeSet<(&'static str, String)>>,
}

impl ComposeForm {
    pub fn new(text: &gtk::TextBuffer, settings: Rc<Settings>) -> Rc<Self> {
        let form = Rc::new(Self {
            widget: stack_of(18),
            picker: gtk::DropDown::builder().hexpand(true).build(),
            delete: icon_button("user-trash-symbolic", "Delete this service from the file"),
            body: stack_of(18),
            shared: adw::Bin::new(),
            source: Source::new(text),
            settings,
            service: RefCell::default(),
            lists: RefCell::default(),
            mine: RefCell::default(),
        });
        let add = gtk::Button::with_label("Add Service…");
        let top = line(6);
        top.append(&form.picker);
        top.append(&add);
        top.append(&form.delete);
        form.widget.append(&form.source.problem);
        form.widget.append(&top);
        form.widget.append(&form.body);
        form.widget.append(&form.shared);

        add.connect_clicked(on(&form, |form, button: &gtk::Button| {
            glib::spawn_future_local(form.clone().ask_for_service(button.clone()));
        }));
        form.delete.connect_clicked(on(&form, |form, _| {
            let name = form.service.borrow().clone();
            // Not asked: the text has undo, and nothing is saved yet.
            if form.apply(|text| compose::remove(text, &["services", &name])) {
                form.show();
            }
        }));
        form.picker
            .connect_selected_item_notify(on(&form, |form, picker: &gtk::DropDown| {
                let name = picker.selected_item().and_downcast::<gtk::StringObject>();
                if let Some(name) = name.filter(|_| !form.source.is_filling()) {
                    form.service.replace(name.string().into());
                    form.show();
                }
            }));
        form
    }

    /// Another file: what was remembered about the old one is forgotten.
    pub fn reset(self: &Rc<Self>) {
        self.mine.borrow_mut().clear();
        self.service.borrow_mut().clear();
        self.show();
    }

    /// The folder that containers share, as a compose file has to write it.
    pub fn shared_folder(&self) -> Option<String> {
        let folder = &self.settings.get().shared_folder;
        (!folder.is_empty()).then(|| folder.replace('$', "$$"))
    }

    /// Fills the form from the current text. Text with an error leaves the old fields,
    /// switched off.
    pub fn show(self: &Rc<Self>) {
        let parsed = compose::parse(&self.source.read());
        self.widget.set_sensitive(parsed.is_ok());
        match parsed {
            Ok(value) => {
                self.source.say(None);
                self.source.fill(|| {
                    release_focus(&self.widget);
                    self.show_service(&value);
                    self.show_shared(&value);
                });
            }
            Err(problem) => {
                let text = format!("The form waits until the text is correct: {problem}");
                self.source.say(Some(&text));
            }
        }
    }

    /// The list of services and the fields of the chosen one.
    fn show_service(self: &Rc<Self>, value: &Value) {
        let names = compose::services(value);
        let chosen = names.iter().position(|n| *n == *self.service.borrow());
        let chosen = chosen.unwrap_or(0);
        let service = names.get(chosen).cloned().unwrap_or_default();
        self.service.replace(service.clone());
        let model: Vec<&str> = names.iter().map(String::as_str).collect();
        self.picker.set_model(Some(&gtk::StringList::new(&model)));
        self.picker.set_selected(chosen as u32);
        self.picker.set_sensitive(!names.is_empty());
        self.delete.set_sensitive(!names.is_empty());

        while let Some(old) = self.body.first_child() {
            self.body.remove(&old);
        }
        self.lists.borrow_mut().clear();
        if names.is_empty() {
            let hint = "A service is one container with its settings. Add the first one.";
            self.body
                .append(&gtk::Label::builder().label(hint).wrap(true).build());
            return;
        }
        self.body.append(&self.service_group(value, &service));
        if names.len() > 1 {
            self.body.append(&self.links_group(value, &service));
        }
        for texts in LISTS {
            let entries = compose::entries(value, &service, texts.list);
            let group = ListGroup::new(self, texts, entries);
            self.body.append(&group.widget);
            self.lists.borrow_mut().push(group);
        }
    }

    async fn ask_for_service(self: Rc<Self>, button: gtk::Button) {
        let hint = "The name other services will use to reach it";
        let name = ask::text(&button, "Add Service", hint, "Add", check_name).await;
        if let Some(name) = name
            && self.apply(|text| compose::add_service(text, &name, "nginx:alpine"))
        {
            self.service.replace(name);
            self.show();
        }
    }

    fn service_group(self: &Rc<Self>, value: &Value, service: &str) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let row = |title: &str, keys: &[&str]| {
            let path = ["services", service]
                .into_iter()
                .chain(keys.iter().copied());
            let row = self.text_row(title, value, path.map(str::to_owned).collect());
            group.add(&row);
            row
        };
        row("Image", &["image"]);
        let build = ["services", service, "build"];
        let is_long = compose::get(value, &build).is_some_and(Value::is_mapping);
        let context: &[&str] = if is_long {
            &["build", "context"]
        } else {
            &["build"]
        };
        row("Build from a Folder with a Dockerfile", context);
        group.add(&self.stage_row(value, service));
        row("Container Name", &["container_name"]);
        row("Command", &["command"]);
        group.add(&self.restart_row(value, service));
        row("Memory Limit, for example 256m", &["mem_limit"]);
        row("Health Check Command", &["healthcheck", "test"]).set_tooltip_text(Some(
            "Runs inside the container and fails when the program is broken",
        ));
        group
    }

    /// Which image of the Dockerfile this service is.
    fn stage_row(self: &Rc<Self>, value: &Value, service: &str) -> adw::EntryRow {
        let path = ["services", service, "build", "target"].map(str::to_owned);
        let row = self.text_row("Which Image of That Dockerfile", value, path.to_vec());
        let build = compose::get(value, &["services", service, "build"]);
        row.set_visible(build.is_some());
        row
    }

    /// One switch for every other service: whether this one uses it.
    fn links_group(self: &Rc<Self>, value: &Value, service: &str) -> adw::PreferencesGroup {
        let map = gtk::Button::builder()
            .label("Map…")
            .tooltip_text("All services and their links as a picture")
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        map.connect_clicked(on(self, |form, button: &gtk::Button| {
            if let Ok(value) = compose::parse(&form.source.read()) {
                links::open(button, "Map of This File", &connect::members(&value));
            }
        }));
        let group = adw::PreferencesGroup::builder()
            .title("Links")
            .description("A link sets a common network, the order of the start and the address")
            .header_suffix(&map)
            .build();
        let members = connect::members(value);
        let all = links::links(&members);
        for (place, member) in members.iter().enumerate() {
            if member.name == service {
                continue;
            }
            let mut mine = all.iter().filter(|link| link.to == place);
            let link = mine.find(|link| members[link.from].name == service);
            let address = format!("reached as {}", connect::address(member));
            let subtitle = link.map(|link| format!("{} · {address}", links::describe(link)));
            let row = adw::SwitchRow::builder()
                .use_markup(false)
                .active(link.is_some())
                .build();
            row.set_title(&format!("Uses {}", member.name));
            row.set_subtitle(&subtitle.unwrap_or(address));
            let (user, used) = (service.to_owned(), member.name.clone());
            row.connect_active_notify(on(self, move |form, row: &adw::SwitchRow| {
                if form.source.is_filling() {
                    return;
                }
                let is_on = row.is_active();
                let change = if is_on {
                    connect::connect
                } else {
                    connect::disconnect
                };
                if form.apply(|text| change(text, &user, &used)) {
                    form.show();
                } else {
                    form.source.fill(|| row.set_active(!is_on));
                }
            }));
            group.add(&row);
        }
        group
    }

    fn restart_row(self: &Rc<Self>, value: &Value, service: &str) -> adw::ComboRow {
        let titles: Vec<&str> = POLICIES.iter().map(|(_, title)| *title).collect();
        let row = adw::ComboRow::builder()
            .title("Restart")
            .model(&gtk::StringList::new(&titles))
            .build();
        let known = match compose::field(value, &["services", service, "restart"]) {
            Field::Text(text) => POLICIES.iter().position(|(policy, _)| *policy == text),
            Field::Complex => None,
        };
        match known {
            Some(position) => row.set_selected(position as u32),
            // For example "on-failure:3".
            None => mark_complex(&row),
        }
        let service = service.to_owned();
        row.connect_selected_notify(on(self, move |form, row: &adw::ComboRow| {
            let policy = POLICIES.get(row.selected() as usize);
            let policy = policy.map_or("", |(policy, _)| policy);
            form.apply(|text| compose::set_text(text, &["services", &service, "restart"], policy));
        }));
        row
    }

    /// A field for the value at `path`.
    fn text_row(self: &Rc<Self>, title: &str, value: &Value, path: Vec<String>) -> adw::EntryRow {
        let row = adw::EntryRow::builder().title(title).build();
        let keys: Vec<&str> = path.iter().map(String::as_str).collect();
        match compose::field(value, &keys) {
            Field::Text(text) => row.set_text(&text),
            Field::Complex => mark_complex(&row),
        }
        let path = Rc::new(path);
        row.connect_changed(on(self, move |form, row: &adw::EntryRow| {
            if form.source.is_filling() {
                return;
            }
            let new = row.text().trim().to_owned();
            // A cleared field removes its key only when the user has left the field.
            let is_focused = row.delegate().is_some_and(|text| text.has_focus());
            let hold = new.is_empty() && is_focused;
            let path = path.clone();
            let change = on(form, move |form, ()| {
                let keys: Vec<&str> = path.iter().map(String::as_str).collect();
                form.apply(|text| compose::set_field(text, &keys, &new));
            });
            let field = row.as_ptr() as usize;
            form.source.later.set(field, hold, move || change(&()));
        }));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(on(self, |form, _| form.source.later.flush()));
        row.add_controller(focus);
        row
    }

    /// The part about the whole file.
    fn show_shared(self: &Rc<Self>, value: &Value) {
        let group = adw::PreferencesGroup::builder()
            .title("The Whole File")
            .build();
        let title = "Project Name, otherwise the name of the folder";
        group.add(&self.text_row(title, value, vec!["name".to_owned()]));
        for item in compose::declared(value) {
            let kind = item.section.trim_end_matches('s');
            let row = adw::SwitchRow::builder()
                .use_markup(false)
                .active(item.external)
                .build();
            row.set_title(&format!("The {kind} {} already exists", item.name));
            row.set_subtitle("Made outside of this file, Compose only uses it");
            row.connect_active_notify(on(self, move |form, row: &adw::SwitchRow| {
                let on = row.is_active();
                form.apply(|text| compose::set_external(text, item.section, &item.name, on));
            }));
            group.add(&row);
        }
        self.shared.set_child(Some(&group));
    }

    /// Writes the entries of one list, and lists its volumes and networks at the top level.
    pub fn set_entries(self: &Rc<Self>, list: List, rows: &[Row]) -> bool {
        let service = self.service.borrow().clone();
        let done = self.apply(|text| {
            let text = compose::set_entries(text, &service, list, rows)?;
            let mut mine = self.mine.borrow().clone();
            let text = compose::declare_used(&text, &mut mine)?;
            self.mine.replace(mine);
            Ok(text)
        });
        if done && matches!(list, List::Volumes | List::Networks) {
            self.source.refill(|text| {
                if let Ok(value) = compose::parse(text) {
                    self.show_shared(&value);
                }
            });
        }
        done
    }

    /// Whether the change was made. Only an outdated form is filled again.
    fn apply(self: &Rc<Self>, edit: impl FnOnce(&str) -> Result<String, String>) -> bool {
        let applied = self.source.apply(edit);
        if applied == Applied::Outdated {
            self.show();
        }
        applied == Applied::Done
    }
}

fn mark_complex(row: &impl IsA<adw::PreferencesRow>) {
    let row: &adw::PreferencesRow = row.upcast_ref();
    row.set_sensitive(false);
    let title = format!("{} (written in detail, see the text)", row.title());
    row.set_title(&title);
}
