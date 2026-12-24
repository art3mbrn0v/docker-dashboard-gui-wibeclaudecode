//! Uploading and downloading, with the questions before something is replaced.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::gtk::{self, gdk, gio, glib};
use adw::prelude::*;

use super::Files;
use crate::docker::files;
use crate::ui::{ask, window_of};

impl Files {
    /// Files can also be dropped from the file manager.
    pub(super) fn drop_target(self: &Rc<Self>) -> gtk::DropTarget {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let files = Rc::downgrade(self);
        target.connect_drop(move |_, value, _, _| {
            let (Some(files), Ok(list)) = (files.upgrade(), value.get::<gdk::FileList>()) else {
                return false;
            };
            if !files.upload.is_sensitive() {
                return false; // The last ones are still on their way.
            }
            let chosen: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
            if chosen.is_empty() {
                return false; // For example a link from a web page.
            }
            glib::spawn_future_local(async move { files.send(&chosen).await });
            true
        });
        target
    }

    /// What a download does once the place is chosen: (paths, folder of this machine).
    pub(super) fn receive_action(self: &Rc<Self>) -> gio::SimpleActionGroup {
        let files = Rc::downgrade(self);
        let receive = gio::ActionEntry::builder("receive")
            .parameter_type(glib::VariantTy::new("(ass)").ok())
            .activate(move |_: &gio::SimpleActionGroup, _, value| {
                let value = value.and_then(glib::Variant::get::<(Vec<String>, String)>);
                if let (Some(files), Some((paths, folder))) = (files.upgrade(), value) {
                    glib::spawn_future_local(async move {
                        files.receive(&paths, Path::new(&folder)).await;
                    });
                }
            })
            .build();
        let group = gio::SimpleActionGroup::new();
        group.add_action_entries([receive]);
        group
    }

    pub(super) async fn choose_and_send(self: Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title("Choose Files to Upload")
            .accept_label("Upload")
            .build();
        let window = window_of(&self.dialog);
        let Ok(chosen) = dialog.open_multiple_future(window.as_ref()).await else {
            return; // Cancelled.
        };
        let chosen: Vec<PathBuf> = chosen
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|file| file.downcast::<gio::File>().ok()?.path())
            .collect();
        self.send(&chosen).await;
    }

    /// Copies files of this machine into the open folder.
    async fn send(self: &Rc<Self>, chosen: &[PathBuf]) {
        let folder = self.folder();
        let there = self.already_there(&folder, chosen);
        if !there.is_empty() {
            let body = format!("Already there: {}", there.join(", "));
            if !ask::confirm(&self.dialog, "Replace the files?", &body, "Replace").await {
                return;
            }
        }
        self.upload.set_sensitive(false);
        let mut failed = Vec::new();
        for path in chosen {
            let name = name_of(path);
            self.busy(&format!("Uploading {name}…"));
            if let Err(problem) = files::upload(self.place.container(), path, &folder).await {
                failed.push(format!("{name}: {problem}"));
            }
        }
        self.upload.set_sensitive(true);
        if failed.is_empty() {
            let text = format!("Uploaded to {folder}: {}", chosen.len());
            self.load(folder, Some(text));
        } else {
            self.say(&format!("Not uploaded. {}", failed.join("\n")), "error");
        }
    }

    /// Names of the chosen files that the folder has already.
    fn already_there(&self, folder: &str, chosen: &[PathBuf]) -> Vec<String> {
        let shown = self.shown.borrow();
        let (shown_folder, names) = &*shown;
        let is_there = |name: &String| names.iter().any(|n| n.trim_end_matches('/') == name);
        let chosen = chosen.iter().map(|path| name_of(path));
        chosen
            .filter(|name| shown_folder == folder && is_there(name))
            .collect()
    }

    /// Asks where to put files and folders of the container.
    pub(super) async fn choose_and_receive(self: Rc<Self>, paths: Vec<String>) {
        let what = match &paths[..] {
            [] => return,
            [path] => path.rsplit('/').next().unwrap_or_default().to_owned(),
            many => format!("{} Items", many.len()),
        };
        let dialog = gtk::FileDialog::builder()
            .title(format!("Where to Put {what}"))
            .accept_label("Download Here")
            .build();
        let window = window_of(&self.dialog);
        let Ok(folder) = dialog.select_folder_future(window.as_ref()).await else {
            return; // Cancelled.
        };
        if let Some(folder) = folder.path() {
            self.receive(&paths, &folder).await;
        }
    }

    /// Copies files and folders of the container into a folder of this machine.
    async fn receive(&self, paths: &[String], folder: &Path) {
        let pairs = paths.iter().filter_map(|path| {
            let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
            Some((path, folder.join(name)))
        });
        let pairs: Vec<(&String, PathBuf)> = pairs.collect();
        let shown = |target: &PathBuf| target.display().to_string();
        let targets = || pairs.iter().map(|(_, target)| target);
        // Docker would write to where the link leads, which may be anywhere.
        if let Some(link) = targets().find(|target| target.is_symlink()) {
            let text = format!(
                "{} is a link to another place. Delete it first.",
                shown(link)
            );
            return self.say(&text, "error");
        }
        // Docker would put the copy inside of such a folder, which nobody expects.
        if let Some(there) = targets().find(|target| target.is_dir()) {
            let text = format!("{} is already there. Choose another place.", shown(there));
            return self.say(&text, "error");
        }
        let there: Vec<String> = targets().filter(|t| t.exists()).map(shown).collect();
        if !there.is_empty() {
            let heading = match there.len() {
                1 => "Replace the file?",
                _ => "Replace the files?",
            };
            if !ask::confirm(&self.dialog, heading, &there.join("\n"), "Replace").await {
                return;
            }
        }
        self.download.set_sensitive(false);
        let mut failed = Vec::new();
        for (path, target) in &pairs {
            self.busy(&format!("Downloading {path}…"));
            let path_inside = self.place.inside(path);
            let result = files::download(self.place.container(), &path_inside, target).await;
            if let Err(problem) = result {
                failed.push(format!("{path}: {problem}"));
            }
        }
        self.download.set_sensitive(true);
        match &pairs[..] {
            _ if !failed.is_empty() => {
                self.say(&format!("Not downloaded. {}", failed.join("\n")), "error");
            }
            [(_, target)] => self.say(&format!("Saved as {}", shown(target)), "success"),
            many => {
                let text = format!("Saved {} items in {}", many.len(), folder.display());
                self.say(&text, "success");
            }
        }
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
