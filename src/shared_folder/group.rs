//! The part of the settings page about the shared folder.

use std::path::Path;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use super::measure::Measured;
use super::{SharedFolder, check, scan};
use crate::docker::units;
use crate::settings::Settings;
use crate::ui::{icon_button, on, on_async, plain_row, window_of};

pub struct Group {
    pub widget: adw::PreferencesGroup,
    folder: adw::ActionRow,
    choose: gtk::Button,
    open: gtk::Button,
    forget: gtk::Button,
    limit: adw::SpinRow,
    scan: gtk::Button,
    scanned: adw::ActionRow,
}

impl Group {
    pub fn new(settings: &Settings) -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title("Shared Folder")
            .description(
                "Data on this machine that several containers use. The Builder adds it to a \
                 container, which can read it",
            )
            .build();
        let folder = plain_row("Folder", "");
        folder.set_subtitle_selectable(true);
        let choose = gtk::Button::builder()
            .label("Choose…")
            .tooltip_text("Choose the shared folder")
            .valign(gtk::Align::Center)
            .build();
        let open = icon_button("folder-open-symbolic", "Open the shared folder");
        let forget = icon_button(
            "edit-clear-symbolic",
            "Do not use this folder any more; its files stay",
        );
        folder.add_suffix(&open);
        folder.add_suffix(&forget);
        folder.add_suffix(&choose);
        let limit = adw::SpinRow::with_range(1.0, 10_000.0, 1.0);
        limit.set_title("Limit in GB");
        limit.set_subtitle("A warning comes at 80% and at 90%. Nothing is deleted or stopped");
        limit.set_value(f64::from(settings.get().shared_limit));
        let scan = gtk::Button::builder()
            .label("Scan")
            .valign(gtk::Align::Center)
            .build();
        let scanned = plain_row("Harmful Files", "");
        scanned.add_suffix(&scan);
        widget.add(&folder);
        widget.add(&limit);
        widget.add(&scanned);
        Self {
            widget,
            folder,
            choose,
            open,
            forget,
            limit,
            scan,
            scanned,
        }
    }

    pub fn connect(&self, owner: &Rc<SharedFolder>) {
        self.choose
            .connect_clicked(on_async(owner, SharedFolder::choose));
        self.open
            .connect_clicked(on(owner, |owner, button: &gtk::Button| {
                owner.open(button.upcast_ref());
            }));
        self.forget
            .connect_clicked(on(owner, |owner, _| owner.set_path(String::new())));
        self.limit
            .connect_value_notify(on(owner, |owner, row: &adw::SpinRow| {
                let limit = row.value() as u32;
                let saved = owner.settings.update(|values| values.shared_limit = limit);
                owner.saved(saved);
                owner.show();
            }));
        self.scan
            .connect_clicked(on(owner, |owner, _| owner.scan()));
        // Setting the folder without the chooser of the system.
        let choose = gio::ActionEntry::builder("set-shared-folder")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate({
                let owner = Rc::downgrade(owner);
                move |_: &gio::SimpleActionGroup, _, path| {
                    let path = path.and_then(glib::Variant::str);
                    if let (Some(owner), Some(path)) = (owner.upgrade(), path) {
                        owner.take(Path::new(path));
                    }
                }
            })
            .build();
        let actions = gio::SimpleActionGroup::new();
        actions.add_action_entries([choose]);
        self.widget.insert_action_group("shared", Some(&actions));
    }

    pub fn show(&self, path: Option<&Path>, used: Option<&Measured>, scanned: Option<&str>) {
        let text = match (path, used) {
            (None, _) => "Not used".to_owned(),
            (Some(path), None) => format!("{}\nMeasuring…", path.display()),
            (Some(path), Some(used)) => {
                let size = units::readable(used.bytes as f64);
                let least = if used.is_complete { "" } else { "At least " };
                let note = if used.is_complete {
                    ""
                } else {
                    ". Not everything in it can be read"
                };
                format!("{}\n{least}{size} used{note}", path.display())
            }
        };
        self.folder.set_subtitle(&text);
        self.open.set_visible(path.is_some());
        self.forget.set_visible(path.is_some());
        self.limit.set_sensitive(path.is_some());
        // ClamAV may have been installed since the last look.
        let readiness = scan::readiness(path.is_some());
        self.scan.set_sensitive(readiness.is_ready);
        self.scan.set_tooltip_text(Some(readiness.note));
        self.scanned.set_subtitle(
            scanned
                .filter(|_| readiness.is_ready)
                .unwrap_or(readiness.note),
        );
    }
}

impl SharedFolder {
    async fn choose(self: Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Choose a Folder to Share With Containers")
            .build();
        if let Some(path) = self.path() {
            dialog.set_initial_folder(Some(&gio::File::for_path(path)));
        }
        let window = window_of(&self.group.widget);
        if let Ok(folder) = dialog.select_folder_future(window.as_ref()).await
            && let Some(path) = folder.path()
        {
            self.take(&path);
        }
    }

    /// Uses this folder, unless it is not fit for that.
    fn take(self: &Rc<Self>, path: &Path) {
        match check(path, &glib::home_dir()) {
            Ok(path) => self.set_path(path),
            Err(problem) => self.group.folder.set_subtitle(problem),
        }
    }

    fn set_path(self: &Rc<Self>, path: String) {
        let saved = self.settings.update(|values| values.shared_folder = path);
        if self.saved(saved) {
            self.used.replace(None);
            self.scanned.replace(None);
            self.show();
            self.refresh();
        }
    }

    fn saved(&self, result: Result<(), String>) -> bool {
        if let Err(problem) = &result {
            self.group.folder.set_subtitle(problem);
        }
        result.is_ok()
    }
}
