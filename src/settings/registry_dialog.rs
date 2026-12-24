//! The form for adding a registry and for signing in to one.

use std::rc::Rc;

use adw::gtk::{self, glib};
use adw::prelude::*;

use crate::docker::registry::{self, Registry, SavedRegistry};
use crate::ui::{error_message, keep_until_closed, main_button, margins, on, on_async};

/// Gets the new registry, if there is one. Its error stays in the form.
type Done = Box<dyn Fn(Option<SavedRegistry>) -> Result<(), String>>;

/// Without `known` the form asks for a new registry; signing in is optional then.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    known: Option<Registry>,
    taken: Vec<String>,
    done: impl Fn(Option<SavedRegistry>) -> Result<(), String> + 'static,
) {
    let form = Rc::new(Form::new(known, taken, Box::new(done)));
    form.accept.connect_clicked(on_async(&form, Form::submit));
    form.password
        .connect_entry_activated(on_async(&form, Form::submit));
    form.cancel.connect_clicked(on(&form, |form, _| {
        form.dialog.close();
    }));
    form.dialog.present(Some(parent));
    keep_until_closed(&form.dialog.clone(), form);
}

struct Form {
    dialog: adw::Dialog,
    known: Option<Registry>,
    /// Addresses that are in the list already.
    taken: Vec<String>,
    done: Done,
    address: adw::EntryRow,
    description: adw::EntryRow,
    user: adw::EntryRow,
    password: adw::PasswordEntryRow,
    error: gtk::Label,
    accept: gtk::Button,
    cancel: gtk::Button,
}

impl Form {
    fn new(known: Option<Registry>, taken: Vec<String>, done: Done) -> Self {
        let address = adw::EntryRow::builder().title("Address").build();
        let description = adw::EntryRow::builder()
            .title("Description (optional)")
            .build();
        let user = adw::EntryRow::builder().title("User Name").build();
        let password = adw::PasswordEntryRow::builder()
            .title("Password or Access Token")
            .build();
        let (title, button) = match &known {
            Some(known) => (format!("Sign In to {}", known.address), "Sign In"),
            None => ("Add Registry".to_owned(), "Add"),
        };

        let page = adw::PreferencesPage::new();
        if known.is_none() {
            let place = adw::PreferencesGroup::new();
            place.add(&address);
            place.add(&description);
            page.add(&place);
        }
        let mut hint = if known.is_some() {
            String::new()
        } else {
            "Leave both empty if the registry is open to everyone. ".to_owned()
        };
        if !registry::has_password_store() {
            hint += "Docker has no password store here and keeps the password almost as plain \
                     text. An access token is safer: it can be revoked.";
        }
        let account = adw::PreferencesGroup::builder()
            .title("Account")
            .description(glib::markup_escape_text(&hint))
            .build();
        account.add(&user);
        account.add(&password);
        page.add(&account);

        let error = margins(error_message(""), 12, 18);
        error.set_visible(false);
        let accept = main_button(button);
        let cancel = gtk::Button::with_label("Cancel");
        let bar = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        bar.pack_start(&cancel);
        bar.pack_end(&accept);
        let view = adw::ToolbarView::builder().content(&page).build();
        view.add_top_bar(&bar);
        view.add_bottom_bar(&error);
        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(520)
            .child(&view)
            .build();
        if known.is_none() {
            dialog.set_content_height(560); // every field is visible, also with an error
        }
        Self {
            dialog,
            known,
            taken,
            done,
            address,
            description,
            user,
            password,
            error,
            accept,
            cancel,
        }
    }

    async fn submit(self: Rc<Self>) {
        if !self.accept.is_sensitive() {
            return; // Enter was pressed while the answer is awaited.
        }
        self.error.set_visible(false);
        self.accept.set_sensitive(false);
        let result = self.try_submit().await;
        self.accept.set_sensitive(true);
        match result {
            Ok(()) => {
                self.password.set_text("");
                self.dialog.close();
            }
            Err(problem) => {
                self.error.set_label(&problem);
                self.error.set_visible(true);
            }
        }
    }

    async fn try_submit(&self) -> Result<(), String> {
        let address = match &self.known {
            Some(known) => known.address.clone(),
            None => {
                let address = registry::check_address(&self.address.text())?;
                if self.taken.contains(&address) {
                    return Err(format!("{address} is in the list already"));
                }
                address
            }
        };
        let (user, password) = (self.user.text(), self.password.text());
        let user = user.trim();
        match (user.is_empty(), password.is_empty()) {
            (false, false) => registry::sign_in(&address, user, &password).await?,
            (true, true) if self.known.is_none() => {}
            _ => return Err("Enter both the user name and the password".to_owned()),
        }
        (self.done)(self.known.is_none().then(|| SavedRegistry {
            address,
            description: self.description.text().trim().to_owned(),
        }))
    }
}
