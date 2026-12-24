//! Files of a container or a volume: looking through folders and choosing. `transfer` copies
//! what was chosen.

mod transfer;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use crate::docker::files::{self, join};
use crate::docker::helper::{self, Helper};
use crate::ui::output::OutputView;
use crate::ui::turn::Turn;
use crate::ui::{
    boxed_list, icon_button, keep_until_closed, line, main_button, margins, on, on_async,
    plain_row, scroll, stack_of, with_header,
};

/// More rows would freeze the window.
const MOST_ROWS: usize = 2000;

/// Where the files are.
enum Place {
    /// Id of a container.
    Container(String),
    /// A volume, seen through its helper once that has started. The volume cannot be
    /// changed there.
    Volume(OnceCell<Helper>),
}

impl Place {
    /// Id or name of the container to ask.
    fn container(&self) -> &str {
        match self {
            Self::Container(id) => id,
            Self::Volume(helper) => helper.get().map_or("", |helper| &helper.name),
        }
    }

    /// The path in the container. People see the paths of a volume without its folder.
    fn inside(&self, path: &str) -> String {
        match self {
            Self::Container(_) => path.to_owned(),
            Self::Volume(_) => join(helper::FOLDER, path.trim_start_matches('/')),
        }
    }
}

struct Files {
    dialog: adw::Dialog,
    place: Place,
    /// The open folder; always starts with "/".
    path: gtk::Entry,
    list: gtk::ListBox,
    status: gtk::Label,
    spinner: adw::Spinner,
    upload: gtk::Button,
    download: gtk::Button,
    /// Paths of the rows with a check mark.
    chosen: RefCell<BTreeSet<String>>,
    /// The folder whose content is on the screen, and its names.
    shown: RefCell<(String, Vec<String>)>,
    turn: Turn,
}

pub fn open(parent: &impl IsA<gtk::Widget>, id: &str, name: &str) {
    let files = Files::new(Place::Container(id.to_owned()), name);
    files.upload.set_visible(true);
    files.dialog.present(Some(parent));
    glib::spawn_future_local(async move {
        let folder = files::work_dir(files.place.container()).await;
        files.go(&folder);
    });
}

pub fn open_volume(parent: &impl IsA<gtk::Widget>, volume: &str) {
    let files = Files::new(Place::Volume(OnceCell::new()), volume);
    files.path.set_sensitive(false);
    files.busy("Opening the volume…");
    files.dialog.present(Some(parent));
    let volume = volume.to_owned();
    glib::spawn_future_local(async move {
        match Helper::start(&volume).await {
            Ok(helper) => {
                if let Place::Volume(place) = &files.place {
                    let _ = place.set(helper);
                }
                files.path.set_sensitive(true);
                files.go("/");
            }
            Err(problem) => files.say(&problem, "error"),
        }
    });
}

impl Files {
    fn new(place: Place, name: &str) -> Rc<Self> {
        let path = gtk::Entry::builder()
            .hexpand(true)
            .tooltip_text("The open folder")
            .build();
        path.add_css_class("monospace");
        let status = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .selectable(true)
            .build();
        let dialog = adw::Dialog::builder()
            .title(format!("Files of {name}"))
            .content_width(720)
            .content_height(560)
            .focus_widget(&path)
            .build();
        let upload = main_button("Upload…");
        upload.set_visible(false);
        let download = main_button("");
        download.set_visible(false);
        let files = Rc::new(Files {
            dialog: dialog.clone(),
            place,
            path,
            list: boxed_list(),
            status,
            spinner: adw::Spinner::new(),
            upload,
            download,
            chosen: RefCell::default(),
            shown: RefCell::default(),
            turn: Turn::default(),
        });
        dialog.set_child(Some(&files.content()));
        keep_until_closed(&dialog, files.clone());
        files
    }

    fn content(self: &Rc<Self>) -> adw::ToolbarView {
        let up = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("One folder up")
            .build();
        self.upload.set_tooltip_text(Some(
            "Copy files from this machine into the open folder. Dropping them here works too",
        ));
        let top = margins(line(6), 6, 18);
        top.append(&up);
        top.append(&self.path);
        top.append(&self.upload);
        self.list.set_valign(gtk::Align::Start);
        let list = margins(self.list.clone(), 6, 18);
        list.set_margin_bottom(18);
        let content = stack_of(0);
        content.append(&top);
        content.append(&scroll(&list));
        let bottom = margins(line(12), 8, 18);
        bottom.append(&self.spinner);
        bottom.append(&self.status);
        bottom.append(&self.download);
        let view = with_header(&content);
        view.add_bottom_bar(&bottom);

        self.path
            .connect_activate(on(self, |files, path: &gtk::Entry| files.go(&path.text())));
        up.connect_clicked(on(self, |files, _| files.go(&join(&files.folder(), ".."))));
        self.upload
            .connect_clicked(on_async(self, Files::choose_and_send));
        self.download
            .connect_clicked(on_async(self, |files: Rc<Self>| {
                let chosen = files.chosen.borrow().iter().cloned().collect();
                files.choose_and_receive(chosen)
            }));
        if matches!(self.place, Place::Container(_)) {
            view.add_controller(self.drop_target());
        }
        view.insert_action_group("files", Some(&self.receive_action()));
        view
    }

    fn folder(&self) -> String {
        join("/", self.path.text().trim())
    }

    fn busy(&self, text: &str) {
        self.status.set_label(text);
        self.status.set_css_classes(&[]);
        self.spinner.set_visible(true);
    }

    fn say(&self, text: &str, class: &str) {
        self.status.set_label(text);
        self.status.set_css_classes(&[class]);
        self.spinner.set_visible(false);
    }

    /// Opens a folder.
    fn go(self: &Rc<Self>, folder: &str) {
        let folder = join("/", folder.trim());
        self.path.set_text(&folder);
        self.load(folder, None);
    }

    /// `after` is a message about finished work that stays when the folder is loaded.
    fn load(self: &Rc<Self>, folder: String, after: Option<String>) {
        let turn = self.turn.next();
        self.chosen.borrow_mut().clear();
        self.show_chosen();
        self.busy("Reading the folder…");
        let files = self.clone();
        glib::spawn_future_local(async move {
            let (names, result) =
                files::list(files.place.container(), &files.place.inside(&folder)).await;
            if !turn.is_current() {
                return;
            }
            files.list.remove_all();
            for name in names.iter().take(MOST_ROWS) {
                files.list.append(&files.row(&folder, name));
            }
            match (result, after) {
                (Err(problem), _) => {
                    let mut text = format!("The folder cannot be shown: {problem}");
                    if matches!(files.place, Place::Container(_)) {
                        text += "\nUpload works anyway.";
                        files.list.append(&files.by_name());
                    }
                    files.say(&text, "warning");
                }
                (Ok(()), Some(text)) => files.say(&text, "success"),
                (Ok(()), None) if names.len() > MOST_ROWS => {
                    let count = names.len();
                    let text = format!(
                        "The first {MOST_ROWS} of {count} entries. Others open by their path"
                    );
                    files.say(&text, "warning");
                }
                (Ok(()), None) => files.say(&format!("{} entries", names.len()), "dim-label"),
            }
            files.shown.replace((folder, names));
        });
    }

    fn row(self: &Rc<Self>, folder: &str, name: &str) -> adw::ActionRow {
        let is_folder = name.ends_with('/');
        let name = name.trim_end_matches('/');
        let row = plain_row(name, "");
        row.set_activatable(true);
        let choice = gtk::CheckButton::builder()
            .tooltip_text(format!("Choose {name}"))
            .valign(gtk::Align::Center)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(if is_folder {
            "folder-symbolic"
        } else {
            "text-x-generic-symbolic"
        }));
        row.add_prefix(&choice);
        let path = join(folder, name);
        choice.connect_toggled(on(self, {
            let path = path.clone();
            move |files, choice: &gtk::CheckButton| {
                if choice.is_active() {
                    files.chosen.borrow_mut().insert(path.clone());
                } else {
                    files.chosen.borrow_mut().remove(&path);
                }
                files.show_chosen();
            }
        }));
        let download = icon_button("folder-download-symbolic", &format!("Download {name}"));
        download.connect_clicked(on_async(self, {
            let path = path.clone();
            move |files| files.choose_and_receive(vec![path.clone()])
        }));
        row.add_suffix(&download);
        row.connect_activated(on(self, move |files, _| {
            if is_folder {
                files.go(&path);
            } else {
                glib::spawn_future_local(files.clone().view(path.clone()));
            }
        }));
        row
    }

    fn show_chosen(&self) {
        let count = self.chosen.borrow().len();
        self.download.set_visible(count > 0);
        self.download
            .set_label(&format!("Download Selected ({count})…"));
    }

    /// Shows a text file.
    async fn view(self: Rc<Self>, path: String) {
        let name = path.rsplit('/').next().unwrap_or_default();
        self.busy(&format!("Reading {name}…"));
        match files::read(self.place.container(), &self.place.inside(&path)).await {
            Err(problem) => self.say(&format!("{name}: {problem}"), "warning"),
            Ok((text, is_all)) => {
                self.say("", "dim-label");
                let view = OutputView::new();
                view.show(&text);
                let title = if is_all {
                    name.to_owned()
                } else {
                    format!("{name}, the beginning")
                };
                let dialog = adw::Dialog::builder()
                    .title(title)
                    .content_width(720)
                    .content_height(560)
                    .child(&with_header(&view.widget))
                    .build();
                dialog.present(Some(&self.dialog));
            }
        }
    }

    /// Without a list of files a download needs the whole path.
    fn by_name(self: &Rc<Self>) -> adw::EntryRow {
        let row = adw::EntryRow::builder()
            .title("Download by its full path")
            .show_apply_button(true)
            .build();
        row.connect_apply(on(self, |files, row: &adw::EntryRow| {
            let path = join(&files.folder(), row.text().trim());
            if path != "/" {
                glib::spawn_future_local(files.clone().choose_and_receive(vec![path]));
            }
        }));
        row
    }
}
