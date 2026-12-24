//! The file behind the text of the Builder: opening, saving, and what belongs beside it.

use std::path::Path;
use std::rc::Rc;

use adw::gtk::{self, gio, glib};
use adw::prelude::*;

use super::companions::{self, Companions};
use super::source::text_of;
use super::{Builder, Kind};
use crate::docker::projects;
use crate::ui::{ask, window_of};

const LARGEST: u64 = 1_000_000;

impl Builder {
    pub(super) async fn choose_and_open(self: Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Open a File").build();
        let window = window_of(&self.view);
        if let Ok(file) = dialog.open_future(window.as_ref()).await
            && let Some(path) = file.path()
        {
            self.open(&path);
        }
    }

    /// Opens a file from the disk, unless there are unsaved changes the user wants to keep.
    pub fn open(self: &Rc<Self>, path: &Path) {
        let (builder, path) = (self.clone(), path.to_owned());
        glib::spawn_future_local(async move {
            if !builder.may_discard().await {
                return;
            }
            match read_file(&path) {
                Ok((text, version)) => {
                    builder.start(Kind::of(&path), Some(path), &text);
                    builder.version.replace(version);
                }
                Err(problem) => {
                    let title = "Cannot Open the File";
                    let dialog = adw::AlertDialog::new(Some(title), Some(&problem));
                    dialog.add_response("close", "Close");
                    dialog.present(Some(&builder.view));
                }
            }
        });
    }

    /// Returns whether the file on the disk is now the one on the screen.
    pub(super) async fn save(self: &Rc<Self>) -> bool {
        if !self.is_open() {
            return false;
        }
        let path = self.path.borrow().clone();
        match path {
            Some(path) => {
                let version = self.version.borrow().clone();
                self.write(&path, version).await
            }
            None => self.save_as().await,
        }
    }

    /// For the button and the keyboard, where nothing depends on the outcome.
    pub(super) async fn save_quietly(self: Rc<Self>) {
        self.save().await;
    }

    pub(super) async fn save_as(self: &Rc<Self>) -> bool {
        let dialog = gtk::FileDialog::builder()
            .title("Save the File")
            .initial_name(self.kind.get().file_name())
            .build();
        if let Some(folder) = self.folder() {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let window = window_of(&self.view);
        let Ok(file) = dialog.save_future(window.as_ref()).await else {
            return false; // Cancelled.
        };
        let Some(path) = file.path() else {
            self.say("This place is not a folder on this machine", "error");
            return false;
        };
        // The dialog itself has asked about replacing.
        self.write(&path, None).await
    }

    /// `version` is the one that may be replaced without a question; nothing means any.
    async fn write(self: &Rc<Self>, path: &Path, mut version: Option<glib::GString>) -> bool {
        self.source().later.flush();
        let text = text_of(&self.text);
        let file = gio::File::for_path(path);
        loop {
            let result = file.replace_contents(
                text.as_bytes(),
                version.as_deref(),
                false,
                gio::FileCreateFlags::NONE,
                gio::Cancellable::NONE,
            );
            match result {
                Ok(new) => {
                    self.version.replace(new);
                    self.path.replace(Some(path.to_owned()));
                    self.saved.replace(text);
                    self.show_name();
                    self.offer_companions(path).await;
                    return true;
                }
                Err(e) if e.matches(gio::IOErrorEnum::WrongEtag) => {
                    let heading = "Replace the file?";
                    let body = "Another program has changed it since it was opened here. \
                                Those changes will be lost.";
                    if !ask::confirm(&self.view, heading, body, "Replace").await {
                        return false;
                    }
                    version = None;
                }
                Err(e) => {
                    self.say(&format!("Not saved: {e}"), "error");
                    return false;
                }
            }
        }
    }

    /// Passwords and first files that the saved file needs. The answer No counts until
    /// another file is opened.
    async fn offer_companions(self: &Rc<Self>, path: &Path) {
        let Some(folder) = path.parent() else {
            return;
        };
        if self.kind.get() != Kind::Compose || self.alone.get() {
            return;
        }
        let text = self.saved.borrow().clone();
        let secrets = missing_secrets(&text, Some(folder)).await;
        let files = self.stack.get().map_or(&[][..], |stack| stack.files);
        let companions = Companions::new(folder, secrets, files);
        if companions.is_empty() {
            return;
        }
        let heading = "Make what this file needs?";
        if !ask::offer(&self.view, heading, &companions.describe(), "Make").await {
            self.alone.set(true);
            return;
        }
        match companions.make() {
            Ok(()) => self.check(),
            Err(e) => self.say(&format!("Not everything was made: {e}"), "error"),
        }
    }
}

/// Passwords that a compose file asks for and that have no value yet.
pub async fn missing_secrets(text: &str, folder: Option<&Path>) -> Vec<String> {
    // Most files need none, and then there is nothing to ask Docker.
    if !text.contains("${") {
        return Vec::new();
    }
    let mut names = projects::required_variables(text).await;
    names.retain(|name| companions::is_secret(name));
    companions::unset(folder, names)
}

fn read_file(path: &Path) -> Result<(String, Option<glib::GString>), String> {
    let file = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.is_file() {
        // Reading a device or a pipe may never end.
        return Err(format!("{} is not a file", path.display()));
    }
    if file.len() > LARGEST {
        return Err(format!("{} is too large for such a file", path.display()));
    }
    let (bytes, version) = gio::File::for_path(path)
        .load_contents(gio::Cancellable::NONE)
        .map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(&bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
        .ok_or_else(|| format!("{} is not a text file", path.display()))?;
    Ok((text.to_owned(), version))
}
